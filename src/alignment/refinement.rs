//! Optional AFNI backend. Fits anatomy to a seed-positioned EPI grid internally,
//! then converts AFNI's base-to-source DICOM matrix to moving-to-fixed RAS.
//! Explicit cardinal working grids avoid AFNI's implicit oblique-header handling.
//! Original datasets remain immutable; working copies are used only for optimization.
use super::session::{Dataset, Pose, sample};
mod native;
use anyhow::{Context, Result, bail, ensure};
use glam::{DMat4, DVec3};
use std::{
    fs::{self, File},
    io::{BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Metric {
    Nmi,
    Mi,
    #[default]
    Lpc,
    Lpa,
    Correlation,
    CrM,
    CrA,
    CrU,
    Hellinger,
    LpcPlus,
    LpaPlus,
}
impl Metric {
    pub const ALL: [Self; 11] = [
        Self::Lpc,
        Self::Lpa,
        Self::LpcPlus,
        Self::LpaPlus,
        Self::Nmi,
        Self::Mi,
        Self::Correlation,
        Self::CrM,
        Self::CrA,
        Self::CrU,
        Self::Hellinger,
    ];
    pub fn code(self) -> &'static str {
        match self {
            Self::Nmi => "nmi",
            Self::Mi => "mi",
            Self::Lpc => "lpc",
            Self::Lpa => "lpa",
            Self::Correlation => "ls",
            Self::CrM => "crM",
            Self::CrA => "crA",
            Self::CrU => "crU",
            Self::Hellinger => "hel",
            Self::LpcPlus => "lpc+",
            Self::LpaPlus => "lpa+",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Nmi => "NMI",
            Self::Mi => "MI",
            Self::Lpc => "LPC (opposite contrast)",
            Self::Lpa => "LPA (similar contrast)",
            Self::Correlation => "Absolute correlation",
            Self::CrM => "Correlation ratio (multiplicative)",
            Self::CrA => "Correlation ratio (additive)",
            Self::CrU => "Correlation ratio (unsymmetric)",
            Self::Hellinger => "Hellinger",
            Self::LpcPlus => "LPC+",
            Self::LpaPlus => "LPA+",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    #[default]
    Afni,
    Native,
}
impl Backend {
    pub fn label(self) -> &'static str {
        match self {
            Self::Afni => "AFNI 3dAllineate",
            Self::Native => "Native afni-core",
        }
    }
}
#[derive(Clone, Debug)]
pub struct Settings {
    pub metric: Metric,
    pub backend: Backend,
    pub shift_mm: f64,
    pub rotation_deg: f64,
    pub cutoff: f64,
    pub resolution_mm: f64,
    /// Advisory absolute signal-mask overlap; never blocks a job by itself.
    pub min_overlap: f64,
    /// Advisory change in mask overlap, expressed as a fraction (0.02 = 2 pp).
    pub max_overlap_loss: f64,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            metric: Metric::Lpc,
            backend: Backend::Afni,
            shift_mm: 5.0,
            rotation_deg: 5.0,
            cutoff: 0.02,
            resolution_mm: 2.0,
            min_overlap: 0.5,
            max_overlap_loss: 0.02,
        }
    }
}
#[derive(Clone)]
pub struct Request {
    pub fixed: Dataset,
    pub moving: Dataset,
    pub seed: Pose,
    pub pivot: DVec3,
    pub revision: u64,
    pub settings: Settings,
    pub evaluate_only: bool,
}
pub struct Outcome {
    pub seed: Pose,
    pub pose: Pose,
    pub revision: u64,
    pub settings: Settings,
    pub seed_cost: f64,
    pub candidate_cost: f64,
    pub seed_overlap: f64,
    pub candidate_overlap: f64,
    pub eligible: usize,
    pub elapsed: f64,
    pub evaluate_only: bool,
    pub version: String,
    pub log: String,
}
#[derive(Default)]
pub struct State {
    pub settings: Settings,
    pub backend: Option<PathBuf>,
    pub running: bool,
    pub message: String,
    pub outcome: Option<Outcome>,
    pub preview: bool,
    pub show_before: bool,
    pub accepted: bool,
    pub job: super::job::Job,
}

