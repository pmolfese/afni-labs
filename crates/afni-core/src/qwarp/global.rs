//! Level zero of IW3D_warpomatic. Prepare on the host once so both
//! backends use the same mask, coordinate system and clipping constants.
use super::{invalid, map_ijk, Pull, Registration, Result, VolumeSampler};
use crate::automask::{clip_finite, keep_largest_component_6, NEIGHBORS_18};

type Dims = [usize; 3];

// Independent slabs. Bound thread count and avoid spawning for small arrays.
fn slabs(out: &mut [f32], plane: usize, f: impl Fn(usize, &mut [f32]) + Sync) {
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(12)
        .min(out.len().div_ceil(65536));
    if workers <= 1 {
        return f(0, out);
    }
    let chunk = (out.len() / plane).div_ceil(workers) * plane;
    std::thread::scope(|scope| {
        let f = &f;
        for (i, data) in out.chunks_mut(chunk).enumerate() {
            scope.spawn(move || f(i * chunk, data));
        }
    });
}

// edt_blur.c fir_gaussian_load integrates across a voxel with 22 intervals.
fn kernel(sigma: f32, size: usize) -> Vec<f32> {
    let radius = ((2.5 * sigma).ceil() as usize).min(size / 2);
    let dx = 1. / sigma;
    let mut total = 0f32;
    let mut taps = Vec::new();
    for k in 0..=radius {
        let mut sum = 0.;
        for j in -11i32..=11 {
            let x = f64::from(k as f32 * dx) + j as f64 * f64::from(dx) / 22.;
            sum += (-0.5 * x * x).exp() * if j.abs() == 11 { 0.5 } else { 1. };
        }
        total = (f64::from(total) + if k == 0 { sum } else { 2. * sum }) as f32;
        taps.push(sum as f32);
    }
    for t in &mut taps {
        *t *= total.recip();
    }
    taps
}

// FIR_blur_volume_3d mirrors about the first and last voxel centers.
fn fir(mut src: Vec<f32>, dims: Dims, sigma: f32) -> Vec<f32> {
    let [nx, ny, _] = dims;
    let mut dst = vec![0.; src.len()];
    let mut step = 1;
    for size in dims {
        let k = kernel(sigma, size);
        let r = k.len() - 1;
        // C unrolls radii 1..7, summing from the outer pair inward.
        // Equal-valued samples can cross a clip limit if we reorder this.
        let taps: Vec<_> = (0..=r).map(|a| if r <= 7 { r - a } else { a }).collect();
        slabs(&mut dst, nx * ny, |start, out| {
            if step == 1 {
                let mut row = vec![0.; nx + 2 * r];
                for (j, line) in out.chunks_exact_mut(nx).enumerate() {
                    let i = start + j * nx;
                    row[r..r + nx].copy_from_slice(&src[i..i + nx]);
                    for a in 1..=r {
                        row[r - a] = row[r + a];
                        row[r + nx - 1 + a] = row[r + nx - 1 - a];
                    }
                    line.fill(0.);
                    for &a in &taps {
                        if a == 0 {
                            for (v, &x) in line.iter_mut().zip(&row[r..]) {
                                *v += k[0] * x;
                            }
                            continue;
                        }
                        for (x, v) in line.iter_mut().enumerate() {
                            *v += k[a] * (row[r + x - a] + row[r + x + a]);
                        }
                    }
                }
            } else {
                for (j, line) in out.chunks_exact_mut(step).enumerate() {
                    let i = start + step * j;
                    let p = i / step % size;
                    line.fill(0.);
                    for &a in &taps {
                        let weight = k[a];
                        if a == 0 {
                            for (v, &x) in line.iter_mut().zip(&src[i..]) {
                                *v += weight * x;
                            }
                            continue;
                        }
                        let l = i - p * step + p.abs_diff(a) * step;
                        let h = i + (size - 1 - p) * step - (size - 1 - p).abs_diff(a) * step;
                        for ((v, &x), &y) in line.iter_mut().zip(&src[l..]).zip(&src[h..]) {
                            *v += weight * (x + y);
                        }
                    }
                }
            }
        });
        std::mem::swap(&mut src, &mut dst);
        step *= size;
    }
    src
}

