use super::*;
use afni_core::qwarp::{GlobalFit, HermiteGrid};
use afni_core::qwarp::{HermiteBatch, HermiteOptimizer, HermiteScope, LocalPatch, LocalSolution};

const PROBES: usize = 236;
const HEADER: usize = PROBES + 14 * 12;
const RECORD: usize = 20;

#[derive(Clone, Copy, PartialEq)]
enum Scoring {
    Sampled,
    DenseStart,
    Dense,
}

fn tile_count(p: &LocalPatch) -> u32 {
    let [x, y, z] = p.widths.map(|w| w as u32);
    x.div_ceil(8) * y.div_ceil(8) * z.div_ceil(4)
}

fn core_error(error: anyhow::Error) -> afni_core::Error {
    afni_core::Error::InvalidParameter {
        name: "GPU Hermite search".into(),
        reason: error.to_string(),
    }
}

/// Optional diagnostic from a dense restart. Coordinates and coefficients
/// are in base voxels. Each twelve-element array contains four xyz triples.
#[derive(Default)]
pub struct RestartTrace {
    /// First patch NEWUOA proposals with objective and strain penalty.
    /// Empty for the batched diagonal search.
    pub proposals: Vec<([f32; 12], f64, f64)>,
    /// One row per patch including zero updates, in actual commit order.
    pub accepted: Vec<(LocalPatch, [f32; 12])>,
}

