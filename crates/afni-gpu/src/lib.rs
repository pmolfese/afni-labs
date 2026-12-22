//! Native wgpu accelerators for the file-neutral afni-core registration API.
//! No window or rendering surface is necessary.
mod hermite;
mod syn;
use afni_core::qwarp::Deformed;
use afni_core::qwarp::{PatchScores, Patches, Qwarp};
use afni_core::registration::{Fit, Model, Moments, Pull, Registration};
use anyhow::{Context, Result, ensure};
pub use hermite::RestartTrace;
pub use syn::{SynFit, SynOptions};
use wgpu::{Buffer, BufferUsages as Usage, ComputePipeline, Device, Queue, util::DeviceExt};

const BATCH: usize = 32;
const GROUPS: u32 = 512;
const STATS_BYTES: u64 = 32;

fn storage(device: &Device, label: &str, size: u64, extra: Usage) -> Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: Usage::STORAGE | extra,
        mapped_at_creation: false,
    })
}

fn kernel(device: &Device, shader: &wgpu::ShaderModule, entry: &str) -> ComputePipeline {
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: None,
        module: shader,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

fn bindings(
    device: &Device,
    pipeline: &ComputePipeline,
    items: &[(u32, &Buffer)],
) -> wgpu::BindGroup {
    let entries: Vec<_> = items
        .iter()
        .map(|&(binding, buffer)| wgpu::BindGroupEntry {
            binding,
            resource: buffer.as_entire_binding(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    })
}

fn dispatch(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &ComputePipeline,
    group: &wgpu::BindGroup,
    [x, y, z]: [u32; 3],
) {
    let mut pass = encoder.begin_compute_pass(&Default::default());
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.dispatch_workgroups(x, y, z);
}

fn staging(device: &Device, size: u64) -> Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size,
        usage: Usage::COPY_DST | Usage::MAP_READ,
        mapped_at_creation: false,
    })
}

/// A per-registration workspace. Input buffers and pipelines persist across
/// evaluations. Mutable access serializes uploads, dispatches and readbacks.
pub struct GpuRegistration<'a> {
    pair: &'a Registration<'a>,
    name: String,
    device: Device,
    queue: Queue,
    shader: wgpu::ShaderModule,
    base: Buffer,
    src: Buffer,
    config: Buffer,
    matrices: Buffer,
    totals: Buffer,
    out: Buffer,
    readback: Buffer,
    score_pipeline: ComputePipeline,
    finish_pipeline: ComputePipeline,
    image_pipeline: ComputePipeline,
    scores: wgpu::BindGroup,
    finish: wgpu::BindGroup,
    render: wgpu::BindGroup,
}

