//! Experimental symmetric normalization on a prealigned common voxel grid.
use super::*;
use std::collections::HashMap;

/// SyN with local squared correlation over radius-four neighborhoods.
#[derive(Clone, Copy, Debug)]
pub struct SynOptions {
    /// Number of updates at shrink factors 8, 4, 2 and 1. Zero skips a coarse scale. The last count must be positive.
    pub iterations: [u32; 4],
    /// Maximum step per half-map, in current-level voxels.
    pub step: f32,
}

impl Default for SynOptions {
    fn default() -> Self {
        Self {
            iterations: [100, 70, 50, 20],
            step: 0.1,
        }
    }
}

/// The two composed pulls on the original common grid.
pub struct SynFit {
    /// Fixed to moving, for resampling moving image intensities.
    pub forward: Qwarp,
    /// Moving to fixed, for carrying moving image points to the base.
    pub inverse: Qwarp,
}

fn validate(pair: &Registration<'_>, options: SynOptions) -> Result<()> {
    let dims = pair.base.dimensions();
    ensure!(
        dims == pair.source.dimensions() && dims.iter().all(|&v| v >= 16),
        "SyN needs matching grids of at least 16 voxels per axis"
    );
    let m = pair.base.grid().matrix();
    let other = pair.source.grid().matrix();
    ensure!(
        m.iter()
            .flatten()
            .zip(other.iter().flatten())
            .all(|(x, y)| (x - y).abs() <= 1e-5),
        "SyN requires affine-aligned inputs on the same grid"
    );
    let dot = |i: usize, j: usize| (0..3).map(|k| m[k][i] * m[k][j]).sum::<f64>();
    let scale = dot(0, 0);
    for i in 0..3 {
        for j in 0..=i {
            let target = if i == j { scale } else { 0. };
            ensure!(
                (dot(i, j) - target).abs() <= 1e-5 * scale,
                "SyN requires isotropic, orthogonal voxel axes"
            );
        }
    }
    ensure!(
        options.step > 0. && options.step <= 0.25 && options.iterations[3] > 0,
        "SyN needs a step in (0,0.25] and at least one full-resolution iteration"
    );
    Ok(())
}

type Job = (ComputePipeline, wgpu::BindGroup);
fn launch(enc: &mut wgpu::CommandEncoder, jobs: &[Job], n: [u32; 3]) {
    let [x, y, z] = n;
    let mut pass = enc.begin_compute_pass(&Default::default());
    for (pipe, group) in jobs {
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, group, &[]);
        pass.dispatch_workgroups(x.div_ceil(8), y.div_ceil(8), z.div_ceil(4));
    }
}

struct Maps {
    dims: [u32; 3],
    shrink: u32,
    // Fixed -> midpoint, moving -> midpoint, then their inverses.
    fields: [Buffer; 4],
}