impl GpuRegistration<'_> {
    /// Run the core multiscale trust-region fit. The GPU commits patches
    /// sequentially and evaluates the trials within each patch in parallel.
    pub fn qwarp_hermite(&mut self, affine: Pull) -> Result<Qwarp> {
        self.qwarp_hermite_scoped(affine, HermiteScope::Full)
    }

    /// Run through level zero or continue to the 17-voxel patches.
    pub fn qwarp_hermite_scoped(&mut self, affine: Pull, scope: HermiteScope) -> Result<Qwarp> {
        self.qwarp_hermite_optimized(affine, scope, HermiteOptimizer::default())
    }

    /// Select a diagonal, full NEWUOA or level-limited NEWUOA search.
    pub fn qwarp_hermite_optimized(
        &mut self,
        affine: Pull,
        scope: HermiteScope,
        method: HermiteOptimizer,
    ) -> Result<Qwarp> {
        self.search(affine, scope, method, Scoring::Sampled)
    }

    /// Use all weighted voxels and trilinear trial composition with
    /// NEWUOA before strain activates. Keep the fast fine-scale search.
    pub fn qwarp_hermite_dense_start(
        &mut self,
        affine: Pull,
        scope: HermiteScope,
    ) -> Result<Qwarp> {
        self.search(
            affine,
            scope,
            HermiteOptimizer::Hybrid(2),
            Scoring::DenseStart,
        )
    }

    /// Dense trial composition at every level. After NEWUOA through
    /// level two, batch the diagonal model with voxel-cell strain.
    pub fn qwarp_hermite_dense(&mut self, affine: Pull, scope: HermiteScope) -> Result<Qwarp> {
        self.qwarp_hermite_dense_through(affine, scope, 2)
    }

    /// Extend dense Powell search through a penalized level. Each dependent
    /// proposal requires a GPU round trip. Use usize::MAX for all levels.
    pub fn qwarp_hermite_dense_through(
        &mut self,
        affine: Pull,
        scope: HermiteScope,
        level: usize,
    ) -> Result<Qwarp> {
        ensure!(
            level >= 2,
            "dense strain needs NEWUOA through at least level two"
        );
        self.search(
            affine,
            scope,
            HermiteOptimizer::Hybrid(level),
            Scoring::Dense,
        )
    }

    /// Resume after AFNI level 2 with an unscaled, pre-affine residual in
    /// base IJK. A cutoff of 2 starts immediately with dense batched trials.
    /// Higher cutoffs retain Powell NEWUOA through that level.
    pub fn qwarp_hermite_resume_level2(
        &mut self,
        affine: Pull,
        field: Vec<[f32; 3]>,
        through: usize,
        trace: Option<&mut RestartTrace>,
    ) -> Result<Qwarp> {
        ensure!(through >= 2, "cannot resume before the completed level");
        self.setup(&[affine], 1);
        Ok(self
            .pair
            .qwarp_hermite_resume_with(affine, 2, field, |warp, fit, patches| {
                let (images, weights) = self.upload_fit(fit);
                self.queue.write_buffer(
                    &self.config,
                    48,
                    bytemuck::cast_slice(&fit.clips.unwrap_or_default()),
                );
                self.ordered(
                    warp,
                    patches,
                    &images,
                    &weights,
                    (HermiteOptimizer::Hybrid(through), Scoring::Dense),
                    fit,
                    trace,
                )
                .map_err(core_error)
            })?)
    }

    fn upload_fit(&self, fit: &GlobalFit) -> ([Buffer; 2], Buffer) {
        let upload = |data: &[f32]| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Hermite fit image"),
                    contents: bytemuck::cast_slice(data),
                    usage: Usage::STORAGE,
                })
        };
        (
            fit.images.each_ref().map(|im| upload(im)),
            upload(&fit.weights),
        )
    }

    fn search(
        &mut self,
        affine: Pull,
        scope: HermiteScope,
        method: HermiteOptimizer,
        scoring: Scoring,
    ) -> Result<Qwarp> {
        self.setup(&[affine], 1);
        let prepare = kernel(&self.device, &self.shader, "prepare_sites");
        let score = kernel(&self.device, &self.shader, "hermite_score");
        let buffers = std::cell::OnceCell::new();
        Ok(self.pair.qwarp_hermite_split(
            affine,
            scope,
            |warp, batch| {
                let fit = batch.global.unwrap();
                let (images, weights) = buffers.get_or_init(|| self.upload_fit(fit));
                if scoring != Scoring::Sampled {
                    return self.dense_global(warp, batch, images).map_err(core_error);
                }
                self.solve_grid(warp, batch, [&prepare, &score], images, weights, method)
                    .map_err(core_error)
            },
            |warp, fit, patches| {
                let (images, weights) = buffers.get().unwrap();
                self.ordered(warp, patches, images, weights, (method, scoring), fit, None)
                    .map_err(core_error)
            },
            // A single fine-patch trial costs less on the host than a
            // synchronous submit and readback. Switch once at a patch boundary.
            |p| method == HermiteOptimizer::Newuoa && p.level > 1 && p.side() <= 18,
        )?)
    }

    // Score every nonzero-weight voxel. The incoming displacement is
    // sampled at the trial point instead of using its first derivative.
    fn dense_search(
        &self,
        grid: &HermiteGrid,
        fit: &GlobalFit,
        images: &[Buffer; 2],
        field: &Buffer,
        total: Option<[f64; 7]>,
    ) -> Result<Vec<f32>> {
        let device = &self.device;
        let [nx, ny, _] = self.pair.base.dimensions();
        let lo: [usize; 3] =
            std::array::from_fn(|a| (grid.origin[a] - grid.radii[a] + 0.5) as usize);
        let [sx, sy, sz] = grid.radii.map(|v| (v * 2.) as usize);
        let mut active = vec![];
        for z in lo[2]..lo[2] + sz {
            for y in lo[1]..lo[1] + sy {
                let i = nx * (y + ny * z);
                for x in lo[0]..lo[0] + sx {
                    let w = fit.weights[i + x];
                    if w > 0. {
                        active.push([x as f32, y as f32, z as f32, w]);
                    }
                }
            }
        }
        let terms = grid.basis.terms() as u32;
        let count = active.len() as u32;
        if count == 0 {
            return Ok(vec![0.; 3 * terms as usize]);
        }
        let groups = count.div_ceil(1024).min(1024);
        let mut spec = vec![];
        for [a, b, c] in [grid.origin, grid.radii] {
            spec.push([a, b, c, 0.]);
        }
        for [i, j, k] in grid.basis.indices() {
            spec.push([i as f32, j as f32, k as f32, 0.]);
        }
        let upload = |data: &[[f32; 4]]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("dense NEWUOA geometry"),
                contents: bytemuck::cast_slice(data),
                usage: Usage::STORAGE,
            })
        };
        let coords = upload(&active);
        let products = upload(&spec);
        let initial = u64::from(3 * terms + 2);
        let bytes = u64::from(groups) * 32 * initial;
        let candidates = storage(
            device,
            "dense candidates",
            initial * u64::from(3 * terms) * 4,
            Usage::COPY_DST,
        );
        let sums = storage(device, "dense weighted moments", bytes, Usage::COPY_SRC);
        let dst = staging(device, bytes);
        let shader = kernel(device, &self.shader, "dense_trials");
        let group = bindings(
            device,
            &shader,
            &[
                (0, &self.config),
                (1, &images[0]),
                (2, &images[1]),
                (3, &self.matrices),
                (4, &sums),
                (12, &coords),
                (13, &products),
                (14, &candidates),
                (15, field),
            ],
        );
        self.queue
            .write_buffer(&self.config, 32, bytemuck::cast_slice(&[count, terms]));
        self.queue.write_buffer(
            &self.config,
            48,
            bytemuck::cast_slice(&fit.clips.unwrap_or_default()),
        );
        let mut baseline = None;
        Ok(grid.newuoa(|c| {
            let width = c.len() as u32 / (3 * terms);
            self.queue
                .write_buffer(&candidates, 0, bytemuck::cast_slice(c));
            let mut encoder = device.create_command_encoder(&Default::default());
            dispatch(&mut encoder, &shader, &group, [width, groups, 1]);
            let data = self
                .read(encoder, &sums, &dst, u64::from(width * groups) * 32)
                .map_err(core_error)?;
            Ok(data
                .chunks_exact(groups as usize * 8)
                .map(|row| {
                    let mut stats = [0.; 7];
                    for part in row.as_chunks::<8>().0 {
                        for (s, &v) in stats.iter_mut().zip(part) {
                            *s += f64::from(v);
                        }
                    }
                    if let Some(total) = total {
                        let zero = *baseline.get_or_insert(stats);
                        for k in 0..7 {
                            stats[k] = total[k] + (stats[k] - zero[k]);
                        }
                    }
                    grid.cost(stats)
                })
                .collect())
        })?)
    }

    fn dense_global(
        &self,
        warp: &Qwarp,
        batch: &HermiteBatch<'_>,
        images: &[Buffer; 2],
    ) -> Result<Vec<f32>> {
        let device = &self.device;
        let size = self.base.size() * 4;
        ensure!(
            size <= device.limits().max_storage_buffer_binding_size,
            "dense global field exceeds storage limit"
        );
        let field = storage(device, "incoming global field", size, Usage::empty());
        let (grids, codes) = self.upload_passes(warp, None);
        let init = kernel(device, &self.shader, "init_local");
        let group = bindings(
            device,
            &init,
            &[(0, &self.config), (7, &grids), (8, &codes), (15, &field)],
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        let [x, y, z] = warp.dimensions().map(|v| v as u32);
        dispatch(
            &mut encoder,
            &init,
            &group,
            [x.div_ceil(8), y.div_ceil(8), z.div_ceil(4)],
        );
        self.queue.submit([encoder.finish()]);
        self.dense_search(batch.grid, batch.global.unwrap(), images, &field, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn ordered(
        &self,
        warp: &Qwarp,
        patches: &[LocalPatch],
        images: &[Buffer; 2],
        weights: &Buffer,
        (method, scoring): (HermiteOptimizer, Scoring),
        fit: &GlobalFit,
        mut trace: Option<&mut RestartTrace>,
    ) -> Result<LocalSolution> {
        // Search in ordered.wgsl has a fixed header, followed by a
        // sentinel for whole-volume initialization and one record per box.
        let dense = scoring == Scoring::Dense;
        let split = patches.partition_point(|p| method.uses_newuoa(p.level));
        let max_tiles = if dense {
            patches
                .iter()
                .filter(|p| p.level >= 3)
                .map(tile_count)
                .max()
                .unwrap_or(0)
        } else {
            0
        };
        const GROUPS: u32 = 512;
        let device = &self.device;
        let dims = warp.dimensions();
        let mut words = vec![0u32; HEADER + RECORD * (1 + patches.len())];
        words[HEADER + 4..HEADER + 7].copy_from_slice(&dims.map(|n| n as u32));
        for (row, p) in words[HEADER + RECORD..]
            .as_chunks_mut::<RECORD>()
            .0
            .iter_mut()
            .zip(patches)
        {
            row[..3].copy_from_slice(&p.lower.map(|n| n as u32));
            row[3] = if dense && p.level >= 3 {
                0
            } else {
                p.side() as u32
            };
            row[4..7].copy_from_slice(&p.widths.map(|n| n as u32));
            row[7] = p.grid().penalty.to_bits();
        }
        let size = self.base.size() * 4;
        let bytes = words.len() as u64 * 4;
        ensure!(
            size.max(bytes) <= device.limits().max_storage_buffer_binding_size,
            "ordered refinement exceeds storage limits"
        );
        let state = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ordered patches"),
            contents: bytemuck::cast_slice(&words),
            usage: Usage::STORAGE | Usage::COPY_SRC | Usage::COPY_DST,
        });
        let volume = |p: &LocalPatch| p.widths.iter().product::<usize>() as u32;
        let field = storage(
            device,
            "prior pull and strain",
            size,
            Usage::COPY_SRC | Usage::COPY_DST,
        );
        let pending = storage(
            device,
            "next patch",
            u64::from(patches.iter().map(volume).max().unwrap()) * 16,
            Usage::empty(),
        );
        let cache = storage(
            device,
            "local trial sites",
            128 * patches.iter().map(|p| p.side().pow(3)).max().unwrap() as u64,
            Usage::empty(),
        );
        let sums = storage(
            device,
            "incremental moments",
            u64::from(GROUPS) * 32,
            Usage::empty(),
        );
        let tile_bytes = 25 * 32 * cache.size().div_ceil(128 * 1024).max(u64::from(max_tiles));
        ensure!(
            max_tiles <= device.limits().max_compute_workgroups_per_dimension
                && tile_bytes <= device.limits().max_storage_buffer_binding_size,
            "dense patch exceeds device limits"
        );
        let tiles = storage(device, "trial moments", tile_bytes, Usage::empty());
        let cfg = &self.config;
        let [base, src] = images;
        let make = |entry, items: &[(u32, &Buffer)]| {
            let pipe = kernel(device, &self.shader, entry);
            let group = bindings(device, &pipe, items);
            (pipe, group)
        };
        let stats = make(
            if dense {
                "dense_init_stats"
            } else {
                "init_stats"
            },
            &[
                (0, cfg),
                (1, base),
                (2, src),
                (3, &self.matrices),
                (4, &sums),
                (15, &field),
                (17, weights),
            ],
        );
        let prepare = make(
            "local_sites",
            &[
                (0, cfg),
                (1, base),
                (15, &field),
                (17, weights),
                (18, &state),
                (19, &cache),
            ],
        );
        let candidates = storage(device, "NEWUOA points", 14 * 12 * 4, Usage::COPY_DST);
        let trials = make(
            "local_trials",
            &[
                (0, cfg),
                (2, src),
                (3, &self.matrices),
                (14, &candidates),
                (18, &state),
                (19, &cache),
                (20, &tiles),
            ],
        );
        let reduce = make("local_reduce", &[(18, &state), (20, &tiles)]);
        let model = make("local_model", &[(18, &state)]);
        let accept = make("local_accept", &[(18, &state)]);
        let compose = make(
            "local_compose",
            &[
                (0, cfg),
                (1, base),
                (2, src),
                (3, &self.matrices),
                (4, &sums),
                (15, &field),
                (16, &pending),
                (17, weights),
                (18, &state),
            ],
        );
        let apply = make(
            "local_apply",
            &[(0, cfg), (15, &field), (16, &pending), (18, &state)],
        );
        let advance = make("local_advance", &[(4, &sums), (18, &state)]);
        let dense_kernels = dense.then(|| {
            (
                make("dense_reset", &[(4, &sums), (18, &state)]),
                make(
                    "dense_patch",
                    &[
                        (0, cfg),
                        (1, base),
                        (2, src),
                        (3, &self.matrices),
                        (15, &field),
                        (16, &pending),
                        (17, weights),
                        (18, &state),
                        (20, &tiles),
                    ],
                ),
                make("dense_advance", &[(18, &state)]),
            )
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        if let Some(seed) = warp.residual_field() {
            // Preserve the original f32 bits. Adding and subtracting voxel
            // coordinates here would lose low bits of the displacement.
            for (chunk, v) in seed.chunks(65536).enumerate() {
                let block: Vec<_> = v.iter().map(|&[x, y, z]| [x, y, z, 0.]).collect();
                self.queue.write_buffer(
                    &field,
                    chunk as u64 * 65536 * 16,
                    bytemuck::cast_slice(&block),
                );
            }
        } else {
            let (grids, codes) = self.upload_passes(warp, None);
            let init = make(
                "init_local",
                &[(0, cfg), (7, &grids), (8, &codes), (15, &field)],
            );
            let [x, y, z] = dims.map(|d| d as u32);
            dispatch(
                &mut encoder,
                &init.0,
                &init.1,
                [x.div_ceil(8), y.div_ceil(8), z.div_ceil(4)],
            );
        }
        dispatch(&mut encoder, &stats.0, &stats.1, [GROUPS, 1, 1]);
        dispatch(&mut encoder, &advance.0, &advance.1, [1; 3]);
        self.queue.submit([encoder.finish()]);
        // Keep command buffers bounded and let Metal execute while the
        // next group is being encoded. The cursor lives entirely on device.
        let stage = staging(device, (HEADER * 4) as u64);
        let mut level = if warp.residual_field().is_some() {
            patches[0].level
        } else {
            0
        };
        if let Some(t) = trace.as_deref_mut() {
            t.proposals.clear();
        }
        for (patch_no, p) in patches[..split].iter().enumerate() {
            let sites = p.side().pow(3) as u32;
            let tiles = sites.div_ceil(1024);
            let grid = p.grid();
            let mut baseline = None;
            // NEWUOA must see the preceding cost before proposing its next
            // candidate. Only moments cross the device boundary during fitting.
            let penalized = dense_kernels.as_ref().filter(|_| p.level >= 3);
            let normalize = |c: &[f32]| {
                let x: [f32; 12] = std::array::from_fn(|k| c[k] / grid.radii[k % 3]);
                self.queue
                    .write_buffer(&state, 12 * 4, bytemuck::cast_slice(&x));
            };
            let coeff = if let Some((reset, trial, _)) = penalized {
                let mut outside = None;
                let count = tile_count(p);
                grid.newuoa(|c| {
                    let width = (c.len() / 12) as u32;
                    let mut enc = device.create_command_encoder(&Default::default());
                    if level != p.level {
                        dispatch(&mut enc, &stats.0, &stats.1, [GROUPS, 1, 1]);
                        dispatch(&mut enc, &reset.0, &reset.1, [1; 3]);
                        level = p.level;
                    }
                    if width == 14 {
                        self.queue.write_buffer(
                            &state,
                            (PROBES * 4) as u64,
                            bytemuck::cast_slice(c),
                        );
                    } else {
                        assert_eq!(width, 1);
                        normalize(c);
                    }
                    dispatch(&mut enc, &trial.0, &trial.1, [width, count, 1]);
                    dispatch(&mut enc, &reduce.0, &reduce.1, [width, 1, 1]);
                    let out = self
                        .read(enc, &state, &stage, (36 + 8 * u64::from(width)) * 4)
                        .map_err(core_error)?;
                    let fixed: &[f64; 7] = outside.get_or_insert_with(|| {
                        // Candidate zero has clipped faces. Its eighth entry
                        // holds the energy actually stored before this box.
                        self.queue.write_buffer(
                            &state,
                            (36 + 24 * 8) * 4,
                            bytemuck::cast_slice(&out[36..44]),
                        );
                        std::array::from_fn(|k| {
                            f64::from(out[4 + k]) - f64::from(out[36 + if k == 6 { 7 } else { k }])
                        })
                    });
                    Ok(out[36..]
                        .as_chunks::<8>()
                        .0
                        .iter()
                        .zip(c.as_chunks::<12>().0)
                        .map(|(row, params)| {
                            let moments = std::array::from_fn(|k| fixed[k] + f64::from(row[k]));
                            let score = grid.cost(moments);
                            if patch_no == 0
                                && let Some(t) = trace.as_deref_mut()
                            {
                                t.proposals.push((
                                    *params,
                                    score,
                                    f64::from(grid.penalty) * moments[6].max(0.).sqrt().sqrt(),
                                ));
                            }
                            score
                        })
                        .collect())
                })?
            } else if scoring != Scoring::Sampled {
                let stats = self.read(
                    device.create_command_encoder(&Default::default()),
                    &state,
                    &stage,
                    12 * 4,
                )?;
                self.dense_search(
                    &grid,
                    fit,
                    images,
                    &field,
                    Some(std::array::from_fn(|i| f64::from(stats[i + 4]))),
                )?
            } else {
                grid.newuoa(|c| {
                    let count = (c.len() / 12) as u32;
                    self.queue
                        .write_buffer(&candidates, 0, bytemuck::cast_slice(c));
                    let mut encoder = device.create_command_encoder(&Default::default());
                    if baseline.is_none() {
                        dispatch(
                            &mut encoder,
                            &prepare.0,
                            &prepare.1,
                            [sites.div_ceil(128), 1, 1],
                        );
                    }
                    dispatch(&mut encoder, &trials.0, &trials.1, [count, tiles, 1]);
                    if tiles > 1 {
                        dispatch(&mut encoder, &reduce.0, &reduce.1, [count, 1, 1]);
                    }
                    // Search header in ordered.wgsl: total at word 4, x at 12,
                    // trial scores at 36. Stats has one trailing padding float.
                    let out = self
                        .read(encoder, &state, &stage, (36 + count as u64 * 8) * 4)
                        .map_err(core_error)?;
                    let stats = |i: usize| std::array::from_fn(|j| out[i + j]);
                    let zero = *baseline.get_or_insert(stats(36));
                    Ok((0..count as usize)
                        .map(|i| p.trial_cost(stats(4), zero, stats(36 + i * 8)))
                        .collect())
                })?
            };
            normalize(&coeff);
            let mut encoder = device.create_command_encoder(&Default::default());
            let n = volume(p).div_ceil(128).min(GROUPS);
            let next = if let Some((_, trial, next)) = penalized {
                dispatch(&mut encoder, &trial.0, &trial.1, [1, tile_count(p), 1]);
                dispatch(&mut encoder, &reduce.0, &reduce.1, [1; 3]);
                next
            } else {
                dispatch(&mut encoder, &compose.0, &compose.1, [n, 1, 1]);
                &advance
            };
            dispatch(&mut encoder, &apply.0, &apply.1, [n, 1, 1]);
            dispatch(&mut encoder, &next.0, &next.1, [1; 3]);
            self.queue.submit([encoder.finish()]);
        }
        for chunk in patches[split..].chunks(if dense { 32 } else { 128 }) {
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                let mut run = |(pipe, bind): &(ComputePipeline, wgpu::BindGroup), n, tiles| {
                    pass.set_pipeline(pipe);
                    pass.set_bind_group(0, bind, &[]);
                    pass.dispatch_workgroups(n, tiles, 1);
                };
                for p in chunk {
                    let n = volume(p).div_ceil(128).min(GROUPS);
                    let (trial, count, needs_reduce) =
                        if let Some((reset, trial, _)) = &dense_kernels {
                            if level != p.level {
                                run(&stats, GROUPS, 1);
                                run(reset, 1, 1);
                                level = p.level;
                            }
                            (trial, tile_count(p), true)
                        } else {
                            let sites = p.side().pow(3) as u32;
                            run(&prepare, sites.div_ceil(128), 1);
                            let count = sites.div_ceil(1024);
                            (&trials, count, count > 1)
                        };
                    for _ in 0..4 {
                        run(trial, 25, count);
                        if needs_reduce {
                            run(&reduce, 25, 1);
                        }
                        run(&model, 1, 1);
                        run(trial, 3, count);
                        if needs_reduce {
                            run(&reduce, 3, 1);
                        }
                        run(&accept, 1, 1);
                    }
                    if let Some((_, _, next)) = &dense_kernels {
                        run(trial, 1, count);
                        run(&reduce, 1, 1);
                        run(&apply, n, 1);
                        run(next, 1, 1);
                    } else {
                        run(&compose, n, 1);
                        run(&apply, n, 1);
                        run(&advance, 1, 1);
                    }
                }
            }
            self.queue.submit([encoder.finish()]);
        }
        let read = |src: &Buffer, n| {
            self.read(
                device.create_command_encoder(&Default::default()),
                src,
                &staging(device, n),
                n,
            )
        };
        let log = read(&state, bytes)?;
        ensure!(
            log[0].to_bits() as usize == patches.len() + 1,
            "incomplete ordered sweep"
        );
        let coefficients: Vec<[f32; 12]> = log[HEADER + RECORD..]
            .as_chunks::<RECORD>()
            .0
            .iter()
            .map(|row| row[8..].try_into().unwrap())
            .collect();
        if let Some(t) = trace {
            t.accepted = patches
                .iter()
                .copied()
                .zip(coefficients.iter().copied())
                .collect();
        }
        let field = read(&field, size)?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| [v[0], v[1], v[2]])
            .collect();
        Ok(LocalSolution {
            coefficients,
            field,
        })
    }

    fn solve_grid(
        &self,
        warp: &Qwarp,
        batch: &HermiteBatch<'_>,
        [prepare, score]: [&ComputePipeline; 2],
        smooth: &[Buffer; 2],
        weights: &Buffer,
        method: HermiteOptimizer,
    ) -> Result<Vec<f32>> {
        let patches = batch.centers.len() as u32;
        let count = batch.offsets.len() as u32;
        let terms = batch.grid.basis.terms() as u32;
        let capacity = 6 * terms;
        let sites_size = u64::from(count) * u64::from(patches) * 64;
        let bytes = u64::from(capacity) * u64::from(patches) * 28;
        // A global patch would otherwise serialize tens of thousands of
        // samples into a single workgroup per trial.
        let tiles = count.div_ceil(1024);
        let trial_size = bytes / 7 * u64::from(3 * terms);
        let bytes = bytes * u64::from(tiles);
        let limits = self.device.limits();
        ensure!(
            patches <= limits.max_compute_workgroups_per_dimension
                && sites_size
                    .max(trial_size)
                    .max(bytes)
                    .max(batch.products.len() as u64 * 16)
                    <= limits.max_storage_buffer_binding_size,
            "Hermite batch exceeds device limits"
        );
        let (grids, codes) = self.upload_passes(warp, None);
        let locations: Vec<_> = batch
            .offsets
            .iter()
            .chain(&batch.centers)
            .map(|&[x, y, z]| [x, y, z, 0.])
            .collect();
        let upload = |data: &[[f32; 4]]| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Hermite samples"),
                    contents: bytemuck::cast_slice(data),
                    usage: Usage::STORAGE,
                })
        };
        let points = upload(&locations);
        let products = upload(&batch.products);
        let sites = storage(&self.device, "prior pull", sites_size, Usage::empty());
        let trials = storage(
            &self.device,
            "Hermite candidates",
            trial_size,
            Usage::COPY_DST,
        );
        let costs = storage(&self.device, "Hermite scores", bytes, Usage::COPY_SRC);
        let dst = staging(&self.device, bytes);
        let clips = batch.global.and_then(|fit| fit.clips).unwrap_or_default();
        self.queue.write_buffer(
            &self.config,
            28,
            bytemuck::cast_slice(&[tiles, count, terms, batch.grid.penalty.to_bits(), 0]),
        );
        self.queue
            .write_buffer(&self.config, 48, bytemuck::cast_slice(&clips));
        let setup = bindings(
            &self.device,
            prepare,
            &[
                (0, &self.config),
                (1, weights),
                (2, &smooth[0]),
                (7, &grids),
                (8, &codes),
                (11, &sites),
                (12, &points),
            ],
        );
        let mut encoder = self.device.create_command_encoder(&Default::default());
        dispatch(
            &mut encoder,
            prepare,
            &setup,
            [count.div_ceil(128), patches, 1],
        );
        self.queue.submit([encoder.finish()]);
        let group = bindings(
            &self.device,
            score,
            &[
                (0, &self.config),
                (2, &smooth[1]),
                (3, &self.matrices),
                (9, &costs),
                (11, &sites),
                (13, &products),
                (14, &trials),
            ],
        );
        Ok(batch.optimize_with(method, |width, coeff| {
            let width = width as u32;
            self.queue
                .write_buffer(&self.config, 44, &width.to_ne_bytes());
            self.queue
                .write_buffer(&trials, 0, bytemuck::cast_slice(coeff));
            let mut encoder = self.device.create_command_encoder(&Default::default());
            dispatch(&mut encoder, score, &group, [patches, width, tiles]);
            self.read(
                encoder,
                &costs,
                &dst,
                u64::from(patches * width * tiles) * 28,
            )
            .map(|v| {
                let rows = v.as_chunks::<7>().0;
                if tiles == 1 {
                    return rows.to_vec();
                }
                rows.chunks_exact(tiles as usize)
                    .map(|chunk| {
                        std::array::from_fn(|k| {
                            chunk.iter().map(|r| f64::from(r[k])).sum::<f64>() as f32
                        })
                    })
                    .collect()
            })
            .map_err(core_error)
        })?)
    }
}

