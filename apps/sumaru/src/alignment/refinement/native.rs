//! Native afni-core cost kernels with a bounded, cancellable rigid pattern search.
use super::*;
use afni_core::registration_cost::{CostOptions, CostSpec, HistogramOptions, LocalBlocks};

pub(super) fn run(
    req: Request,
    cancel: Arc<AtomicBool>,
    mut progress: impl FnMut(&str),
) -> Result<Outcome> {
    validate(&req)?;
    cancelled(&cancel)?;
    let started = Instant::now();
    progress("Preparing native signal masks");
    let fm = support(&req.fixed, req.settings.cutoff, &cancel)?;
    let mm = support(&req.moving, req.settings.cutoff, &cancel)?;
    let seed_overlap = overlap(&req, req.seed, &mm, &fm, &cancel)?;
    check_seed_support(
        &req,
        seed_overlap,
        mm.iter().filter(|&&v| v).count(),
        &mut progress,
    )?;
    let seed = req.seed.matrix(req.pivot);
    let recenter = DMat4::from_translation(-seed.transform_point3(req.pivot));
    progress("Preparing native cardinal working grids");
    let spacing = req.settings.resolution_mm;
    let (fixed, fmask) = working_grid(&req.fixed, recenter, &fm, spacing, &cancel)?;
    let (moving, mmask) = working_grid(&req.moving, recenter * seed, &mm, spacing, &cancel)?;
    let eligible: Vec<_> = mmask
        .iter()
        .enumerate()
        .filter_map(|(i, &ok)| ok.then_some(i))
        .collect();
    ensure!(
        eligible.len() >= 64,
        "Too few native working samples; reduce grid spacing"
    );
    // Evenly distribute at most 32768 deterministic samples over eligible support.
    let count = eligible.len().min(32768);
    let dims = moving.volume.dimensions;
    let indexes: Vec<_> = (0..count)
        .map(|i| eligible[i * eligible.len() / count])
        .collect();
    let voxels: Vec<_> = indexes
        .iter()
        .map(|&i| [i % dims[0], i / dims[0] % dims[1], i / (dims[0] * dims[1])])
        .collect();
    let points: Vec<_> = voxels
        .iter()
        .map(|p| {
            moving
                .affine
                .transform_point3(DVec3::from_array(p.map(|v| v as f64)))
        })
        .collect();
    let base: Vec<_> = indexes.iter().map(|&i| moving.volume.data[i]).collect();
    let spec: CostSpec = req.settings.metric.code().parse()?;
    let blocks = if spec.function.is_local() {
        Some(LocalBlocks::for_volume(
            dims,
            [spacing as f32; 3],
            Some(&voxels),
            0.,
        )?)
    } else {
        None
    };
    let range = |v: &[f32], mask: Option<&[bool]>| {
        v.iter()
            .enumerate()
            .filter(|(i, _)| mask.is_none_or(|m| m[*i]))
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), (_, v)| {
                (lo.min(*v), hi.max(*v))
            })
    };
    let histogram = HistogramOptions {
        ranges: Some([range(&fixed.volume.data, Some(&fmask)), range(&base, None)]),
        ..Default::default()
    };
    let to_fixed = fixed.affine.inverse();
    let fd = fixed.volume.dimensions;
    let mut source = vec![0.; count];
    let mut weights = vec![0.; count];
    let fixed_count = fmask.iter().filter(|&&v| v).count();
    let denominator = eligible.len().min(fixed_count).max(1) as f64;
    let mut evaluate = |params: [f64; 6]| -> Result<(f64, f64)> {
        cancelled(&cancel)?;
        let pose = Pose {
            shift: [params[0], params[1], params[2]],
            angles: [params[3], params[4], params[5]],
        };
        let matrix = to_fixed * pose.matrix(DVec3::ZERO);
        let mut hits = 0;
        for (i, &point) in points.iter().enumerate() {
            if i % 4096 == 0 {
                cancelled(&cancel)?;
            }
            let p = matrix.transform_point3(point);
            source[i] = 0.;
            weights[i] = 0.;
            if let Some(v) = sample(&fixed.volume, p) {
                let q = p
                    .round()
                    .max(DVec3::ZERO)
                    .min(DVec3::from_array(fd.map(|n| n as f64 - 1.)))
                    .as_uvec3();
                if fmask[q.x as usize + fd[0] * (q.y as usize + fd[1] * q.z as usize)] {
                    source[i] = v;
                    weights[i] = 1.;
                    hits += 1;
                }
            }
        }
        let fraction = hits as f64 / count as f64;
        if hits < 64 {
            return Ok((1e38, fraction));
        }
        let options = CostOptions {
            weights: Some(&weights),
            histogram: histogram.clone(),
            blocks: blocks.as_ref(),
            overlap_fraction: Some((fraction * eligible.len() as f64 / denominator).min(1.) as f32),
            ..Default::default()
        };
        let value = spec.evaluate(&source, &base, &options)?;
        Ok((value, fraction))
    };
    progress("Evaluating manual seed with afni-core");
    let (seed_cost, _) = evaluate([0.; 6])?;
    ensure!(
        seed_cost < 1e37 && seed_cost.is_finite(),
        "Native seed cost is degenerate; inspect signal support or working grid"
    );
    let bounds = [
        req.settings.shift_mm,
        req.settings.shift_mm,
        req.settings.shift_mm,
        req.settings.rotation_deg,
        req.settings.rotation_deg,
        req.settings.rotation_deg,
    ];
    let mut parameters = [0.; 6];
    let mut best = seed_cost;
    let mut calls = 1;
    let mut step = bounds.map(|v| v * 0.5);
    let mut stop = "evaluation only";
    if !req.evaluate_only {
        stop = "step tolerance reached";
        while step.iter().any(|&v| v >= 0.025) {
            let mut improved = false;
            for axis in 0..6 {
                if step[axis] < 0.025 {
                    continue;
                }
                let origin = parameters;
                let mut selected = parameters;
                for direction in [-1., 1.] {
                    let mut trial = origin;
                    trial[axis] =
                        (trial[axis] + direction * step[axis]).clamp(-bounds[axis], bounds[axis]);
                    if trial == origin {
                        continue;
                    }
                    let (cost, _) = evaluate(trial)?;
                    calls += 1;
                    if cost < best - 1e-8 {
                        best = cost;
                        selected = trial;
                        improved = true;
                    }
                }
                parameters = selected;
            }
            progress(&format!(
                "Native search: {calls} evaluations · cost {best:.6}"
            ));
            if calls >= 480 {
                stop = "evaluation budget reached";
                break;
            }
            if !improved {
                step = step.map(|v| v * 0.5);
            }
        }
    }
    let delta = Pose {
        shift: [parameters[0], parameters[1], parameters[2]],
        angles: [parameters[3], parameters[4], parameters[5]],
    }
    .matrix(DVec3::ZERO);
    let pose = if req.evaluate_only {
        req.seed
    } else {
        Pose::from_matrix(recenter.inverse() * delta * recenter * seed, req.pivot)?
    };
    let candidate_overlap = overlap(&req, pose, &mm, &fm, &cancel)?;
    check_seed_support(
        &req,
        candidate_overlap,
        mm.iter().filter(|&&v| v).count(),
        &mut |_| {},
    )
    .context("Candidate support check")?;
    if let Some(warning) = overlap_loss_warning(
        seed_overlap,
        candidate_overlap,
        req.settings.max_overlap_loss,
    ) {
        progress(&warning);
    }
    cancelled(&cancel)?;
    Ok(Outcome {
        seed: req.seed,
        pose,
        revision: req.revision,
        settings: req.settings,
        seed_cost,
        candidate_cost: best,
        seed_overlap,
        candidate_overlap,
        eligible: mm.iter().filter(|&&v| v).count(),
        elapsed: started.elapsed().as_secs_f64(),
        evaluate_only: req.evaluate_only,
        version: "afni-core 4584359 cost kernels; sumaru bounded coordinate search".into(),
        log: format!(
            "Native afni-core paired-sample costs. {count} deterministic samples; {calls} evaluations; stop: {stop}. Fixed histogram ranges; trilinear working-grid sampling. Local blocks built in physical millimeters. No AFNI optimizer equivalence claimed."
        ),
    })
}
