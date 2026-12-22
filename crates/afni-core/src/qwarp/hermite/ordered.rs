//! Default 3dQwarp local sweep (no padding, workhard or explicit grid list).
use super::*;

type Dims = [usize; 3];

/// One accepted-for-search box from IW3D_warpomatic, in sweep order.
#[derive(Clone, Copy, Debug)]
pub struct LocalPatch {
    /// One-based refinement level.
    pub level: usize,
    /// Inclusive low corner in base IJK.
    pub lower: Dims,
    /// Actual widths, including any asymmetric extension of the terminal patch.
    pub widths: Dims,
}

impl LocalPatch {
    /// Number of stratified trial samples on each axis. Commits are dense.
    pub fn side(self) -> usize {
        // Keep the previous minimum density on small patches, target
        // two-voxel sampling on the longest axis, and cap coarse trials.
        let width = *self.widths.iter().max().unwrap();
        let min_samples = if width <= 21 { 9 } else { 10 };
        width
            .div_ceil(2)
            .clamp(min_samples, 48)
            .min(*self.widths.iter().min().unwrap())
    }
    /// Geometry and penalty for the twelve-parameter local cubic.
    pub fn grid(self) -> HermiteGrid {
        HermiteGrid {
            basis: CubicLite,
            radii: self.widths.map(|n| n as f32 * 0.5),
            global: false,
            origin: std::array::from_fn(|i| {
                self.lower[i] as f32 + (self.widths[i] - 1) as f32 * 0.5
            }),
            shape: [1; 3],
            penalty: penalty(self.level),
        }
    }
    /// Cost of a trial from the incoming whole-image statistics and two
    /// sets of sampled patch moments (unchanged pull and trial pull).
    pub fn trial_cost(self, total: [f32; 7], baseline: [f32; 7], trial: [f32; 7]) -> f64 {
        let scale = self.widths.iter().product::<usize>() as f64 / self.side().pow(3) as f64;
        let stats = std::array::from_fn(|i| {
            f64::from(total[i]) + scale * (f64::from(trial[i]) - f64::from(baseline[i]))
        });
        objective(stats, penalty(self.level))
    }
    fn eligible(self, fit: &GlobalFit, dims: Dims, avg: f32, force: bool) -> bool {
        let [nx, ny, _] = dims;
        let [x, y, z] = self.lower;
        let [sx, sy, sz] = self.widths;
        let mut count = 0;
        let mut sum = 0f32;
        let first = fit.images[0][x + nx * (y + ny * z)];
        let mut varies = false;
        for k in z..z + sz {
            for j in y..y + sy {
                let i = x + nx * (j + ny * k);
                varies = varies || fit.images[0][i..i + sx].iter().any(|&v| v != first);
                for &w in &fit.weights[i..i + sx] {
                    count += usize::from(w > 0.);
                    sum += w;
                }
            }
        }
        let n = (sx * sy * sz) as f32;
        varies && (force || (count as f32 >= 0.333 * n && sum >= 0.166 * n * avg))
    }
}

// Generate distances along the sweep, reflecting them on even levels.
// A small final gap expands a patch. An overshoot shifts the full box back.
fn axis(lo: usize, hi: usize, n: usize, width: usize, forward: bool) -> Vec<(usize, usize)> {
    let step = ((width - 1) / 2).max(1);
    let pad = step / 4 + 1;
    let left = lo.saturating_sub(pad).max(1);
    let right = (hi + pad).min(n - 2);
    let span = right + 1 - left;
    let mut v = vec![];
    let mut start = 0;
    loop {
        let end = start + width;
        let done = end + width / 4 >= span;
        let (a, b) = if end >= span {
            if forward {
                ((right + 1).saturating_sub(width), right + 1)
            } else {
                (left, (left + width).min(n))
            }
        } else {
            let stop = if done { span } else { end };
            if forward {
                (left + start, left + stop)
            } else {
                (right + 1 - stop, right + 1 - start)
            }
        };
        v.push((a, b - a));
        if done {
            break;
        }
        start += step;
    }
    v
}

