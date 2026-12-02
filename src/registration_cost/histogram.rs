// PUBLIC DOMAIN NOTICE: United States Government work; see LICENSE.
use super::{invalid, validate_samples};
use crate::Result;

/// Explicit counterpart of AFNI's process-global 2D histogram settings.
/// All pairs are ordered `(source, base)` when passed to the evaluator.
#[derive(Debug, Clone)]
pub struct HistogramOptions {
    /// Number of bins (3..=255); None uses floor(n^power), clamped to that range.
    pub bins: Option<usize>,
    /// AFNI's default exponent is 0.33333333333 (not an exact cube root).
    pub power: f64,
    /// Inclusive source/base ranges. None reproduces C's auto-range scan.
    pub ranges: Option<[(f32, f32); 2]>,
    /// Interior clip ranges, with end bins for outliers. Used only when both
    /// clips lie strictly inside the outer ranges, as in `stuff_2Dhist`.
    pub clips: Option<[(f32, f32); 2]>,
    /// Explicit unequal bin boundaries, each length bins+1 and strictly increasing.
    /// Overrides ranges, clips, bins and power.
    pub boundaries: Option<[Vec<f32>; 2]>,
}
impl Default for HistogramOptions {
    fn default() -> Self {
        Self {
            bins: None,
            power: 0.33333333333,
            ranges: None,
            clips: None,
            boundaries: None,
        }
    }
}
impl HistogramOptions {
    pub(super) fn reversed(&self) -> Self {
        let mut o = self.clone();
        if let Some(v) = &mut o.ranges {
            v.swap(0, 1);
        }
        // GA swaps data/ranges for CR, but leaves process-global clips and
        // unequal boundaries in their original source/base order. Preserve it.
        o
    }
    /// Prepare AFNI's mostly-equal-width histogram clips (`GA_HIST_CLEQWD`).
    /// Prepare once on the fixed reference sample arrays, then reuse while optimizing.
    pub fn clipped(source: &[f32], base: &[f32]) -> Result<Self> {
        validate_samples(source, base, None)?;
        let clip = |values: &[f32]| -> Result<Option<(f32, f32)>> {
            let mut v: Vec<f32> = values.iter().copied().filter(|x| *x < 1e10).collect();
            if v.len() < 666 || v.iter().any(|x| *x < 0.0) {
                return Ok(None);
            }
            let doubles: Vec<f64> = v.iter().map(|x| *x as f64).collect();
            let lo = crate::automask::clip_level(&doubles, 0.345_f32 as f64)? as f32;
            v.sort_by(f32::total_cmp);
            let fi = 0.966_f32 * v.len() as f32;
            let i = fi as usize;
            let frac = fi - i as f32;
            // mri_quantile's interpolation expression promotes to double.
            let hi = if i >= v.len() - 1 {
                v[v.len() - 1]
            } else {
                ((1.0 - frac as f64) * v[i] as f64 + (frac * v[i + 1]) as f64) as f32
            };
            let hi = hi.min(4.321_f32 * lo);
            Ok((lo < hi).then_some((lo, hi)))
        };
        let clips = match (clip(source)?, clip(base)?) {
            (Some(a), Some(b)) => Some([a, b]),
            _ => None,
        };
        Ok(Self {
            clips,
            ..Self::default()
        })
    }
    /// Prepare equal-population boundaries (`set_2Dhist_xybin_eqhigh`).
    /// Falls back to equal-width bins when C cannot construct them (too few
    /// samples or constant data). Invalid non-increasing boundaries are rejected.
    pub fn equal_population(source: &[f32], base: &[f32], bins: usize) -> Result<Self> {
        validate_samples(source, base, None)?;
        if !(3..=255).contains(&bins) {
            return Err(invalid("histogram bins", "must be 3..=255"));
        }
        if source.len() < 9 * bins {
            return Ok(Self::default());
        }
        let edges = |values: &[f32]| -> Option<Vec<f32>> {
            let mut v: Vec<_> = values.iter().copied().filter(|x| *x < 1e10).collect();
            if v.len() < 7 * bins {
                return None;
            }
            v.sort_by(f32::total_cmp);
            let n = v.len();
            let lo = v[0];
            let hi = v[n - 1];
            if hi <= lo {
                return None;
            }
            let width = n / bins;
            let test = lo + (hi - lo) / (100.0 * bins as f32);
            let mut p = 1;
            while p < n && v[p] < test {
                p += 1;
            }
            if p == n {
                return None;
            }
            let bot = if p > width { p } else { 0 };
            let test = hi - (hi - lo) / (100.0 * bins as f32);
            p = n - 2;
            while p > 0 && v[p] > test {
                p -= 1;
            }
            if p <= bot {
                return None;
            }
            let top = if n - 1 - p > width { p } else { n - 1 };
            let mut out = vec![0.0; bins + 1];
            out[0] = lo;
            out[bins] = hi;
            let start = if bot > 0 {
                out[1] = 0.999999 * v[bot] + 0.000001 * lo;
                2
            } else {
                1
            };
            let end = if top < n - 1 {
                out[bins - 1] = 0.999999 * v[top] + 0.000001 * hi;
                bins - 2
            } else {
                bins - 1
            };
            let frac = (top - bot) as f32 / (end as f32 - start as f32 + 2.0);
            for (p, e) in out.iter_mut().enumerate().take(end + 1).skip(start) {
                let fi = bot as f32 + frac * (p - start + 1) as f32;
                let i = fi as usize;
                let f = fi - i as f32;
                *e = (1.0 - f) * v[i] + f * v[i + 1];
            }
            Some(out)
        };
        let boundaries = match (edges(source), edges(base)) {
            (Some(a), Some(b)) => Some([a, b]),
            _ => None,
        };
        let o = Self {
            boundaries,
            ..Self::default()
        };
        o.validate()?;
        Ok(o)
    }
    fn validate(&self) -> Result<()> {
        if self.bins.is_some_and(|n| !(3..=255).contains(&n))
            || !self.power.is_finite()
            || self.power <= 0.0
            || self.power >= 1.0
        {
            return Err(invalid(
                "histogram",
                "requires bins 3..=255 and power in (0,1)",
            ));
        }
        for pairs in [&self.ranges, &self.clips].into_iter().flatten() {
            if pairs
                .iter()
                .any(|(a, b)| !a.is_finite() || !b.is_finite() || a >= b || !(b - a).is_finite())
            {
                return Err(invalid(
                    "histogram range",
                    "requires finite increasing endpoints and finite width",
                ));
            }
        }
        if let Some(edges) = &self.boundaries {
            if edges[0].len() != edges[1].len()
                || !(4..=256).contains(&edges[0].len())
                || edges.iter().any(|e| {
                    e.iter().any(|v| !v.is_finite())
                        || e.windows(2)
                            .any(|w| w[0] >= w[1] || !(w[1] - w[0]).is_finite())
                })
            {
                return Err(invalid("histogram boundaries", "requires two equally sized, finite, strictly increasing arrays of length 4..=256"));
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Statistics {
    pub hel: f32,
    pub mi: f32,
    pub standalone_mi: f32,
    pub nmi: f32,
    pub crm: f32,
    pub cra: f32,
    pub cru: f32,
}

// Preserve C's if/else-if scan, including its behavior on monotonically
// increasing data. Registration callers normally supply fixed explicit ranges.
fn auto_range(x: &[f32], y: &[f32]) -> (f32, f32) {
    let (mut lo, mut hi) = (1e10_f32, -1e10_f32);
    for (&v, &w) in x.iter().zip(y) {
        if v < 1e10 && w < 1e10 {
            if v > hi {
                hi = v;
            } else if v < lo {
                lo = v;
            }
        }
    }
    (lo, hi)
}

pub(super) fn statistics(
    x: &[f32],
    y: &[f32],
    weights: Option<&[f32]>,
    options: &HistogramOptions,
) -> Result<Statistics> {
    options.validate()?;
    if x.len() <= 9 {
        return Ok(Statistics::default());
    }
    let ranges = if let Some(e) = &options.boundaries {
        [
            (e[0][0], *e[0].last().unwrap()),
            (e[1][0], *e[1].last().unwrap()),
        ]
    } else {
        options
            .ranges
            .unwrap_or_else(|| [auto_range(x, y), auto_range(y, x)])
    };
    if ranges.iter().any(|(a, b)| a >= b) {
        return Ok(Statistics::default());
    }
    if ranges.iter().any(|(a, b)| !(b - a).is_finite()) {
        return Err(invalid("histogram range", "overflow; rescale samples"));
    }
    let bins = options.boundaries.as_ref().map_or_else(
        || {
            options
                .bins
                .unwrap_or_else(|| ((x.len() as f64).powf(options.power) as usize).clamp(3, 255))
        },
        |e| e[0].len() - 1,
    );
    let size = bins + 1;
    let mut xc = vec![0.0_f32; size];
    let mut yc = xc.clone();
    let mut joint = vec![0.0_f32; size * size];
    let clips = options
        .clips
        .filter(|c| (0..2).all(|i| ranges[i].0 < c[i].0 && c[i].1 < ranges[i].1));
    let bin = |v: f32, axis: usize| -> (usize, f32) {
        if let Some(e) = &options.boundaries {
            let e = &e[axis];
            let mut i = 0;
            while i + 1 < bins && v > e[i + 1] {
                i += 1;
            }
            (i, (1.0 / (e[i + 1] - e[i])) * (v - e[i]))
        } else if let Some(c) = clips {
            if v < c[axis].0 {
                (0, 0.0)
            } else if v > c[axis].1 {
                (bins - 1, 1.0)
            } else {
                let p =
                    1.0 + (v - c[axis].0) * ((bins as f32 - 2.000001) / (c[axis].1 - c[axis].0));
                (p as usize, p - p.trunc())
            }
        } else {
            let p = (v - ranges[axis].0) * ((bins - 1) as f32 / (ranges[axis].1 - ranges[axis].0));
            (p as usize, p - p.trunc())
        }
    };
    let mut total = 0.0_f32;
    for i in 0..x.len() {
        let w = weights.map_or(1.0, |w| w[i]);
        if w <= 0.0
            || x[i] < ranges[0].0
            || x[i] > ranges[0].1
            || y[i] < ranges[1].0
            || y[i] > ranges[1].1
        {
            continue;
        }
        let (j, a) = bin(x[i], 0);
        let (k, b) = bin(y[i], 1);
        if j >= bins || k >= bins || !a.is_finite() || !b.is_finite() {
            return Err(invalid("histogram bin", "overflow; rescale ranges"));
        }
        let a1 = 1.0 - a;
        let b1 = 1.0 - b;
        total += w;
        xc[j] += a1 * w;
        xc[j + 1] += a * w;
        yc[k] += b1 * w;
        yc[k + 1] += b * w;
        joint[j + k * size] += a1 * (b1 * w);
        joint[j + 1 + k * size] += a * (b1 * w);
        joint[j + (k + 1) * size] += a1 * (b * w);
        joint[j + 1 + (k + 1) * size] += a * (b * w);
    }
    if total <= 0.0 {
        return Ok(Statistics::default());
    }
    if !total.is_finite() {
        return Err(invalid("histogram weights", "sum overflowed"));
    }
    let scale = 1.0 / total;
    for v in xc.iter_mut().chain(&mut yc).chain(&mut joint) {
        *v *= scale;
    }
    let entropy = |p: f32| if p <= 0.0 { 0.0 } else { p * p.ln() };
    let (mut marginal, mut joint_entropy, mut affinity) = (0.0_f32, 0.0_f32, 0.0_f32);
    for i in 0..size {
        marginal += entropy(xc[i]) + entropy(yc[i]);
        for j in 0..size {
            let p = joint[i + j * size];
            joint_entropy += entropy(p);
            affinity += (p * xc[i] * yc[j]).sqrt();
        }
    }
    // Conditional moments use bin indexes, including the zero-bin mass in the
    // marginals. This is not regression on the original intensities.
    let ratio = |transpose: bool| -> f32 {
        let (conditioning, response) = if transpose { (&yc, &xc) } else { (&xc, &yc) };
        let mut conditional = 0.0_f32;
        for (i, &mass) in conditioning.iter().enumerate() {
            if mass > 0.0 {
                let (mut m, mut v) = (0.0_f32, 0.0_f32);
                for j in 1..size {
                    let p = if transpose {
                        joint[j + i * size]
                    } else {
                        joint[i + j * size]
                    };
                    let t = j as f32 * p;
                    m += t;
                    v += j as f32 * t;
                }
                conditional += v - m * m / mass;
            }
        }
        let (mut m, mut v) = (0.0_f32, 0.0_f32);
        for (j, &p) in response.iter().enumerate().skip(1) {
            let t = j as f32 * p;
            m += t;
            v += j as f32 * t;
        }
        let variance = v - m * m;
        if variance > 0.0 {
            conditional / variance
        } else {
            1.0
        }
    };
    let yr = ratio(false);
    let xr = ratio(true);
    // Preserve the decimal literal used by THD_mutual_info_scl, not LOG2_E.
    #[allow(clippy::approx_constant)]
    const AFNI_BITS: f32 = 1.4427;
    Ok(Statistics {
        hel: 1.0 - affinity,
        mi: joint_entropy - marginal,
        standalone_mi: AFNI_BITS * joint_entropy,
        nmi: if marginal != 0.0 {
            joint_entropy / marginal
        } else {
            0.0
        },
        crm: 1.0 - xr * yr,
        cra: 1.0 - 0.5 * (xr + yr),
        cru: 1.0 - yr,
    })
}
