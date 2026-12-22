//! Register one scalar source frame to a base with a reusable CPU or GPU search.
use afni_core::qwarp::{HermiteOptimizer, HermiteScope};
use afni_core::registration::{Frame, Model, Registration};
use afni_io::{aff12::Aff12File, geometry::dicom_to_ras, prelude::*};
use anyhow::{Result, ensure};
use clap::{Parser, ValueEnum};
use std::{fs::OpenOptions, io::Write, time::Instant};

#[derive(Debug, Copy, Clone, ValueEnum)]
enum Backend {
    Auto,
    Cpu,
    Gpu,
}

#[derive(Debug, Copy, Clone, ValueEnum)]
enum Warp {
    Translation,
    Rigid,
    Srs,
    Affine,
}

#[derive(Parser)]
#[command(about = "Experimental AFNI ls affine registration of same-contrast images")]
struct Args {
    /// Reference volume, optionally with a single frame selector.
    base: String,
    /// Moving volume, optionally with a single frame selector.
    source: String,
    /// New output prefix for .nii and .aff12.1D files.
    prefix: String,
    #[arg(long, value_enum, default_value = "auto")]
    backend: Backend,
    #[arg(long, value_enum, default_value = "affine")]
    model: Warp,
    /// Experimental nonlinear refinement. Also save _WARP.nii (includes affine).
    #[arg(long)]
    qwarp: bool,
    /// Use multiscale Hermite patches and strain penalties for --qwarp.
    #[arg(long, requires = "qwarp")]
    hermite: bool,
    /// Stop after the five global Hermite stages (compare with 3dQwarp -maxlev 0).
    #[arg(long, requires = "hermite")]
    global_only: bool,
    /// Use Powell NEWUOA for every Hermite stage.
    #[arg(long, requires = "hermite", conflicts_with = "newuoa_through")]
    newuoa: bool,
    /// Run NEWUOA through this level (0 = global only), then the batched solver.
    #[arg(long, requires = "hermite")]
    newuoa_through: Option<usize>,
    /// GPU NEWUOA with dense scoring through level 2, then batched refinement.
    #[arg(long, requires = "hermite", conflicts_with_all = ["newuoa", "newuoa_through"])]
    dense_start: bool,
    /// Dense GPU composition and AFNI cell strain, NEWUOA through at least level 2.
    #[arg(long, requires = "hermite", conflicts_with = "dense_start")]
    dense_strain: bool,
    /// Anatomical GIFTI already in source scanner RAS mm. Repeat for both hemispheres.
    #[arg(long)]
    surface_ras: Vec<String>,
    /// Use this DICOM base-to-source .aff12.1D instead of fitting an affine.
    #[arg(long, conflicts_with = "model")]
    apply_affine: Option<String>,
}

fn frame<'a>(reader: &VolumeReader, values: &'a [f32]) -> Result<Frame<'a>> {
    // The RAS/DICOM output-axis sign flip is its own inverse.
    Ok(Frame::new(
        reader.dimensions(),
        values,
        dicom_to_ras(&reader.ijk_to_ras()),
    )?)
}