// mri_medianfilter uses positive neighbors within 2.25 voxels. The two
// cleared face layers ensure every retained center has a full stencil.
fn median(src: &[f32], [nx, ny, _]: Dims) -> Vec<f32> {
    let mut offsets = vec![];
    for k in -2isize..=2 {
        for j in -2isize..=2 {
            for i in -2isize..=2 {
                if i * i + j * j + k * k <= 5 {
                    offsets.push(i + nx as isize * (j + ny as isize * k));
                }
            }
        }
    }
    let mut out = vec![0.; src.len()];
    slabs(&mut out, nx * ny, |start, slab| {
        let mut buf = [0f32; 57];
        for (p, v) in slab.iter_mut().enumerate() {
            let index = p + start;
            if src[index] == 0. {
                continue;
            }
            let mut n = 0;
            for &offset in &offsets {
                let a = src[index.wrapping_add_signed(offset)];
                if a > 0. {
                    buf[n] = a;
                    n += 1;
                }
            }
            let (lo, mid, _) = buf[..n].select_nth_unstable_by(n / 2, f32::total_cmp);
            *v = if n % 2 == 1 {
                *mid
            } else {
                0.5 * (*mid + lo.iter().copied().fold(0., f32::max))
            };
        }
    });
    out
}

// THD_mask_erode(redilate=1,NN=2) requires all 18 neighbors to survive.
// Only originally present voxels may be restored.
fn clean(mask: &mut [bool], dims: Dims) -> Result<()> {
    keep_largest_component_6(mask, dims)?;
    let [nx, ny, nz] = dims;
    let offsets = NEIGHBORS_18.map(|[i, j, k]| i + nx as isize * (j + ny as isize * k));
    let mut restored = vec![false; mask.len()];
    for z in 1..nz - 1 {
        for y in 1..ny - 1 {
            let start = nx * (y + ny * z);
            for i in start + 1..start + nx - 1 {
                if mask[i] && offsets.iter().all(|&a| mask[i.wrapping_add_signed(a)]) {
                    restored[i] = true;
                    for a in offsets {
                        restored[i.wrapping_add_signed(a)] = true;
                    }
                }
            }
        }
    }
    keep_largest_component_6(&mut restored, dims)?;
    mask.copy_from_slice(&restored);
    Ok(())
}

fn weights(image: &[f32], dims: Dims) -> Result<Vec<f32>> {
    let [nx, ny, nz] = dims;
    let [fx, fy, fz] = dims.map(|n| (n / 25 + 2).min((n - 1) / 6));
    let mut a = vec![0.; image.len()];
    for z in fz..nz - fz {
        for y in fy..ny - fy {
            let i = nx * (y + ny * z);
            for x in i + fx..i + nx - fx {
                a[x] = image[x].abs();
            }
        }
    }
    let top = 3. * clip_finite(&a, 0.5) as f32;
    if top <= 0. {
        return Err(invalid("insufficient foreground for Qwarp autoweight"));
    }
    for v in &mut a {
        *v = v.min(top);
    }
    // 3dQwarp.c passes wt_gausmooth directly as sigma, despite its FWHM log.
    let mut w = fir(median(&a, dims), dims, 4.5);
    let bottom = (0.05 * w.iter().copied().fold(0., f32::max))
        .max(0.33 * clip_finite(&w, 0.33f32.into()) as f32);
    let mut mask: Vec<_> = w.iter().map(|&v| v >= bottom).collect();
    clean(&mut mask, dims)?;
    let mut peak = 0f32;
    for (v, keep) in w.iter_mut().zip(mask) {
        if !keep {
            *v = 0.;
        }
        peak = peak.max(*v);
    }
    if peak <= 0. {
        return Err(invalid("empty Qwarp autoweight mask"));
    }
    for v in &mut w {
        *v *= peak.recip();
    }
    Ok(w)
}