impl<'a> GpuRegistration<'a> {
    /// Choose a hardware adapter. Callers can explicitly fall back to
    /// Registration::allineate when initialization is unavailable.
    pub fn new(pair: &'a Registration<'a>) -> Result<Self> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            apply_limit_buckets: false,
            ..Default::default()
        }))?;
        let info = adapter.get_info();
        ensure!(
            info.device_type != wgpu::DeviceType::Cpu,
            "software adapter: {}",
            info.name
        );
        let name = format!("{} ({:?})", info.name, info.backend);
        // A 256³ field plus strain needs 256 MiB, above the portable
        // default. Request only as much as this adapter can actually bind.
        let supported = adapter.limits();
        let mut request = wgpu::DeviceDescriptor::default();
        let needed = (pair.base.values().len() as u64 * 16)
            .max(pair.source.values().len() as u64 * 4)
            .min(supported.max_storage_buffer_binding_size)
            .min(supported.max_buffer_size);
        let limits = &mut request.required_limits;
        limits.max_storage_buffer_binding_size = limits.max_storage_buffer_binding_size.max(needed);
        limits.max_buffer_size = limits.max_buffer_size.max(needed);
        let (device, queue) = pollster::block_on(adapter.request_device(&request))?;
        let limits = device.limits();
        for frame in [&pair.base, &pair.source] {
            ensure!(
                frame.values().len() as u64 * 4 <= limits.max_storage_buffer_binding_size,
                "frame exceeds device storage binding limit"
            );
            ensure!(
                frame
                    .dimensions()
                    .iter()
                    .all(|&d| d <= limits.max_compute_workgroups_per_dimension as usize),
                "axis exceeds device dispatch limit"
            );
        }
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Registration"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("registration.wgsl"),
                    "\n",
                    include_str!("ordered.wgsl"),
                    "\n",
                    include_str!("dense.wgsl")
                )
                .into(),
            ),
        });
        let score_pipeline = kernel(&device, &shader, "score");
        let finish_pipeline = kernel(&device, &shader, "finish");
        let image_pipeline = kernel(&device, &shader, "resample");
        let upload = |data: &[f32]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("scalar frame"),
                contents: bytemuck::cast_slice(data),
                usage: Usage::STORAGE,
            })
        };
        let base = upload(pair.base.values());
        let src = upload(pair.source.values());
        let config = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sampling grid"),
            size: 80,
            usage: Usage::UNIFORM | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        let matrices = storage(
            &device,
            "pulls",
            (BATCH * size_of::<Pull>()) as u64,
            Usage::COPY_DST,
        );
        let bytes = BATCH as u64 * STATS_BYTES;
        let partial = storage(
            &device,
            "partials",
            bytes * u64::from(GROUPS),
            Usage::empty(),
        );
        let totals = storage(&device, "totals", bytes, Usage::COPY_SRC);
        let out = storage(&device, "resampled", base.size(), Usage::COPY_SRC);
        let readback = staging(&device, bytes);
        let scores = bindings(
            &device,
            &score_pipeline,
            &[
                (0, &config),
                (1, &base),
                (2, &src),
                (3, &matrices),
                (4, &partial),
            ],
        );
        let finish = bindings(
            &device,
            &finish_pipeline,
            &[(0, &config), (4, &partial), (5, &totals)],
        );
        let render = bindings(
            &device,
            &image_pipeline,
            &[(0, &config), (2, &src), (3, &matrices), (6, &out)],
        );
        if let Some(err) = pollster::block_on(scope.pop()) {
            return Err(err.into());
        }
        Ok(Self {
            pair,
            name,
            shader,
            base,
            src,
            device,
            queue,
            config,
            matrices,
            totals,
            out,
            readback,
            score_pipeline,
            finish_pipeline,
            image_pipeline,
            scores,
            finish,
            render,
        })
    }

    /// Hardware adapter and selected native graphics API.
    pub fn name(&self) -> &str {
        &self.name
    }

    fn setup(&self, pulls: &[Pull], stride: u32) -> (u32, u32) {
        let [x, y, z] = self.pair.base.dimensions().map(|v| v as u32);
        let [i, j, k] = self.pair.source.dimensions().map(|v| v as u32);
        let [a, b, c] = [x, y, z].map(|v| v.div_ceil(stride));
        let n = a * b * c;
        let groups = n.div_ceil(512).min(GROUPS);
        self.queue.write_buffer(
            &self.config,
            0,
            bytemuck::cast_slice(&[x, y, z, stride, i, j, k, groups, a, b, c, n]),
        );
        self.queue
            .write_buffer(&self.matrices, 0, bytemuck::cast_slice(pulls));
        (n, groups)
    }

    fn read(
        &self,
        mut encoder: wgpu::CommandEncoder,
        src: &Buffer,
        dst: &Buffer,
        size: u64,
    ) -> Result<Vec<f32>> {
        encoder.copy_buffer_to_buffer(src, 0, dst, 0, size);
        self.queue.submit([encoder.finish()]);
        let slice = dst.slice(..size);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv().context("GPU readback interrupted")??;
        let result = bytemuck::cast_slice(&slice.get_mapped_range()?).to_vec();
        dst.unmap();
        Ok(result)
    }

    /// Trilinear sampling and two parallel reductions. Read back eight
    /// floats per candidate, never a resampled volume during optimization.
    pub fn score(&mut self, pulls: &[Pull], stride: usize) -> Result<Vec<f64>> {
        let stride = u32::try_from(stride)?;
        ensure!(stride > 0, "zero stride");
        ensure!(
            pulls.iter().flatten().flatten().all(|v| v.is_finite()),
            "invalid pull"
        );
        let mut costs = Vec::with_capacity(pulls.len());
        for chunk in pulls.chunks(BATCH) {
            let (n, groups) = self.setup(chunk, stride);
            let count = chunk.len() as u32;
            let mut encoder = self.device.create_command_encoder(&Default::default());
            dispatch(
                &mut encoder,
                &self.score_pipeline,
                &self.scores,
                [groups, count, 1],
            );
            dispatch(
                &mut encoder,
                &self.finish_pipeline,
                &self.finish,
                [count, 1, 1],
            );
            let raw = self.read(
                encoder,
                &self.totals,
                &self.readback,
                STATS_BYTES * u64::from(count),
            )?;
            for row in raw.as_chunks::<8>().0 {
                ensure!(
                    row.iter().all(|v| v.is_finite()),
                    "nonfinite GPU statistics"
                );
                let x = Moments {
                    sum: row[0] as f64,
                    square: row[1] as f64,
                };
                let y = Moments {
                    sum: row[2] as f64,
                    square: row[3] as f64,
                };
                costs.push(x.cost(y, row[4] as f64, n as usize));
            }
        }
        Ok(costs)
    }

    /// Run the shared core optimizer with device-resident scoring.
    pub fn allineate(&mut self, model: Model) -> Result<Fit> {
        Ok(self.pair.allineate_with(model, |batch, stride| {
            self.score(batch, stride)
                .map_err(|e| afni_core::Error::InvalidParameter {
                    name: "GPU registration".into(),
                    reason: e.to_string(),
                })
        })?)
    }

    /// Sample the original source directly onto the full base grid.
    pub fn resample(&mut self, pull: &Pull) -> Result<Vec<f32>> {
        ensure!(pull.iter().flatten().all(|v| v.is_finite()), "invalid pull");
        self.setup(&[*pull], 1);
        let [x, y, z] = self.pair.base.dimensions().map(|d| d as u32);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        dispatch(
            &mut encoder,
            &self.image_pipeline,
            &self.render,
            [x.div_ceil(8), y.div_ceil(8), z.div_ceil(4)],
        );
        let dst = staging(&self.device, self.out.size());
        self.read(encoder, &self.out, &dst, self.out.size())
    }
}