pub fn discover() -> Option<PathBuf> {
    let mut dirs: Vec<_> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join("abin"));
    }
    dirs.into_iter()
        .map(|d| d.join("3dAllineate"))
        .filter(|p| p.is_file())
        .find_map(|p| fs::canonicalize(p).ok())
}
fn cancelled(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "Refinement cancelled");
    Ok(())
}
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        for _ in 0..100 {
            let path = std::env::temp_dir().join(format!(
                "sumaru-refine-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        bail!("Unable to allocate refinement workspace")
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn stream_output(reader: &mut File, live: &mut dyn FnMut(&str)) -> Result<()> {
    let mut buffer = [0u8; 16 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        live(&String::from_utf8_lossy(&buffer[..read]));
    }
    Ok(())
}

/// Poll without pipe back-pressure; cancellation always kills and reaps the child.
fn command(
    exe: &Path,
    args: &[String],
    dir: &Path,
    name: &str,
    cancel: &AtomicBool,
    live: &mut dyn FnMut(&str),
) -> Result<String> {
    cancelled(cancel)?;
    let logfile = dir.join(format!("{name}.log"));
    let output = File::create(&logfile)?;
    let mut reader = File::open(&logfile)?;
    live(&format!(
        "\n$ {} {}\nWorking directory: {}\n",
        exe.display(),
        args.join(" "),
        dir.display()
    ));
    let mut child = Command::new(exe)
        .args(args)
        .current_dir(dir)
        .env("OMP_NUM_THREADS", "2")
        .env("AFNI_DECONFLICT", "OVERWRITE")
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(output)
        .spawn()
        .with_context(|| format!("Unable to start {}", exe.display()))?;
    let start = Instant::now();
    let status = loop {
        if let Err(error) = stream_output(&mut reader, live) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        if cancel.load(Ordering::Relaxed) || start.elapsed() > Duration::from_secs(1800) {
            let _ = child.kill();
            let _ = child.wait();
            stream_output(&mut reader, live)?;
            cancelled(cancel)?;
            bail!("AFNI exceeded the 30-minute job limit");
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.into());
            }
        }
    };
    stream_output(&mut reader, live)?;
    live(&format!("\nProcess exited: {status}\n"));
    let mut file = File::open(logfile)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(256 * 1024)))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let log = String::from_utf8_lossy(&bytes).into_owned();
    ensure!(status.success(), "AFNI failed ({status}):\n{log}");
    Ok(log)
}

/// A minimal scalar float NIfTI-1, with the full affine stored in sform.
fn write_volume(
    path: &Path,
    d: &Dataset,
    affine: DMat4,
    mask: &[bool],
    mask_only: bool,
    cancel: &AtomicBool,
) -> Result<()> {
    let dims = d.volume.dimensions;
    ensure!(
        dims.iter().all(|&n| n > 1 && n <= i16::MAX as usize),
        "Refinement requires a 3D volume (at least two voxels per axis)"
    );
    let mut h = [0u8; 352];
    h[0..4].copy_from_slice(&348_i32.to_le_bytes());
    for (i, n) in [
        3,
        dims[0] as i16,
        dims[1] as i16,
        dims[2] as i16,
        1,
        1,
        1,
        1,
    ]
    .into_iter()
    .enumerate()
    {
        h[40 + 2 * i..42 + 2 * i].copy_from_slice(&n.to_le_bytes());
    }
    h[70..72].copy_from_slice(&16_i16.to_le_bytes());
    h[72..74].copy_from_slice(&32_i16.to_le_bytes());
    for a in 0..3 {
        h[80 + a * 4..84 + a * 4]
            .copy_from_slice(&(affine.col(a).truncate().length() as f32).to_le_bytes());
    }
    h[108..112].copy_from_slice(&352_f32.to_le_bytes());
    h[112..116].copy_from_slice(&1_f32.to_le_bytes());
    h[123] = 2; // millimeters
    h[254..256].copy_from_slice(&1_i16.to_le_bytes());
    for r in 0..3 {
        for c in 0..4 {
            let at = 280 + r * 16 + c * 4;
            h[at..at + 4].copy_from_slice(&(affine.col(c)[r] as f32).to_le_bytes());
        }
    }
    h[344..348].copy_from_slice(b"n+1\0");
    let mut file = BufWriter::new(File::create(path)?);
    file.write_all(&h)?;
    for (i, (&v, &valid)) in d.volume.data.iter().zip(mask).enumerate() {
        if i % 65536 == 0 {
            cancelled(cancel)?;
        }
        let value = if mask_only {
            if valid { 1.0_f32 } else { 0.0 }
        } else if v.is_finite() {
            v
        } else {
            0.0
        };
        file.write_all(&value.to_le_bytes())?;
    }
    file.flush()?;
    Ok(())
}
fn support(d: &Dataset, cutoff: f64, cancel: &AtomicBool) -> Result<Vec<bool>> {
    // Independent of display window/level. Robust high magnitude from a bounded sample.
    let mut values: Vec<f32> = d
        .volume
        .data
        .iter()
        .step_by((d.volume.data.len() / 100_000).max(1))
        .copied()
        .filter(|v| v.is_finite() && *v != 0.0)
        .map(f32::abs)
        .collect();
    ensure!(!values.is_empty(), "Dataset has no finite nonzero signal");
    values.sort_unstable_by(f32::total_cmp);
    let threshold = values[(values.len() * 99 / 100).min(values.len() - 1)] as f64 * cutoff;
    let mut mask = Vec::with_capacity(d.volume.data.len());
    let mut low = f32::INFINITY;
    let mut high = f32::NEG_INFINITY;
    for (i, &v) in d.volume.data.iter().enumerate() {
        if i % 65536 == 0 {
            cancelled(cancel)?;
        }
        let valid = v.is_finite() && v != 0.0 && (v.abs() as f64) >= threshold;
        mask.push(valid);
        if valid {
            low = low.min(v);
            high = high.max(v);
        }
    }
    ensure!(
        high > low && (high - low) as f64 > 1e-7 * (high.abs().max(low.abs()) as f64).max(1e-20),
        "Dataset has degenerate intensity variation in its signal mask"
    );
    Ok(mask)
}
/// Sample both inputs into explicit physical cardinal coordinates. AFNI's
/// internal plumb coordinates then exactly match the staged sform.
fn working_grid(
    d: &Dataset,
    transform: DMat4,
    mask: &[bool],
    spacing: f64,
    cancel: &AtomicBool,
) -> Result<(Dataset, Vec<bool>)> {
    let corners = d.corners(transform);
    let lo = corners
        .iter()
        .fold(DVec3::splat(f64::INFINITY), |a, &p| a.min(p));
    let hi = corners
        .iter()
        .fold(DVec3::splat(f64::NEG_INFINITY), |a, &p| a.max(p));
    let origin = (lo / spacing).floor() * spacing + DVec3::splat(spacing * 0.5);
    let dims = ((hi - origin) / spacing)
        .ceil()
        .as_uvec3()
        .to_array()
        .map(|n| n as usize + 1);
    let count = dims
        .iter()
        .try_fold(1usize, |n, &d| n.checked_mul(d))
        .context("Working grid overflow")?;
    ensure!(
        count <= 64_000_000,
        "Refinement grid exceeds 64 million voxels; increase grid spacing"
    );
    let affine = DMat4::from_translation(origin) * DMat4::from_scale(DVec3::splat(spacing));
    let to_voxel = d.affine.inverse() * transform.inverse() * affine;
    let mut data = Vec::with_capacity(count);
    let mut valid = Vec::with_capacity(count);
    let od = d.volume.dimensions;
    for z in 0..dims[2] {
        cancelled(cancel)?;
        for y in 0..dims[1] {
            for x in 0..dims[0] {
                let p = to_voxel.transform_point3(DVec3::new(x as f64, y as f64, z as f64));
                if let Some(v) = sample(&d.volume, p) {
                    let q = p
                        .round()
                        .max(DVec3::ZERO)
                        .min(DVec3::from_array(od.map(|n| n as f64 - 1.)))
                        .as_uvec3();
                    data.push(v);
                    valid.push(mask[q.x as usize + od[0] * (q.y as usize + od[1] * q.z as usize)]);
                } else {
                    data.push(0.);
                    valid.push(false);
                }
            }
        }
    }
    let volume = crate::volume::Volume {
        dimensions: dims,
        data,
        space: crate::surface::VolumeSpace::new(
            dims,
            crate::surface::SurfaceTransform::from_matrix(affine.as_mat4().to_cols_array_2d()),
        )?,
        min_value: d.volume.min_value,
        max_value: d.volume.max_value,
    };
    Ok((Dataset::new(d.path.clone(), d.frame, volume), valid))
}