fn support(weights: &[f32], dims: Dims) -> ([usize; 3], Dims) {
    let [nx, ny, _] = dims;
    let mut lo = dims;
    let mut hi = [0; 3];
    for (i, &w) in weights.iter().enumerate() {
        if w == 0. {
            continue;
        }
        let p = [i % nx, i / nx % ny, i / (nx * ny)];
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    for k in 0..3 {
        let pad = (hi[k] - lo[k]) / 8;
        lo[k] = lo[k].saturating_sub(pad).max(1);
        hi[k] = (hi[k] + pad).min(dims[k] - 2);
    }
    (lo, std::array::from_fn(|i| hi[i] - lo[i] + 1))
}

// INCOR_clipate and IW3D_setup_for_improvement. Store the two thresholds
// followed by the two replacement intensities, in shader order.
pub(super) fn clip(mut data: Vec<f32>) -> Option<[f32; 4]> {
    data.retain(|v| *v < 1e10);
    if data.len() < 666 {
        return None;
    }
    let min = data.iter().copied().fold(f32::INFINITY, f32::min);
    if min < 0. {
        return None;
    }
    let max = data.iter().copied().fold(min, f32::max);
    let lo = clip_finite(&data, 0.321f32.into()) as f32;
    let f = 0.987 * data.len() as f32;
    let (_, a, tail) = data.select_nth_unstable_by(f as usize, f32::total_cmp);
    let b = tail.iter().copied().fold(max, f32::min);
    let hi = (((1. - f64::from(f.fract())) * f64::from(*a) + f64::from(f.fract() * b)) as f32)
        .min(6.543 * lo);
    let delta = 0.05 * (hi - lo);
    (hi > lo).then_some([
        lo,
        hi,
        lo - delta.min(0.5 * (lo - min)),
        hi + delta.min(0.5 * (max - hi)),
    ])
}

/// Prepared level-zero images. Shared by all five global stages.
#[derive(Debug)]
pub struct GlobalFit {
    /// Normalized mri_weightize weights on the base grid.
    pub weights: Vec<f32>,
    /// Blurred fitting images on their respective native grids.
    pub images: [Vec<f32>; 2],
    /// Base and source clip limits and replacement values, if usable.
    pub clips: Option<[[f32; 4]; 2]>,
    pub(super) lower: Dims,
    pub(super) widths: Dims,
}

impl GlobalFit {
    pub(super) fn new(pair: &Registration<'_>, affine: Pull) -> Result<Self> {
        let dims = pair.base.dimensions();
        let weights = weights(pair.base.values(), dims)?;
        let (lower, widths) = support(&weights, dims);
        let images = [&pair.base, &pair.source]
            .map(|frame| fir(frame.values().to_vec(), frame.dimensions(), 2.345 / 2.35482));
        let sampler = VolumeSampler::new(pair.source.dimensions(), &images[1])?;
        let mut clips = None;
        if ![pair.base.values(), pair.source.values()]
            .into_iter()
            .flatten()
            .any(|v| *v < 0.)
        {
            let mut x = Vec::new();
            let mut y = Vec::new();
            let [nx, ny, _] = dims;
            for (i, &w) in weights.iter().enumerate() {
                if w <= 0. {
                    continue;
                }
                x.push(images[0][i]);
                let p = [i % nx, i / nx % ny, i / (nx * ny)].map(|v| v as f32);
                y.push(sampler.trilinear(map_ijk(&affine, p))?);
            }
            clips = clip(x).zip(clip(y)).map(|(a, b)| [a, b]);
        }
        Ok(Self {
            weights,
            images,
            clips,
            lower,
            widths,
        })
    }
}