impl GpuRegistration<'_> {
    /// Estimate both pulls without an extra affine stage. The source and base
    /// must already share an orthogonal isotropic grid. No CPU fallback.
    pub fn syn(&mut self, options: SynOptions) -> Result<SynFit> {
        validate(self.pair, options)?;
        let dev = &self.device;
        let full = self.pair.base.dimensions().map(|n| n as u32);
        let bytes = self.base.size() * 4;
        ensure!(
            bytes <= dev.limits().max_storage_buffer_binding_size,
            "SyN vector field exceeds the device storage limit"
        );
        let scope = dev.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = dev.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("SyN"),
            source: wgpu::ShaderSource::Wgsl(include_str!("syn.wgsl").into()),
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(error.into());
        }
        let mut pipelines = HashMap::new();
        let mut job = |cfg: &Buffer, name: &'static str, args: &[(u32, &Buffer)]| -> Job {
            let pipe = pipelines
                .entry(name)
                .or_insert_with(|| kernel(dev, &module, name));
            let mut buffers = vec![(0, cfg)];
            buffers.extend_from_slice(args);
            (pipe.clone(), bindings(dev, pipe, &buffers))
        };
        let peak = storage(dev, "maximum squared update", 4, Usage::COPY_DST);
        let image = storage(dev, "full image pair", bytes / 2, Usage::empty());
        let temp = storage(dev, "blur scratch", bytes / 2, Usage::empty());
        let norm = |values: &[f32]| {
            1. / values
                .iter()
                .map(|v| v.abs())
                .fold(0f32, f32::max)
                .max(1e-20)
        };
        let scales = [
            norm(self.pair.base.values()),
            norm(self.pair.source.values()),
            options.step,
            0.,
        ];
        let mut previous: Option<Maps> = None;
        for (level, iters) in options.iterations.into_iter().enumerate() {
            let shrink = 8 >> level;
            let n = full.map(|v| v / shrink);
            if iters == 0 || n.iter().any(|&v| v < 5) {
                continue;
            }
            let size = n.into_iter().map(u64::from).product::<u64>() * 16;
            let mut words = [0u32; 16];
            words[..3].copy_from_slice(&n);
            words[3] = shrink;
            words[4..7].copy_from_slice(&full);
            words[7] = 3 - level as u32;
            if let Some(old) = &previous {
                words[8..11].copy_from_slice(&old.dims);
                words[11] = old.shrink;
            }
            words[12..].copy_from_slice(&scales.map(f32::to_bits));
            let cfg = dev.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("SyN resolution"),
                usage: Usage::UNIFORM,
                contents: bytemuck::cast_slice(&words),
            });
            let mut make = |name, args: &[(u32, &Buffer)]| job(&cfg, name, args);
            let vector = |name| storage(dev, name, size, Usage::COPY_SRC | Usage::COPY_DST);
            let pair = |name| storage(dev, name, size / 2, Usage::empty());
            let maps = Maps {
                dims: n,
                shrink,
                fields: std::array::from_fn(|_| vector("midpoint transform")),
            };
            let mut enc = dev.create_command_encoder(&Default::default());
            let (first, second) = if shrink == 1 {
                (&image, &temp)
            } else {
                (&temp, &image)
            };
            launch(
                &mut enc,
                &[make("pack", &[(1, &self.base), (2, &self.src), (4, first)])],
                full,
            );
            if shrink != 1 {
                launch(
                    &mut enc,
                    &[
                        make("image_x", &[(3, first), (4, second)]),
                        make("image_y", &[(3, second), (4, first)]),
                        make("image_z", &[(3, first), (4, second)]),
                    ],
                    full,
                );
            }
            if let Some(old) = previous.take() {
                for (input, output) in old.fields.iter().zip(&maps.fields) {
                    launch(&mut enc, &[make("expand", &[(5, input), (7, output)])], n);
                }
            }
            self.queue.submit([enc.finish()]);
            let warped = pair("midpoint samples");
            let xy = pair("covariance x");
            let xyz = pair("covariance xy");
            // Moment buffers can become velocity and composition scratch once
            // both forces have been evaluated against the same midpoint.
            let tmp = vector("x moments / flow");
            let candidate = vector("xy moments / candidate");
            let force = [vector("fixed force"), vector("moving force")];
            let fields = &maps.fields;
            let metric = [
                make(
                    "midpoint",
                    &[(3, &image), (4, &warped), (5, &fields[2]), (6, &fields[3])],
                ),
                make("window_x", &[(3, &warped), (7, &tmp), (4, &xy)]),
                make(
                    "window_y",
                    &[(5, &tmp), (10, &xy), (7, &candidate), (4, &xyz)],
                ),
                make(
                    "forces",
                    &[
                        (3, &warped),
                        (5, &candidate),
                        (10, &xyz),
                        (7, &force[0]),
                        (8, &force[1]),
                    ],
                ),
            ];
            let updates = [0, 1].map(|i| {
                [
                    make("flow_x", &[(5, &force[i]), (7, &tmp)]),
                    make("flow_y", &[(5, &tmp), (7, &force[i])]),
                    make("flow_z", &[(5, &force[i]), (7, &tmp), (9, &peak)]),
                    make(
                        "update_map",
                        &[(5, &tmp), (6, &fields[i]), (7, &candidate), (9, &peak)],
                    ),
                    make("invert", &[(5, &candidate), (6, &fields[i + 2]), (7, &tmp)]),
                    make("invert", &[(5, &tmp), (6, &candidate), (7, &fields[i])]),
                ]
            });
            // Keep all intermediate fields resident. Dispatch barriers order
            // the two solves; only the final composed maps are read back.
            for start in (0..iters).step_by(8) {
                let mut enc = dev.create_command_encoder(&Default::default());
                for _ in 0..(iters - start).min(8) {
                    launch(&mut enc, &metric, n);
                    for (i, seq) in updates.iter().enumerate() {
                        enc.clear_buffer(&peak, 0, None);
                        launch(&mut enc, seq, n);
                        enc.copy_buffer_to_buffer(&tmp, 0, &fields[i + 2], 0, size);
                    }
                }
                self.queue.submit([enc.finish()]);
            }
            if shrink == 1 {
                let finish = |task: Job| -> Result<Qwarp> {
                    let mut enc = dev.create_command_encoder(&Default::default());
                    launch(&mut enc, std::slice::from_ref(&task), n);
                    let data = self.read(enc, &tmp, &staging(dev, size), size)?;
                    let triples = data
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|p| [p[0], p[1], p[2]])
                        .collect();
                    let id = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];
                    Ok(self.pair.dense_warp(id, triples)?)
                };
                return Ok(SynFit {
                    forward: finish(make(
                        "compose",
                        &[(5, &fields[3]), (6, &fields[0]), (7, &tmp)],
                    ))?,
                    inverse: finish(make(
                        "compose",
                        &[(5, &fields[2]), (6, &fields[1]), (7, &tmp)],
                    ))?,
                });
            }
            previous = Some(maps);
        }
        unreachable!("full resolution required")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use afni_core::{
        affine::{AffineTransform, CoordinateConvention::AfniDICOM},
        registration::Frame,
    };

    fn phantom(shift: f32) -> Vec<f32> {
        (0..48 * 45 * 40)
            .map(|i| {
                let x = (i % 48) as f32 - shift;
                let y = (i / 48 % 45) as f32;
                let z = (i / (48 * 45)) as f32;
                let blob = |a: f32, b: f32, c: f32, w: f32| {
                    (-((x - a).powi(2) + (y - b).powi(2) + (z - c).powi(2)) / w).exp()
                };
                blob(21., 21., 18., 60.)
                    + 0.8 * blob(29., 26., 23., 15.)
                    + 0.5 * blob(18., 14., 16., 10.)
            })
            .collect()
    }

    #[test]
    fn rejects_mismatched_grid_and_invalid_parameters() -> Result<()> {
        let x = phantom(0.);
        let mut grid = *AffineTransform::identity(AfniDICOM).matrix();
        let frame = Frame::new([48, 45, 40], &x, grid)?;
        let mut pair = Registration {
            base: frame.clone(),
            source: frame,
        };
        assert!(validate(&pair, SynOptions::default()).is_ok());
        assert!(
            validate(
                &pair,
                SynOptions {
                    step: f32::NAN,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            validate(
                &pair,
                SynOptions {
                    iterations: [1, 2, 3, 0],
                    ..Default::default()
                }
            )
            .is_err()
        );
        grid[0][0] = 2.;
        pair.source = Frame::new([48, 45, 40], &x, grid)?;
        assert!(validate(&pair, SynOptions::default()).is_err());
        pair.base = pair.source.clone();
        assert!(validate(&pair, SynOptions::default()).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires hardware compute"]
    fn device_syn() -> Result<()> {
        let grid = *AffineTransform::identity(AfniDICOM).matrix();
        let (x, y) = (phantom(0.), phantom(2.));
        let make = |im| Frame::new([48, 45, 40], im, grid);
        let mut options = SynOptions {
            iterations: [1, 2, 3, 4],
            step: 0.1,
        };
        let id = Registration {
            base: make(&x)?,
            source: make(&x)?,
        };
        let same = GpuRegistration::new(&id)?.syn(options)?;
        for map in [same.forward, same.inverse] {
            let max = map
                .residual_field()
                .unwrap()
                .iter()
                .flatten()
                .map(|v| v.abs())
                .fold(0f32, f32::max);
            assert!(max < 1e-5, "identity error {max}");
        }
        let pair = Registration {
            base: make(&x)?,
            source: make(&y)?,
        };
        options.iterations = [0, 6, 15, 15];
        let mut device = GpuRegistration::new(&pair)?;
        let fit = device.syn(options)?;
        let mapped = device.deform(&fit.forward)?;
        let error = |values: &[f32]| {
            x.iter()
                .zip(values)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f32>()
        };
        let p = [21., 21., 18.];
        let q = fit.forward.source_ijk(p);
        let back = fit.inverse.source_ijk(q);
        println!(
            "residual error ratio {}, center {q:?}, return {back:?}",
            error(&mapped.image) / error(&y)
        );
        assert!(error(&mapped.image) < 0.2 * error(&y));
        assert!((q[0] - 23.).abs() < 0.5);
        assert!(p.iter().zip(back).all(|(a, b)| (a - b).abs() < 0.1));
        let reverse = Registration {
            base: make(&y)?,
            source: make(&x)?,
        };
        let swapped = GpuRegistration::new(&reverse)?.syn(options)?;
        let mut maximum = 0f32;
        for (f, r) in fit
            .forward
            .residual_field()
            .unwrap()
            .iter()
            .zip(swapped.inverse.residual_field().unwrap())
        {
            for (a, b) in f.iter().zip(r) {
                maximum = maximum.max((a - b).abs());
            }
        }
        println!("swap max {maximum}");
        assert!(maximum < 1e-4);
        Ok(())
    }
}