fn main() -> Result<()> {
    let start = Instant::now();
    let a = Args::parse();
    let nii = format!("{}.nii", a.prefix);
    let field = format!("{}_WARP.nii", a.prefix);
    ensure!(
        !a.qwarp || !std::path::Path::new(&field).exists(),
        "warp output already exists"
    );
    let matrix = format!("{}.aff12.1D", a.prefix);
    ensure!(
        !std::path::Path::new(&nii).exists() && !std::path::Path::new(&matrix).exists(),
        "output already exists"
    );
    let surfaces: Vec<_> = a
        .surface_ras
        .iter()
        .enumerate()
        .map(|(i, path)| {
            let out = format!("{}.{}.surf.gii", a.prefix, i);
            ensure!(!std::path::Path::new(&out).exists(), "{out} already exists");
            Ok((out, read_mesh(path)?))
        })
        .collect::<Result<_>>()?;
    let mut base = VolumeReader::open(&a.base)?;
    let mut source = VolumeReader::open(&a.source)?;
    ensure!(
        base.nvols() == 1 && source.nvols() == 1,
        "select one scalar frame per volume"
    );
    let x = base.frame(0)?;
    let y = source.frame(0)?;
    let pair = Registration {
        base: frame(&base, &x)?,
        source: frame(&source, &y)?,
    };
    let model = match a.model {
        Warp::Translation => Model::Translation,
        Warp::Rigid => Model::Rigid,
        Warp::Srs => Model::ShiftRotateScale,
        Warp::Affine => Model::Affine,
    };
    let loaded = Instant::now();
    let mut gpu = match a.backend {
        Backend::Cpu => None,
        Backend::Gpu => Some(afni_gpu::GpuRegistration::new(&pair)?),
        Backend::Auto => match afni_gpu::GpuRegistration::new(&pair) {
            Ok(device) => Some(device),
            Err(e) => {
                eprintln!("GPU unavailable ({e}), using CPU");
                None
            }
        },
    };
    let ready = Instant::now();
    let transform = if let Some(path) = a.apply_affine {
        afni_io::aff12::read_aff12_transform(path)?
    } else {
        let fit = match &mut gpu {
            Some(g) => g.allineate(model)?,
            None => pair.allineate(model)?,
        };
        println!(
            "{:?} stride={} trials={} ls={:.7}->{:.7}",
            a.model, fit.stride, fit.evaluations, fit.initial_cost, fit.cost
        );
        fit.base_to_source
    };
    let solved = Instant::now();
    let pull = pair.pull(&transform)?;
    let scope = if a.global_only {
        HermiteScope::Global
    } else {
        HermiteScope::Full
    };
    let method = if a.newuoa {
        HermiteOptimizer::Newuoa
    } else if let Some(level) = a.newuoa_through {
        HermiteOptimizer::Hybrid(level)
    } else {
        HermiteOptimizer::default()
    };
    ensure!(!a.dense_start || gpu.is_some(), "--dense-start needs a GPU");
    ensure!(
        !a.dense_strain || gpu.is_some(),
        "--dense-strain needs a GPU"
    );
    let warp = if a.qwarp {
        Some(match &mut gpu {
            Some(g) if a.dense_strain => g.qwarp_hermite_dense_through(
                pull,
                scope,
                if a.newuoa {
                    usize::MAX
                } else {
                    a.newuoa_through.unwrap_or(2)
                },
            )?,
            Some(g) if a.dense_start => g.qwarp_hermite_dense_start(pull, scope)?,
            Some(g) if a.hermite => g.qwarp_hermite_optimized(pull, scope, method)?,
            None if a.hermite => pair.qwarp_hermite_optimized(pull, scope, method)?,
            Some(g) => g.qwarp(pull)?,
            None => pair.qwarp(pull)?,
        })
    } else {
        None
    };
    let refined = Instant::now();
    let (result, displacement) = if let Some(w) = &warp {
        let d = match &mut gpu {
            Some(g) => g.deform(w)?,
            None => pair.deform(w)?,
        };
        (d.image, Some(d.displacement))
    } else {
        (
            match &mut gpu {
                Some(g) => g.resample(&pull)?,
                None => pair.resample(&pull)?,
            },
            None,
        )
    };
    let mapped = Instant::now();
    let surfaces = surfaces
        .into_iter()
        .map(|(path, mut mesh)| {
            let inverse = transform.inverse()?;
            let source_grid = pair.source.grid().inverse()?;
            let mut mapped = Vec::new();
            let vertices = mesh.pointset().unwrap();
            if let Some(w) = &warp {
                let ijk = vertices
                    .into_iter()
                    .map(|v| {
                        let dicom = afni_io::geometry::flip_xy(v.map(f64::from));
                        source_grid.apply_point(dicom).map(|x| x.map(|a| a as f32))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let positions = match &mut gpu {
                    Some(g) if a.hermite => g.hermite_base_ijk(w, &ijk)?,
                    _ => ijk.into_iter().map(|v| w.base_ijk(v)).collect(),
                };
                for p in positions {
                    let xyz = pair.base.grid().apply_point(p.map(f64::from))?;
                    mapped.extend(afni_io::geometry::flip_xy(xyz).map(|x| x as f32));
                }
            } else {
                for vertex in vertices {
                    let dicom = afni_io::geometry::flip_xy(vertex.map(f64::from));
                    let xyz = inverse.apply_point(dicom)?;
                    mapped.extend(afni_io::geometry::flip_xy(xyz).map(|x| x as f32));
                }
            }
            let points = mesh
                .data_arrays
                .iter_mut()
                .find(|v| v.intent == afni_io::gifti::intent::POINTSET)
                .unwrap();
            points.data = TypedArray::Float32(mapped);
            Ok((path, mesh))
        })
        .collect::<Result<Vec<_>>>()?;
    let warped = Instant::now();
    let output_spec = |n| -> Result<_> {
        let mut meta = VolumeMetadata::from_reader(&base);
        meta.time_axis = None;
        if let Some(nii) = &mut meta.nifti {
            nii.extensions.clear();
        }
        Ok(VolumeWriteSpec::new(base.grid(), n)?.metadata(meta))
    };
    if let Some(d) = displacement {
        let spec = output_spec(3)?.labels(["dx", "dy", "dz"]);
        let mut writer = VolumeFrameWriter::create(
            &field,
            spec,
            VolumeWriteOptions {
                overwrite: false,
                ..Default::default()
            },
        )?;
        for component in d.chunks_exact(result.len()) {
            writer.write_frame(component)?;
        }
        writer.finish()?;
    }
    let spec = output_spec(1)?.labels(["aligned"]);
    let mut writer = VolumeFrameWriter::create(
        &nii,
        spec,
        VolumeWriteOptions {
            overwrite: false,
            ..Default::default()
        },
    )?;
    writer.write_frame(&result)?;
    writer.finish()?;
    for (path, mesh) in surfaces {
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)?
            .write_all(mesh.to_xml_string().as_bytes())?;
    }
    let line = Aff12File::from_transform(transform)?.to_aff12_string()?;
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(matrix)?
        .write_all(line.as_bytes())?;
    println!("{}", gpu.as_ref().map_or("CPU", |g| g.name()));
    println!(
        "load+prepare={:.4} setup={:.4} fit={:.4} refine={:.4} resample={:.4} surfaces={:.4} write={:.4} total={:.4} s",
        (loaded - start).as_secs_f64(),
        (ready - loaded).as_secs_f64(),
        (solved - ready).as_secs_f64(),
        (refined - solved).as_secs_f64(),
        (mapped - refined).as_secs_f64(),
        (warped - mapped).as_secs_f64(),
        warped.elapsed().as_secs_f64(),
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

// Require already-transformed scanner RAS. A GIFTI with an additional
// nonidentity coordinate transform needs an explicit space choice first.
fn read_mesh(path: &str) -> Result<afni_io::gifti::Gifti> {
    use afni_io::gifti::{Gifti, IndexOrder, intent};
    let mut mesh = Gifti::read(path)?;
    let identity =
        *afni_core::affine::AffineTransform::identity(afni_core::affine::CoordinateConvention::Ras)
            .matrix();
    ensure!(
        mesh.data_arrays.len() == 2 && mesh.triangles().is_some() && mesh.pointset().is_some(),
        "expected a GIFTI surface with one point set and one triangle array"
    );
    mesh.meta.clear();
    mesh.label_table.clear();
    for arr in &mut mesh.data_arrays {
        ensure!(
            arr.index_order == IndexOrder::RowMajor && arr.dims.len() == 2 && arr.dims[1] == 3,
            "expected row-major xyz and triangle triples"
        );
        ensure!(
            arr.coordsys.iter().all(|c| c.xform == identity),
            "surface must already be in scanner RAS"
        );
        arr.coordsys.clear();
        arr.meta
            .retain(|(k, _)| k == "AnatomicalStructurePrimary" || k == "GeometricType");
        if arr.intent == intent::TRIANGLE {
            ensure!(
                matches!(arr.data, TypedArray::Int32(_)),
                "expected int32 GIFTI triangles"
            );
        }
    }
    Ok(mesh)
}