fn encode(g: &Patches, offset: usize) -> [u32; 12] {
    let [a, b, c] = g.origin();
    let [x, y, z] = g.shape();
    [
        a as u32,
        b as u32,
        c as u32,
        g.radius() as u32,
        x as u32,
        y as u32,
        z as u32,
        offset as u32,
        g.stride() as u32,
        g.amplitude().to_bits(),
        0,
        0,
    ]
}

impl GpuRegistration<'_> {
    fn upload_passes(&self, warp: &Qwarp, next: Option<&Patches>) -> (Buffer, Buffer) {
        let mut grids = Vec::new();
        let mut codes = vec![0u32];
        for (grid, row) in warp.passes() {
            grids.push(encode(grid, codes.len()));
            codes.extend_from_slice(row);
        }
        if let Some(field) = warp.residual_field() {
            let upload = |contents: &[u8]| {
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("dense residual"),
                        contents,
                        usage: Usage::STORAGE,
                    })
            };
            let mut marker = [0u32; 12];
            marker[10] = u32::MAX;
            return (
                upload(bytemuck::cast_slice(&marker)),
                upload(bytemuck::cast_slice(field)),
            );
        }
        for (grid, row) in warp.hermite_passes() {
            let [a, b, c] = grid.origin.map(f32::to_bits);
            let [x, y, z] = grid.shape.map(|v| v as u32);
            let terms = grid.basis.terms();
            let indices = codes.len() as u32;
            codes.extend(
                grid.basis
                    .indices()
                    .map(|[i, j, k]| (i + 4 * j + 16 * k) as u32),
            );
            grids.push([
                a,
                b,
                c,
                grid.radii[0].to_bits(),
                x,
                y,
                z,
                codes.len() as u32,
                grid.radii[1].to_bits(),
                grid.radii[2].to_bits(),
                terms as u32,
                indices,
            ]);
            for patch in row.chunks_exact(3 * terms) {
                codes.push(u32::from(patch.iter().any(|v| *v != 0.)));
                codes.extend(patch.iter().map(|v| v.to_bits()));
            }
        }
        if let Some(grid) = next {
            grids.push(encode(grid, codes.len()));
        }
        if grids.is_empty() {
            let mut empty = [0; 12];
            empty[3] = 1;
            grids.push(empty);
        }
        let upload = |contents: &[u8]| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("patch descriptors"),
                    contents,
                    usage: Usage::STORAGE,
                })
        };
        (
            upload(bytemuck::cast_slice(&grids)),
            upload(bytemuck::cast_slice(&codes)),
        )
    }

    /// Experimental compact cubic refinement. Return the analytic warp
    /// so callers can pull individual points without storing a dense field.
    pub fn qwarp(&mut self, affine: Pull) -> Result<Qwarp> {
        self.setup(&[affine], 1);
        let pipeline = kernel(&self.device, &self.shader, "patches");
        Ok(self.pair.qwarp_with(affine, |warp, grid| {
            self.patch_scores(&pipeline, warp, grid).map_err(|e| {
                afni_core::Error::InvalidParameter {
                    name: "GPU patch score".into(),
                    reason: e.to_string(),
                }
            })
        })?)
    }

    fn patch_scores(
        &self,
        pipeline: &ComputePipeline,
        warp: &Qwarp,
        grid: &Patches,
    ) -> Result<Vec<PatchScores>> {
        let count = grid.count() as u32;
        ensure!(
            count <= self.device.limits().max_compute_workgroups_per_dimension,
            "too many patches"
        );
        let (grids, codes) = self.upload_passes(warp, Some(grid));
        let bytes = u64::from(count) * 7 * 4;
        let costs = storage(&self.device, "patch scores", bytes, Usage::COPY_SRC);
        let dst = staging(&self.device, bytes);
        let group = bindings(
            &self.device,
            pipeline,
            &[
                (0, &self.config),
                (1, &self.base),
                (2, &self.src),
                (3, &self.matrices),
                (7, &grids),
                (8, &codes),
                (9, &costs),
            ],
        );
        let mut encoder = self.device.create_command_encoder(&Default::default());
        dispatch(&mut encoder, pipeline, &group, [count, 7, 1]);
        let values = self.read(encoder, &costs, &dst, bytes)?;
        Ok(values.as_chunks::<7>().0.to_vec())
    }

    /// Evaluate a composed pull and its full DICOM displacement field.
    pub fn deform(&mut self, warp: &Qwarp) -> Result<Deformed> {
        ensure!(
            warp.dimensions() == self.pair.base.dimensions(),
            "base dimensions differ"
        );
        let bytes = self.out.size() * 3;
        ensure!(
            bytes <= self.device.limits().max_storage_buffer_binding_size,
            "dense warp exceeds storage limit"
        );
        let world = |f: &afni_core::registration::Frame<'_>| {
            std::array::from_fn(|i| f.grid().matrix()[i].map(|v| v as f32))
        };
        self.setup(
            &[
                *warp.affine(),
                world(&self.pair.source),
                world(&self.pair.base),
            ],
            1,
        );
        let pipeline = kernel(&self.device, &self.shader, "deform");
        let (grids, codes) = self.upload_passes(warp, None);
        let field = storage(&self.device, "DICOM displacement", bytes, Usage::COPY_SRC);
        let group = bindings(
            &self.device,
            &pipeline,
            &[
                (0, &self.config),
                (2, &self.src),
                (3, &self.matrices),
                (6, &self.out),
                (7, &grids),
                (8, &codes),
                (10, &field),
            ],
        );
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let [x, y, z] = warp.dimensions().map(|d| d as u32);
        dispatch(
            &mut encoder,
            &pipeline,
            &group,
            [x.div_ceil(8), y.div_ceil(8), z.div_ceil(4)],
        );
        let dst = staging(&self.device, bytes);
        let displacement = self.read(encoder, &field, &dst, bytes)?;
        let image = self.read(
            self.device.create_command_encoder(&Default::default()),
            &self.out,
            &dst,
            self.out.size(),
        )?;
        Ok(Deformed {
            image,
            displacement,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use afni_core::{
        affine::{AffineTransform, CoordinateConvention::AfniDICOM},
        registration::Frame,
    };

    #[test]
    #[ignore = "requires a hardware compute adapter"]
    fn device_dense_strain() -> Result<()> {
        // Large enough to exercise the first penalized level, clipped
        // terminal tiles and the transition to a finer diagonal sweep.
        let dims = [57, 59, 50];
        let volume = |shift: i32| {
            (0..57 * 59 * 50)
                .map(|i| {
                    let (x, y, z) = (i % 57, i / 57 % 59, i / (57 * 59));
                    if (5..=49).contains(&x) && (7..=55).contains(&y) && (4..=39).contains(&z) {
                        (40 + (13 * x + 17 * y + 19 * z + shift * 7 * y) % 37) as f32
                    } else {
                        0.
                    }
                })
                .collect::<Vec<_>>()
        };
        let (x, y) = (volume(0), volume(1));
        let identity = AffineTransform::identity(AfniDICOM);
        let grid = *identity.matrix();
        let pair = Registration {
            base: Frame::new(dims, &x, grid)?,
            source: Frame::new(dims, &y, grid)?,
        };
        let mut gpu = GpuRegistration::new(&pair)?;
        let pull = pair.pull(&identity)?;
        let scope = afni_core::qwarp::HermiteScope::Full;
        assert!(gpu.qwarp_hermite_dense_through(pull, scope, 1).is_err());
        for level in [2, 3] {
            let fit = gpu.qwarp_hermite_dense_through(pull, scope, level)?;
            assert!(fit.hermite_passes().any(|(g, _)| g.penalty > 0.));
            let cpu = pair.deform(&fit)?;
            let device = gpu.deform(&fit)?;
            for (a, b) in cpu.displacement.iter().zip(&device.displacement) {
                assert!((a - b).abs() < 0.0002);
            }
        }
        let mut trace = RestartTrace::default();
        let seed = vec![[1e-9, -0.25, 0.5]; x.len()];
        for level in [3, 2] {
            let resumed =
                gpu.qwarp_hermite_resume_level2(pull, seed.clone(), level, Some(&mut trace))?;
            assert_eq!(trace.accepted.len(), 64 + 180);
            assert_eq!(trace.accepted[0].0.level, 3);
            assert_eq!(trace.accepted.last().unwrap().0.level, 4);
            assert_eq!(trace.proposals.is_empty(), level == 2);
            if level == 3 {
                assert_eq!(trace.proposals[0].0, [0.; 12]);
                assert!(trace.proposals.len() > 14);
            }
            // The last corner never belongs to a patch. Even sub-ULP offsets survive there.
            assert_eq!(resumed.residual_field().unwrap().last(), seed.last());
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a hardware compute adapter"]
    fn device_matches_reference() -> Result<()> {
        // Deliberately non-multiple dispatch dimensions and a shifted edge.
        let dims = [29, 23, 19];
        let volume = |shift: i32| -> Vec<f32> {
            (0..29 * 23 * 19)
                .map(|n| {
                    let (x, y, z) = (n % 29 - shift, n / 29 % 23, n / 667);
                    if (x - 14).pow(2) + (y - 10).pow(2) + (z - 9).pow(2) < 60 {
                        ((x * 11 + y * 7 + z) % 29) as f32 + 4.
                    } else {
                        0.
                    }
                })
                .collect()
        };
        let (x, y) = (volume(0), volume(1));
        let grid = [
            [0., -1.2, 0., 6.],
            [1.4, 0., 0., -7.],
            [0., 0., 2., -1.],
            [0., 0., 0., 1.],
        ];
        let pair = Registration {
            base: Frame::new(dims, &x, grid)?,
            source: Frame::new(dims, &y, grid)?,
        };
        let mut gpu = GpuRegistration::new(&pair)?;
        let identity = pair.pull(&AffineTransform::identity(AfniDICOM))?;
        let candidates: Vec<_> = (0..43)
            .map(|i| {
                let mut p = identity;
                p[0][3] = i as f32 * 0.25 - 4.;
                p[1][3] = 0.39;
                p[2][0] = 0.02;
                p
            })
            .collect();
        for stride in [1, 2, 3] {
            let cpu = pair.score(&candidates, stride)?;
            let device = gpu.score(&candidates, stride)?;
            assert_eq!(cpu.len(), device.len());
            for (a, b) in cpu.into_iter().zip(device) {
                assert!((a - b).abs() < 1e-5, "{a} vs {b}");
            }
        }
        let compare = |x: &[f32], y: &[f32], tol: f32| {
            assert_eq!(x.len(), y.len());
            let error = x
                .iter()
                .zip(y)
                .map(|(a, b)| (a - b).abs())
                .fold(0f32, f32::max);
            assert!(error < tol, "max error {error}");
        };
        compare(
            &pair.resample(&candidates[20])?,
            &gpu.resample(&candidates[20])?,
            0.0002,
        );
        let fit = gpu.allineate(Model::Translation)?;
        assert!(fit.cost < 1e-5);
        let warp = gpu.qwarp(identity)?;
        let cpu = pair.deform(&warp)?;
        let device = gpu.deform(&warp)?;
        compare(&cpu.image, &device.image, 0.001);
        compare(&cpu.displacement, &device.displacement, 0.0001);
        let reference = pair.qwarp(identity)?;
        let difference = reference
            .passes()
            .zip(warp.passes())
            .flat_map(|((_, a), (_, b))| a.iter().zip(b))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(difference, 0);

        // Exercise multi-workgroup global scoring, then reuse the same
        // device for the full search (including the switch to local weights).
        let scope = afni_core::qwarp::HermiteScope::Global;
        let global = gpu.qwarp_hermite_scoped(identity, scope)?;
        let reference = pair.qwarp_hermite_scoped(identity, scope)?;
        assert!(global.hermite_passes().all(|(grid, _)| grid.global));
        let device = gpu.deform(&global)?;
        compare(
            &pair.deform(&global)?.displacement,
            &device.displacement,
            0.0002,
        );
        compare(
            &pair.deform(&reference)?.displacement,
            &device.displacement,
            0.1,
        );

        let hermite = gpu.qwarp_hermite(identity)?;
        let cpu = pair.deform(&hermite)?;
        let device = gpu.deform(&hermite)?;
        compare(&cpu.image, &device.image, 0.003);
        compare(&cpu.displacement, &device.displacement, 0.0002);
        let vertices = [
            [14., 10., 9.],
            [10.5, 8.1, 9.6],
            [0., 0., 0.],
            [28., 22., 18.],
        ];
        let mapped = gpu.hermite_base_ijk(&hermite, &vertices)?;
        for (q, p) in vertices.into_iter().zip(mapped) {
            compare(&hermite.base_ijk(q), &p, 0.0003);
            compare(&hermite.source_ijk(p), &q, 0.0003);
        }
        let reference = pair.qwarp_hermite(identity)?;
        let center = [14., 10., 9.];
        compare(
            &reference.source_ijk(center),
            &hermite.source_ijk(center),
            0.3,
        );
        assert!(hermite.source_ijk(center)[0] > 14.5);

        // Exercise both the 14-row initial batch and the dependent
        // single-point readbacks before reusing the same device.
        use afni_core::qwarp::{HermiteOptimizer, HermiteScope};
        let full =
            gpu.qwarp_hermite_optimized(identity, HermiteScope::Full, HermiteOptimizer::Newuoa)?;
        let dense = gpu.qwarp_hermite_dense_start(identity, HermiteScope::Full)?;
        let mixed =
            gpu.qwarp_hermite_optimized(identity, HermiteScope::Full, HermiteOptimizer::Hybrid(0))?;
        for warp in [full, dense, mixed] {
            assert!(warp.residual_field().is_some());
            assert!(warp.source_ijk(center)[0] > 14.5);
            let device = gpu.deform(&warp)?;
            compare(
                &pair.deform(&warp)?.displacement,
                &device.displacement,
                0.0002,
            );
        }

        Ok(())
    }
}