pub(super) fn plan(fit: &GlobalFit, dims: Dims) -> Vec<LocalPatch> {
    let [nx, ny, _] = dims;
    let mut lo = dims;
    let mut hi = [0; 3];
    let mut sum = 0f32;
    let mut count = 0;
    for (i, &w) in fit.weights.iter().enumerate() {
        if w <= 0. {
            continue;
        }
        count += 1;
        sum += w;
        let p = [i % nx, i / nx % ny, i / (nx * ny)];
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    let avg = sum / count as f32;
    let mut patches = vec![];
    const SHRINK: f32 = 0.749999;
    for level in 1.. {
        let scale = SHRINK.powf(level as f32);
        let mut widths = fit.widths.map(|n| (n as f32 * scale) as usize | 1);
        let max = *widths.iter().max().unwrap();
        if max < 17 {
            break;
        }
        let last = max as f32 / 17. * SHRINK <= 1.00001;
        for a in 0..3 {
            widths[a] = if last { 17 } else { widths[a].max(17) }.min(dims[a]);
        }
        let forward = level % 2 == 1;
        let axes: [Vec<_>; 3] =
            std::array::from_fn(|i| axis(lo[i], hi[i], dims[i], widths[i], forward));
        let [slow, mid, fast] = if forward { [2, 1, 0] } else { [0, 1, 2] };
        let before = patches.len();
        for &a in &axes[slow] {
            for &b in &axes[mid] {
                for &c in &axes[fast] {
                    let xyz = if forward { [c, b, a] } else { [a, b, c] };
                    let patch = LocalPatch {
                        level,
                        lower: xyz.map(|x| x.0),
                        widths: xyz.map(|x| x.1),
                    };
                    if patch.eligible(fit, dims, avg, false) {
                        patches.push(patch);
                    }
                }
            }
        }
        if patches.len() == before {
            let lower = std::array::from_fn(|i| (lo[i] + hi[i]).saturating_sub(widths[i]) / 2);
            let patch = LocalPatch {
                level,
                lower,
                widths: std::array::from_fn(|i| widths[i].min(dims[i] - lower[i])),
            };
            if patch.eligible(fit, dims, avg, true) {
                patches.push(patch);
            }
        }
        if last {
            break;
        }
    }
    patches
}

/// Dense residual displacement in base voxels and one set of voxel-unit
/// cubic coefficients per local patch, in the supplied order.
#[derive(Debug)]
pub struct LocalSolution {
    /// X-fastest voxel order, one xyz triple per voxel.
    pub field: Vec<V>,
    /// Four tensor terms, xyz components interleaved.
    pub coefficients: Vec<[f32; 12]>,
}

fn lerp(a: V, b: V, t: f32) -> V {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

// Trilinear sampling of the residual displacement, including its exact
// piecewise derivative for inversion. Avoid extrapolating the residual.
#[inline]
pub(super) fn sample(field: &[V], dims: Dims, p: V) -> (V, Mat) {
    let q: V = std::array::from_fn(|i| p[i].clamp(0., (dims[i] - 1) as f32));
    let [i, j, k] = q.map(|v| v as usize);
    let [nx, ny, nz] = dims;
    let [x, y, z] = [q[0] - i as f32, q[1] - j as f32, q[2] - k as f32];
    let a = i + nx * (j + ny * k);
    let dx = usize::from(i + 1 < nx);
    let dy = usize::from(j + 1 < ny) * nx;
    let dz = usize::from(k + 1 < nz) * nx * ny;
    let row = |u: usize| lerp(field[u], field[u + dx], x);
    let (r, s, t, u) = (row(a), row(a + dy), row(a + dz), row(a + dy + dz));
    let (v, w) = (lerp(r, s, y), lerp(t, u, y));
    let diff = |a: V, b: V| std::array::from_fn(|i| a[i] - b[i]);
    let slope = |n: usize| diff(field[n + dx], field[n]);
    let jac = [
        lerp(
            lerp(slope(a), slope(a + dy), y),
            lerp(slope(a + dz), slope(a + dy + dz), y),
            z,
        ),
        lerp(diff(s, r), diff(u, t), z),
        diff(w, v),
    ];
    (lerp(v, w, z), std::array::from_fn(|i| add(jac[i], ID[i])))
}

pub(super) fn inverse(field: &[V], dims: Dims, target: V) -> V {
    let mut p = target;
    let cross = |a: V, b: V| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: V, b: V| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    for _ in 0..24 {
        let (d, [x, y, z]) = sample(field, dims, p);
        let e = std::array::from_fn(|i| target[i] - (p[i] + d[i]));
        if dot(e, e) < 1e-10 {
            break;
        }
        let det = dot(x, cross(y, z));
        let step = if det > 0.05 {
            [cross(y, z), cross(z, x), cross(x, y)].map(|v| dot(e, v) / det)
        } else {
            e.map(|v| v * 0.5)
        };
        p = add(p, step);
    }
    p
}

fn moments(fit: &GlobalFit, i: usize, b: f32) -> [f64; 6] {
    let w = f64::from(fit.weights[i]);
    let a = fit.images[0][i];
    let (x, y, w) = if let Some(c) = fit.clips {
        clipped(a, b, w, c)
    } else {
        (a, b, w)
    };
    [x, x * x, y, y * y, x * y, 1.].map(|v| f64::from(v) * w)
}

fn gradient(d: &[V], i: usize, dims: Dims) -> Mat {
    let [nx, ny, _] = dims;
    let p = [i % nx, i / nx % ny, i / (nx * ny)];
    std::array::from_fn(|k| {
        let h = [1, nx, nx * ny][k];
        let l = if p[k] > 0 { i - h } else { i };
        let r = if p[k] + 1 < dims[k] { i + h } else { i };
        std::array::from_fn(|j| ID[k][j] + 0.5 * (d[r][j] - d[l][j]))
    })
}

pub(super) fn cpu_local(
    pair: &Registration<'_>,
    warp: &mut Qwarp,
    fit: &GlobalFit,
    patches: &[LocalPatch],
    mut solve: impl FnMut(&Qwarp, &HermiteBatch<'_>) -> Result<Vec<f32>>,
) -> Result<()> {
    let dims = warp.dims;
    let [nx, ny, _] = dims;
    let affine = warp.affine;
    let source = VolumeSampler::new(pair.source.dimensions(), &fit.images[1])?;
    let resume = !warp.dense.is_empty();
    let mut field = if resume {
        std::mem::take(&mut warp.dense)
    } else {
        vec![[0.; 3]; fit.weights.len()]
    };
    let mut intensity = vec![0.; field.len()];
    let mut total = [0.; 7];
    for (i, d) in field.iter_mut().enumerate() {
        let p = [i % nx, i / nx % ny, i / (nx * ny)].map(|v| v as f32);
        let q = if resume {
            add(p, *d)
        } else {
            let q = warp.residual(p).0;
            *d = std::array::from_fn(|a| q[a] - p[a]);
            q
        };
        intensity[i] = source.trilinear(map_ijk(&affine, q))?;
        for (t, x) in total.iter_mut().zip(moments(fit, i, intensity[i])) {
            *t += x;
        }
    }
    warp.dense = field;
    let mut energy: Vec<_> = (0..warp.dense.len())
        .map(|i| strain_energy(gradient(&warp.dense, i, dims)))
        .collect();
    total[6] = energy.iter().map(|&x| f64::from(x)).sum();
    let mut tmp = Vec::new();
    for &patch in patches {
        let grid = patch.grid();
        let side = patch.side();
        let n = side.pow(3);
        let offsets: Vec<V> = (0..n)
            .map(|i| {
                let cell = [i % side, i / side % side, i / (side * side)];
                std::array::from_fn(|k| {
                    ((2 * cell[k] + 1) * patch.widths[k] / (2 * side)) as f32 + 0.5 - grid.radii[k]
                })
            })
            .collect();
        let products = offsets
            .iter()
            .flat_map(|p| {
                CubicLite.products(std::array::from_fn(|k| p[k] / grid.radii[k]), grid.radii)
            })
            .collect();
        let volume = patch.widths.iter().product::<usize>();
        let batch = HermiteBatch {
            grid: &grid,
            centers: vec![grid.origin],
            global: Some(fit),
            offsets,
            products,
            level: patch.level,
            context: Some((total, volume as f64 / n as f64)),
        };
        let c = solve(warp, &batch)?;
        if c.len() != 12 || !grid.valid(&c) {
            return Err(invalid("invalid local coefficients"));
        }
        if c.iter().all(|&v| v == 0.) {
            continue;
        }
        // Read the old field throughout the patch before replacing any voxel.
        let [sx, sy, _] = patch.widths;
        tmp.clear();
        for j in 0..volume {
            let offset = [j % sx, j / sx % sy, j / (sx * sy)];
            let [x, y, z] = std::array::from_fn(|a| patch.lower[a] + offset[a]);
            let p = [x, y, z].map(|v| v as f32);
            let i = x + nx * (y + ny * z);
            let (d, g) = grid.evaluate(&c, p);
            let q = add(p, d);
            let new = add(d, sample(&warp.dense, dims, q).0);
            let jac = gradient(&warp.dense, i, dims);
            let e = strain_energy(g.map(|v| mul(jac, v)));
            total[6] += f64::from(e) - f64::from(energy[i]);
            energy[i] = e;
            if fit.weights[i] > 0. {
                let v = source.trilinear(map_ijk(&affine, add(p, new)))?;
                let old = moments(fit, i, intensity[i]);
                for (k, m) in moments(fit, i, v).iter().enumerate() {
                    total[k] += m - old[k];
                }
                intensity[i] = v;
            }
            tmp.push(new);
        }
        for (j, row) in tmp.chunks_exact(sx).enumerate() {
            let [x, y, z] = patch.lower;
            let i = x + nx * (y + j % sy + ny * (z + j / sy));
            warp.dense[i..i + sx].copy_from_slice(row);
        }
        warp.hermite.push((grid, c));
    }
    Ok(())
}

pub(super) fn site(warp: &Qwarp, p: V, i: usize) -> (V, Mat) {
    if warp.dense.is_empty() {
        warp.residual(p)
    } else {
        (add(p, warp.dense[i]), gradient(&warp.dense, i, warp.dims))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        affine::{AffineTransform, CoordinateConvention::AfniDICOM},
        registration::Frame,
    };

    #[test]
    fn afni_local_sweep_trace() -> Result<()> {
        // AFNI 26.3.16, OMP_NUM_THREADS=1, -nopad -minpatch 17 -verb -verb.
        // The 270 printed cubic12 boxes factor into these inclusive intervals.
        let dims = [57, 59, 50];
        let image = |shift| {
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
        let (a, b) = (image(0), image(1));
        let identity = AffineTransform::identity(AfniDICOM);
        let grid = *identity.matrix();
        let pair = Registration {
            base: Frame::new(dims, &a, grid)?,
            source: Frame::new(dims, &b, grid)?,
        };
        let fit = GlobalFit::new(&pair, pair.pull(&identity)?)?;
        let patches = plan(&fit, dims);
        assert_eq!(patches.len(), 270);
        let axes = [
            [
                vec![(1, 41), (15, 55)],
                vec![(1, 43), (15, 57)],
                vec![(1, 35), (14, 48)],
            ],
            [
                vec![(25, 55), (10, 40), (1, 31)],
                vec![(25, 57), (1, 41)],
                vec![(22, 48), (9, 35), (1, 27)],
            ],
            [
                vec![(1, 23), (12, 34), (23, 45), (33, 55)],
                vec![(1, 25), (13, 37), (25, 49), (33, 57)],
                vec![(1, 21), (11, 31), (21, 41), (28, 48)],
            ],
            [
                vec![(39, 55), (31, 47), (23, 39), (15, 31), (7, 23), (1, 17)],
                vec![(41, 57), (33, 49), (25, 41), (17, 33), (9, 25), (1, 17)],
                vec![(32, 48), (24, 40), (16, 32), (8, 24), (1, 17)],
            ],
        ];
        let mut cursor = 0;
        for (level, [x, y, z]) in axes.into_iter().enumerate() {
            for i in 0..x.len() * y.len() * z.len() {
                let [a, b, c] = if level % 2 == 0 {
                    [i % x.len(), i / x.len() % y.len(), i / (x.len() * y.len())]
                } else {
                    [i / (z.len() * y.len()), i / z.len() % y.len(), i % z.len()]
                };
                let p = patches[cursor];
                assert_eq!(p.level, level + 1);
                for (j, (lo, hi)) in [x[a], y[b], z[c]].into_iter().enumerate() {
                    assert_eq!((p.lower[j], p.lower[j] + p.widths[j] - 1), (lo, hi));
                }
                cursor += 1;
            }
        }
        Ok(())
    }

    #[test]
    fn restart_preserves_field_and_original_schedule() -> Result<()> {
        let dims = [57, 59, 50];
        let image: Vec<_> = (0..57 * 59 * 50).map(|i| (1 + i % 37) as f32).collect();
        let id = AffineTransform::identity(AfniDICOM);
        let x = Frame::new(dims, &image, *id.matrix())?;
        let pair = Registration {
            base: x.clone(),
            source: x,
        };
        let pull = pair.pull(&id)?;
        let mut seed = vec![[0.; 3]; image.len()];
        seed[17 + 57 * (21 + 59 * 30)] = [0.5, -0.25, 1e-9];
        let resumed =
            pair.qwarp_hermite_resume_with(pull, 2, seed.clone(), |warp, fit, patches| {
                let schedule = plan(fit, dims);
                let rest = &schedule[schedule.partition_point(|p| p.level <= 2)..];
                assert_eq!(patches[0].level, 3);
                assert_eq!(patches.len(), rest.len());
                for (p, expected) in patches.iter().zip(rest) {
                    assert_eq!(
                        (p.level, p.lower, p.widths),
                        (expected.level, expected.lower, expected.widths)
                    );
                }
                assert_eq!(warp.residual_field(), Some(seed.as_slice()));
                assert_eq!(warp.source_ijk([17., 21., 30.]), [17.5, 20.75, 30.]);
                Ok(LocalSolution {
                    field: seed.clone(),
                    coefficients: vec![[0.; 12]; patches.len()],
                })
            })?;
        assert_eq!(resumed.residual_field(), Some(seed.as_slice()));
        let reject = |level, data| {
            assert!(pair
                .qwarp_hermite_resume_with(pull, level, data, |_, _, _| unreachable!())
                .is_err());
        };
        reject(2, vec![]);
        reject(usize::MAX, seed.clone());
        seed[0][1] = f32::NAN;
        reject(2, seed);
        Ok(())
    }

    #[test]
    fn eligibility_requires_both_weight_and_coverage() {
        let dims = [17; 3];
        let n = 17usize.pow(3);
        let mut fit = GlobalFit {
            weights: vec![0.; n],
            images: [vec![0.; n], vec![0.; n]],
            clips: None,
            lower: [0; 3],
            widths: dims,
        };
        let p = LocalPatch {
            level: 1,
            lower: [0; 3],
            widths: dims,
        };
        fit.images[0][1] = 1.;
        fit.weights[..n / 4].fill(1.);
        assert!(!p.eligible(&fit, dims, 1., false));
        fit.weights.fill(0.1);
        assert!(!p.eligible(&fit, dims, 1., false));
        fit.weights.fill(0.2);
        assert!(p.eligible(&fit, dims, 1., false));
        fit.images[0].fill(1.);
        assert!(!p.eligible(&fit, dims, 1., true));
    }

    #[test]
    fn overlapping_updates_read_the_last_committed_field() -> Result<()> {
        let dims = [37, 35, 33];
        let image: Vec<_> = (0..37 * 35 * 33).map(|i| (1 + i % 23) as f32).collect();
        let id = AffineTransform::identity(AfniDICOM);
        let x = Frame::new(dims, &image, *id.matrix())?;
        let pair = Registration {
            base: x.clone(),
            source: x,
        };
        let mut local = 0;
        let mut point = [0.; 3];
        let mut first = None;
        let mut expected = [0.; 3];
        let fit = pair.qwarp_hermite_with(pair.pull(&id)?, |warp, batch| {
            let g = batch.grid;
            let mut c = vec![0.; g.basis.terms() * 3];
            if !g.global {
                local += 1;
                if local == 1 {
                    c[0] = 0.25;
                    first = Some(g.clone());
                } else if local == 2 {
                    let prev = first.as_ref().unwrap();
                    point = std::array::from_fn(|i| ((prev.origin[i] + g.origin[i]) * 0.5).round());
                    assert!(warp.source_ijk(point)[0] > point[0]);
                    c[1] = 0.25;
                    let q = add(point, g.evaluate(&c, point).0);
                    expected = warp.source_ijk(q);
                }
            }
            Ok(c)
        })?;
        assert!(local > 2);
        assert!(expected[1] > point[1]);
        let result = fit.source_ijk(point);
        assert!((0..3).all(|i| (result[i] - expected[i]).abs() < 1e-5));
        let back = fit.base_ijk(result);
        assert!((0..3).all(|i| (back[i] - point[i]).abs() < 1e-4));
        Ok(())
    }
}

#[cfg(test)]
mod trace;