impl GpuRegistration<'_> {
    /// Invert a Hermite pull at a batch of source IJK points. Use this for
    /// anatomical surface vertices after converting scanner mm to voxels.
    pub fn hermite_base_ijk(&mut self, warp: &Qwarp, points: &[[f32; 3]]) -> Result<Vec<[f32; 3]>> {
        ensure!(
            warp.dimensions() == self.pair.base.dimensions() && warp.passes().next().is_none(),
            "expected a Hermite warp on the base grid"
        );
        ensure!(
            points.iter().flatten().all(|v| v.is_finite()),
            "nonfinite source coordinate"
        );
        if points.is_empty() {
            return Ok(Vec::new());
        }
        let limits = self.device.limits();
        let groups = points.len().div_ceil(128);
        ensure!(
            groups <= limits.max_compute_workgroups_per_dimension as usize
                && points.len() as u64 * 16 <= limits.max_storage_buffer_binding_size,
            "point batch exceeds device limits"
        );
        self.setup(&[*warp.inverse_affine()], 1);
        let pipeline = kernel(&self.device, &self.shader, "inverse_points");
        let (grids, codes) = self.upload_passes(warp, None);
        let xyz: Vec<_> = points.iter().map(|&[x, y, z]| [x, y, z, 1.]).collect();
        let input = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("source vertices"),
                contents: bytemuck::cast_slice(&xyz),
                usage: Usage::STORAGE,
            });
        let bytes = points.len() as u64 * 12;
        let out = storage(&self.device, "base vertices", bytes, Usage::COPY_SRC);
        let dst = staging(&self.device, bytes);
        let group = bindings(
            &self.device,
            &pipeline,
            &[
                (0, &self.config),
                (3, &self.matrices),
                (7, &grids),
                (8, &codes),
                (9, &out),
                (12, &input),
            ],
        );
        let mut encoder = self.device.create_command_encoder(&Default::default());
        dispatch(&mut encoder, &pipeline, &group, [groups as u32, 1, 1]);
        let v = self.read(encoder, &out, &dst, bytes)?;
        ensure!(
            v.iter().all(|x| x.is_finite()),
            "nonfinite inverse coordinates"
        );
        Ok(v.as_chunks::<3>().0.to_vec())
    }
}

#[cfg(test)]
mod trace;