fn overlap(
    req: &Request,
    pose: Pose,
    moving_mask: &[bool],
    fixed_mask: &[bool],
    cancel: &AtomicBool,
) -> Result<f64> {
    let m = req.fixed.affine.inverse() * pose.matrix(req.pivot) * req.moving.affine;
    let [nx, ny, _] = req.moving.volume.dimensions;
    let mut eligible = 0;
    let mut valid = 0;
    for (i, &ok) in moving_mask.iter().enumerate() {
        if i % 65536 == 0 {
            cancelled(cancel)?;
        }
        if !ok {
            continue;
        }
        eligible += 1;
        let p = m.transform_point3(DVec3::new(
            (i % nx) as f64,
            (i / nx % ny) as f64,
            (i / (nx * ny)) as f64,
        ));
        if sample(&req.fixed.volume, p).is_some() {
            let dims = req.fixed.volume.dimensions;
            let q = p
                .round()
                .max(DVec3::ZERO)
                .min(DVec3::from_array(dims.map(|n| n as f64 - 1.0)))
                .as_uvec3();
            if fixed_mask[q.x as usize + dims[0] * (q.y as usize + dims[1] * q.z as usize)] {
                valid += 1;
            }
        }
    }
    ensure!(
        eligible >= 64,
        "Too few eligible EPI voxels ({eligible}); adjust signal cutoff or inputs"
    );
    Ok(valid as f64 / eligible as f64)
}
fn rows(text: &str, columns: usize) -> Result<Vec<Vec<f64>>> {
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|l| {
            let values: Vec<f64> = l
                .split_whitespace()
                .map(str::parse)
                .collect::<std::result::Result<_, _>>()?;
            ensure!(
                values.len() == columns && values.iter().all(|v| v.is_finite()),
                "Invalid AFNI result row: expected {columns} finite values"
            );
            Ok(values)
        })
        .collect()
}
fn matrix(text: &str) -> Result<DMat4> {
    let rows = rows(text, 12)?;
    ensure!(rows.len() == 1, "Expected one AFNI matrix");
    let v = &rows[0];
    Ok(DMat4::from_cols_array(&[
        v[0], v[4], v[8], 0., v[1], v[5], v[9], 0., v[2], v[6], v[10], 0., v[3], v[7], v[11], 1.,
    ]))
}
fn costs(text: &str, metric: Metric, count: usize) -> Result<Vec<f64>> {
    let header = text
        .lines()
        .find(|l| l.contains("___"))
        .context("Missing AFNI cost column names")?;
    let names: Vec<_> = header
        .split_whitespace()
        .filter(|w| *w != "#" && *w != "___")
        .collect();
    let column = names
        .iter()
        .position(|&n| n == metric.code())
        .context("Selected cost absent from AFNI results")?;
    let data = rows(text, names.len())?;
    ensure!(data.len() == count, "Unexpected AFNI cost row count");
    Ok(data.iter().map(|r| r[column]).collect())
}
fn common(req: &Request) -> Vec<String> {
    [
        "-base",
        "moving.nii",
        "-source",
        "fixed.nii",
        "-weight",
        "weight.nii",
        "-source_mask",
        "fixed_mask.nii",
        "-cost",
        req.settings.metric.code(),
        "-nocmass",
        "-nmatch",
        "100%",
        "-interp",
        "linear",
        "-fineblur",
        "0",
        "-ignout",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

pub(super) fn overlap_loss_warning(before: f64, after: f64, threshold: f64) -> Option<String> {
    let loss = before - after;
    (loss > threshold + 1e-9).then(|| format!(
        "Warning: signal-mask overlap decreased {:.3} percentage points ({:.3}% -> {:.3}%; advisory {:.3} pp). Candidate retained for Before/After review; inspect slices before accepting.",
        loss * 100., before * 100., after * 100., threshold * 100.
    ))
}

/// Absolute mask overlap is advisory for partial-coverage and cross-contrast data.
/// Only insufficient paired support prevents a job from starting.
fn check_seed_support(
    req: &Request,
    fraction: f64,
    eligible: usize,
    progress: &mut dyn FnMut(&str),
) -> Result<()> {
    let paired = (fraction * eligible as f64).round() as usize;
    ensure!(
        paired >= 64,
        "Too few overlapping signal samples ({paired}); at least 64 are needed to evaluate a cost. Inspect placement or signal cutoff."
    );
    progress(&format!(
        "Signal-mask overlap {:.1}% ({paired} paired voxels). This is not an alignment-quality score.",
        fraction * 100.
    ));
    if fraction < req.settings.min_overlap {
        progress(&format!(
            "Warning: signal-mask overlap {:.1}% is below the advisory {:.1}% threshold. Continuing; inspect slab edges/slices before accepting.",
            fraction * 100.,
            req.settings.min_overlap * 100.
        ));
    }
    Ok(())
}

fn validate(req: &Request) -> Result<()> {
    let settings = &req.settings;
    ensure!(
        req.fixed
            .volume
            .dimensions
            .iter()
            .chain(req.moving.volume.dimensions.iter())
            .all(|&n| n > 1),
        "Refinement requires 3D inputs with at least two voxels per axis; single-slice registration is not supported"
    );
    ensure!(
        [
            settings.shift_mm,
            settings.rotation_deg,
            settings.cutoff,
            settings.resolution_mm,
            settings.min_overlap,
            settings.max_overlap_loss
        ]
        .iter()
        .all(|v| v.is_finite()),
        "Nonfinite refinement settings"
    );
    ensure!(
        (0.0..=30.0).contains(&settings.shift_mm)
            && (0.0..=30.0).contains(&settings.rotation_deg)
            && (0.25..=5.0).contains(&settings.resolution_mm)
            && (0.0..=0.9).contains(&settings.cutoff)
            && (0.0..=1.0).contains(&settings.min_overlap)
            && (0.0..=1.0).contains(&settings.max_overlap_loss),
        "Invalid refinement bounds or support settings"
    );
    ensure!(
        req.evaluate_only || settings.shift_mm > 0.0 || settings.rotation_deg > 0.0,
        "All rigid parameters are locked; use Evaluate current alignment"
    );
    Ok(())
}

#[cfg(test)]
pub fn run(
    exe: &Path,
    req: Request,
    cancel: Arc<AtomicBool>,
    progress: impl FnMut(&str),
) -> Result<Outcome> {
    run_with_output(exe, req, cancel, progress, |_| {})
}

pub fn run_with_output(
    exe: &Path,
    req: Request,
    cancel: Arc<AtomicBool>,
    mut progress: impl FnMut(&str),
    mut live: impl FnMut(&str),
) -> Result<Outcome> {
    if req.settings.backend == Backend::Native {
        return native::run(req, cancel, progress);
    }
    let started = Instant::now();
    let scratch = Scratch::new()?;
    let dir = &scratch.0;
    let settings = &req.settings;
    validate(&req)?;
    progress("Preparing selected volumes and signal masks");
    let fixed_mask = support(&req.fixed, settings.cutoff, &cancel)?;
    let moving_mask = support(&req.moving, settings.cutoff, &cancel)?;
    let seed_overlap = overlap(&req, req.seed, &moving_mask, &fixed_mask, &cancel)?;
    check_seed_support(
        &req,
        seed_overlap,
        moving_mask.iter().filter(|&&v| v).count(),
        &mut progress,
    )?;
    progress("Checking AFNI capabilities (help captured, not an alignment run)");
    live("AFNI capability probe: -help (full help text omitted)\n");
    let help = command(
        exe,
        &["-help".into()],
        dir,
        "capabilities",
        &cancel,
        &mut |_| {},
    )?;
    for flag in [
        "-allcostX1D",
        "-1Dmatrix_save",
        "-onepass",
        "-source_mask",
        settings.metric.code(),
    ] {
        ensure!(
            help.contains(flag),
            "Installed AFNI lacks required capability {flag}"
        );
    }
    let seed = req.seed.matrix(req.pivot);
    // Recenter both staging headers so shift/rotation bounds refer to the seeded EPI center.
    let center = seed.transform_point3(req.pivot);
    let recenter = DMat4::from_translation(-center);
    progress("Reslicing cardinal working grids");
    let (working_fixed, working_fixed_mask) = working_grid(
        &req.fixed,
        recenter,
        &fixed_mask,
        settings.resolution_mm,
        &cancel,
    )?;
    let (working_moving, working_moving_mask) = working_grid(
        &req.moving,
        recenter * seed,
        &moving_mask,
        settings.resolution_mm,
        &cancel,
    )?;
    ensure!(
        working_moving_mask.iter().filter(|&&v| v).count() >= 64,
        "Too few EPI samples on refinement grid; reduce grid spacing"
    );
    write_volume(
        &dir.join("fixed.nii"),
        &working_fixed,
        working_fixed.affine,
        &working_fixed_mask,
        false,
        &cancel,
    )?;
    write_volume(
        &dir.join("fixed_mask.nii"),
        &working_fixed,
        working_fixed.affine,
        &working_fixed_mask,
        true,
        &cancel,
    )?;
    write_volume(
        &dir.join("moving.nii"),
        &working_moving,
        working_moving.affine,
        &working_moving_mask,
        false,
        &cancel,
    )?;
    write_volume(
        &dir.join("weight.nii"),
        &working_moving,
        working_moving.affine,
        &working_moving_mask,
        true,
        &cancel,
    )?;
    drop((
        working_fixed,
        working_moving,
        working_fixed_mask,
        working_moving_mask,
    ));
    let mut pose = req.seed;
    let mut compare = "0 0 0 0 0 0 1 1 1 0 0 0\n".to_owned();
    let mut log = String::new();
    if !req.evaluate_only {
        progress("Optimizing bounded rigid refinement (AFNI)");
        let mut args = common(&req);
        args.extend(
            [
                "-warp",
                "shift_rotate",
                "-onepass",
                "-1Dmatrix_save",
                "delta.1D",
                "-1Dparam_save",
                "params.1D",
            ]
            .into_iter()
            .map(str::to_owned),
        );
        for (bound, first) in [(settings.shift_mm, 1), (settings.rotation_deg, 4)] {
            for p in first..first + 3 {
                if bound == 0. {
                    args.extend(["-parfix".into(), p.to_string(), "0".into()]);
                } else {
                    args.extend([
                        "-parang".into(),
                        p.to_string(),
                        (-bound).to_string(),
                        bound.to_string(),
                    ]);
                }
            }
        }
        log = command(exe, &args, dir, "optimize", &cancel, &mut live)?;
        let delta = matrix(&fs::read_to_string(dir.join("delta.1D"))?)?;
        let c = DMat4::from_scale(DVec3::new(-1., -1., 1.));
        let ras_delta = c * delta * c;
        let params = rows(&fs::read_to_string(dir.join("params.1D"))?, 6)?;
        ensure!(params.len() == 1, "Expected one rigid parameter row");
        for (i, &v) in params[0].iter().enumerate() {
            ensure!(
                v.abs()
                    <= if i < 3 {
                        settings.shift_mm + 1e-3
                    } else {
                        settings.rotation_deg + 1e-3
                    },
                "AFNI result exceeded requested search bounds"
            );
        }
        let composed = recenter.inverse() * ras_delta * recenter * seed;
        pose = Pose::from_matrix(composed, req.pivot)?;
        compare.push_str(
            &params[0]
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
        compare.push_str(" 1 1 1 0 0 0\n");
    }
    progress("Comparing costs and checking EPI overlap");
    let candidate_overlap = overlap(&req, pose, &moving_mask, &fixed_mask, &cancel)?;
    check_seed_support(
        &req,
        candidate_overlap,
        moving_mask.iter().filter(|&&v| v).count(),
        &mut |_| {},
    )
    .context("Candidate support check")?;
    if let Some(warning) =
        overlap_loss_warning(seed_overlap, candidate_overlap, settings.max_overlap_loss)
    {
        progress(&warning);
    }
    fs::write(dir.join("compare.1D"), compare)?;
    let mut args = common(&req);
    args.extend(
        ["-allcostX1D", "compare.1D", "costs.1D"]
            .into_iter()
            .map(str::to_owned),
    );
    log.push_str(&command(exe, &args, dir, "evaluate", &cancel, &mut live)?);
    let values = costs(
        &fs::read_to_string(dir.join("costs.1D"))?,
        settings.metric,
        if req.evaluate_only { 1 } else { 2 },
    )?;
    cancelled(&cancel)?;
    let version = log
        .lines()
        .find(|l| l.contains("AFNI version="))
        .unwrap_or("AFNI version not reported")
        .to_owned();
    Ok(Outcome {
        seed: req.seed,
        pose,
        revision: req.revision,
        settings: req.settings,
        seed_cost: values[0],
        candidate_cost: *values.last().unwrap(),
        seed_overlap,
        candidate_overlap,
        eligible: moving_mask.iter().filter(|&&v| v).count(),
        elapsed: started.elapsed().as_secs_f64(),
        evaluate_only: req.evaluate_only,
        version,
        log,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{
        surface::{SurfaceTransform, VolumeSpace},
        volume::Volume,
    };
    pub fn stage_original(d: &Dataset, path: &Path) {
        write_volume(
            path,
            d,
            d.affine,
            &vec![true; d.volume.data.len()],
            false,
            &AtomicBool::new(false),
        )
        .unwrap();
    }
    fn signal(p: DVec3) -> f32 {
        let mut v = 2.0;
        for (c, r, a) in [
            (DVec3::new(18., 21., 23.), 5., 100.),
            (DVec3::new(29., 30., 20.), 4., 70.),
            (DVec3::new(30., 17., 31.), 3., 130.),
            (DVec3::new(17., 31., 29.), 3., 90.),
        ] {
            v += a * (-p.distance_squared(c) / (2. * r * r)).exp();
        }
        v as f32
    }
    fn dataset(dims: [usize; 3], affine: DMat4, offset: DVec3, invert: bool) -> Dataset {
        let mut data = Vec::new();
        for z in 0..dims[2] {
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    let v = signal(DVec3::new(x as f64, y as f64, z as f64) + offset);
                    data.push(if invert { 200. - v } else { v });
                }
            }
        }
        let volume = Volume {
            dimensions: dims,
            data,
            space: VolumeSpace::new(
                dims,
                SurfaceTransform::from_matrix(affine.as_mat4().to_cols_array_2d()),
            )
            .unwrap(),
            min_value: 0.,
            max_value: 200.,
        };
        Dataset::new("synthetic.nii".into(), 0, volume)
    }
    pub fn request(invert: bool) -> Request {
        let affine = DMat4::from_translation(DVec3::new(-30., -25., -20.))
            * DMat4::from_rotation_z(0.2)
            * DMat4::from_scale(DVec3::new(1.2, 1.3, 1.4));
        let fixed = dataset([48; 3], affine, DVec3::ZERO, false);
        let offset = DVec3::new(10., 10., 15.);
        let moving = dataset(
            [28, 28, 18],
            affine * DMat4::from_translation(offset),
            offset,
            invert,
        );
        let pivot = moving.center();
        Request {
            fixed,
            moving,
            pivot,
            seed: Pose {
                shift: [1.2, -1., 0.7],
                angles: [0.7, -0.4, 0.5],
            },
            revision: 9,
            settings: Settings {
                metric: if invert {
                    Metric::Lpc
                } else {
                    Metric::Correlation
                },
                shift_mm: 3.,
                rotation_deg: 2.,
                cutoff: 0.,
                ..Default::default()
            },
            evaluate_only: false,
        }
    }
    #[test]
    fn native_costs_evaluate_and_recover_oblique_seed() {
        for metric in Metric::ALL {
            let mut r = request(false);
            r.settings.backend = Backend::Native;
            r.settings.metric = metric;
            r.evaluate_only = true;
            let result = run(
                Path::new("unused"),
                r,
                Arc::new(AtomicBool::new(false)),
                |_| {},
            )
            .unwrap();
            assert!(
                result.seed_cost.is_finite() && result.seed_cost < 1e37,
                "{metric:?}"
            );
        }
        for invert in [false, true] {
            let mut r = request(invert);
            r.settings.backend = Backend::Native;
            let pivot = r.pivot;
            let points = r.moving.corners(DMat4::IDENTITY);
            let result = run(
                Path::new("unused"),
                r,
                Arc::new(AtomicBool::new(false)),
                |_| {},
            )
            .unwrap();
            eprintln!(
                "Native {invert}: {} -> {}, {:?}",
                result.seed_cost, result.candidate_cost, result.pose
            );
            assert!(result.candidate_cost < result.seed_cost);
            for p in points {
                assert!(result.pose.matrix(pivot).transform_point3(p).distance(p) < 1.0);
            }
        }
    }

    #[test]
    #[ignore = "requires supplied real 7T dataset paths in SUMARU_7T_FIXED and SUMARU_7T_MOVING"]
    fn real_7t_refinement_smoke() {
        let fixed = Dataset::read(std::env::var("SUMARU_7T_FIXED").unwrap().into(), 0).unwrap();
        let moving = Dataset::read(std::env::var("SUMARU_7T_MOVING").unwrap().into(), 0).unwrap();
        for backend in [Backend::Afni, Backend::Native] {
            let request = Request {
                fixed: fixed.clone(),
                moving: moving.clone(),
                seed: Pose::default(),
                pivot: moving.center(),
                revision: 0,
                settings: Settings {
                    backend,
                    shift_mm: 2.,
                    rotation_deg: 2.,
                    ..Default::default()
                },
                evaluate_only: false,
            };
            let result = run(
                &discover().unwrap_or_default(),
                request,
                Arc::new(AtomicBool::new(false)),
                |m| eprintln!("{m}"),
            )
            .unwrap();
            eprintln!(
                "REAL {backend:?}: cost {} -> {}; overlap {} -> {}; elapsed {}; pose {:?}",
                result.seed_cost,
                result.candidate_cost,
                result.seed_overlap,
                result.candidate_overlap,
                result.elapsed,
                result.pose
            );
            assert!(result.candidate_cost.is_finite());
        }
    }

    #[test]
    fn staged_header_preserves_seeded_oblique_world_positions_and_samples() {
        let r = request(false);
        let tmp = Scratch::new().unwrap();
        let cancel = AtomicBool::new(false);
        let transform = DMat4::from_translation(-r.seed.matrix(r.pivot).transform_point3(r.pivot))
            * r.seed.matrix(r.pivot)
            * r.moving.affine;
        let mask = support(&r.moving, 0., &cancel).unwrap();
        let path = tmp.0.join("seed.nii");
        write_volume(&path, &r.moving, transform, &mask, false, &cancel).unwrap();
        let v = Volume::read_frame(&path, 0).unwrap();
        assert_eq!(v.data, r.moving.volume.data);
        let p = DVec3::new(4., 8., 2.);
        let actual = DVec3::from_array(
            v.space
                .voxel_to_world(p.as_vec3().to_array())
                .map(f64::from),
        );
        assert!(actual.distance(transform.transform_point3(p)) < 1e-5);
    }
    #[test]
    fn overlap_loss_is_a_precise_review_warning_not_a_rejection() {
        let warning = overlap_loss_warning(0.4144, 0.3941, 0.02).unwrap();
        assert!(warning.contains("2.030 percentage points"));
        assert!(warning.contains("Candidate retained"));
        assert!(overlap_loss_warning(0.4144, 0.4144, 0.02).is_none());
        assert!(overlap_loss_warning(0.4144, 0.42, 0.02).is_none());
        assert!(overlap_loss_warning(0.4144, 0.4044, 0.02).is_none());
    }

    #[test]
    fn low_absolute_overlap_warns_for_evaluation_and_refinement_but_empty_support_fails() {
        for evaluate_only in [false, true] {
            let mut req = request(false);
            req.evaluate_only = evaluate_only;
            let mut messages = Vec::new();
            check_seed_support(&req, 0.388, 10_000, &mut |m| messages.push(m.to_owned())).unwrap();
            assert!(
                messages
                    .iter()
                    .any(|m| m.contains("Warning:") && m.contains("Continuing"))
            );
            assert!(check_seed_support(&req, 0., 10_000, &mut |_| {}).is_err());
            assert!(check_seed_support(&req, 0.01, 100, &mut |_| {}).is_err());
        }
    }

    #[test]
    fn overlap_rejects_outside_volume_and_degenerate_support() {
        let r = request(false);
        let c = AtomicBool::new(false);
        let fm = support(&r.fixed, 0., &c).unwrap();
        let mm = support(&r.moving, 0., &c).unwrap();
        assert_eq!(overlap(&r, Pose::default(), &mm, &fm, &c).unwrap(), 1.);
        assert_eq!(
            overlap(
                &r,
                Pose {
                    shift: [1000., 0., 0.],
                    ..Default::default()
                },
                &mm,
                &fm,
                &c
            )
            .unwrap(),
            0.
        );
        let mut flat = r.moving.clone();
        Arc::make_mut(&mut flat.volume).data.fill(1.);
        assert!(support(&flat, 0., &c).is_err());
    }
    #[test]
    fn parses_named_cost_columns_and_rejects_bad_matrices() {
        assert_eq!(
            costs(
                "# ___ mi ___ ___ ls ___\n2 0.5\n1 0.1\n",
                Metric::Correlation,
                2
            )
            .unwrap(),
            [0.5, 0.1]
        );
        assert!(matrix("1 0 0 NaN 0 1 0 0 0 0 1 0").is_err());
        assert!(costs("# ___ ls ___\nNaN", Metric::Correlation, 1).is_err());
        assert!(rows("0 0 0 0 0 0", 12).is_err());
    }
    #[test]
    fn cancellation_and_missing_backend_leave_no_result() {
        let r = request(false);
        let c = Arc::new(AtomicBool::new(true));
        assert!(
            run(Path::new("/missing/3dAllineate"), r, c, |_| {})
                .err()
                .unwrap()
                .to_string()
                .contains("cancelled")
        );
        let r = request(false);
        assert!(
            run(
                Path::new("/missing/3dAllineate"),
                r,
                Arc::new(AtomicBool::new(false)),
                |_| {}
            )
            .is_err()
        );
    }
    #[cfg(unix)]
    #[test]
    fn process_streams_stdout_stderr_before_exit_and_retains_failure_output() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = Scratch::new().unwrap();
        let executable = tmp.0.join("test-process");
        fs::write(&executable, "#!/bin/sh\nprintf 'stdout-live\n'\nprintf 'stderr-live\n' >&2\nsleep 0.3\ntouch finished\nprintf 'failure-tail\n' >&2\nexit 7\n").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let mut stdout_live = false;
        let mut stderr_live = false;
        let mut console = String::new();
        let error = command(
            &executable,
            &[],
            &tmp.0,
            "test",
            &AtomicBool::new(false),
            &mut |text| {
                if !tmp.0.join("finished").exists() {
                    stdout_live |= text.contains("stdout-live");
                    stderr_live |= text.contains("stderr-live");
                }
                console.push_str(text);
            },
        )
        .unwrap_err();
        assert!(
            stdout_live && stderr_live,
            "output must arrive before process exit"
        );
        assert!(console.contains("failure-tail"));
        assert!(error.to_string().contains("failure-tail"));
    }

    #[test]
    fn cancellation_kills_and_reaps_running_process() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = Scratch::new().unwrap();
        let executable = tmp.0.join("slow");
        fs::write(&executable, "#!/bin/sh\nexec sleep 30\n").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let token = Arc::new(AtomicBool::new(false));
        let cancel = token.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            cancel.store(true, Ordering::Relaxed);
        });
        let start = Instant::now();
        assert!(
            command(&executable, &[], &tmp.0, "slow", &token, &mut |_| {})
                .unwrap_err()
                .to_string()
                .contains("cancelled")
        );
        assert!(start.elapsed() < Duration::from_secs(2));
        t.join().unwrap();
    }
    #[test]
    #[ignore = "requires installed AFNI 3dAllineate; exercises actual rigid optimization"]
    fn afni_recovers_seeded_oblique_slab_and_inverted_contrast() {
        let exe = discover().expect("AFNI required");
        for invert in [false, true] {
            let r = request(invert);
            let pivot = r.pivot;
            let points = r.moving.corners(DMat4::IDENTITY);
            let outcome = run(&exe, r, Arc::new(AtomicBool::new(false)), |m| {
                eprintln!("{m}")
            })
            .unwrap();
            eprintln!(
                "{invert}: seed {} candidate {}, {:?}",
                outcome.seed_cost, outcome.candidate_cost, outcome.pose
            );
            assert!(outcome.candidate_cost < outcome.seed_cost);
            assert!(outcome.candidate_overlap > 0.99);
            let matrix = outcome.pose.matrix(pivot);
            for p in points {
                assert!(
                    matrix.transform_point3(p).distance(p) < 0.8,
                    "recovery error at {p:?}"
                );
            }
            assert_eq!(outcome.revision, 9);
        }
        for metric in Metric::ALL {
            let mut r = request(false);
            r.evaluate_only = true;
            r.settings.metric = metric;
            let seed = r.seed;
            let result = run(&exe, r, Arc::new(AtomicBool::new(false)), |_| {}).unwrap();
            assert_eq!(result.pose, seed);
            assert_eq!(result.seed_cost, result.candidate_cost);
            assert!(result.seed_cost.is_finite());
        }
        let mut r = request(false);
        r.settings.rotation_deg = 0.;
        let angles = r.seed.angles;
        let result = run(&exe, r, Arc::new(AtomicBool::new(false)), |_| {}).unwrap();
        for (got, expected) in result.pose.angles.iter().zip(angles) {
            assert!((got - expected).abs() < 1e-4);
        }
    }
}
