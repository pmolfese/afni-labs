//! Multiscale Hermite patches and a batched, derivative-free trust-region fit.
//! Coordinates, displacements and derivatives are all in base voxel units.
use super::{invalid, map_ijk, GlobalFit, Pull, Qwarp, Registration, Result, VolumeSampler};

mod newuoa;
mod ordered;
pub use ordered::{LocalPatch, LocalSolution};

type V = [f32; 3];
type Mat = [V; 3]; // columns
const ID: Mat = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
fn mul(m: Mat, v: V) -> V {
    std::array::from_fn(|i| m[0][i] * v[0] + m[1][i] * v[1] + m[2][i] * v[2])
}
fn add(x: V, y: V) -> V {
    std::array::from_fn(|i| x[i] + y[i])
}

/// Compact basis sets in the order used for the initial alignment.
/// The lite sets omit products with total index above one or two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    /// Compact sinc translation, three parameters.
    Sinc,
    /// Cubic terms up to total index one, twelve parameters.
    CubicLite,
    /// All eight cubic products per component.
    Cubic,
    /// Quintic terms up to total index two, thirty parameters.
    QuinticLite,
    /// All 27 quintic products per component.
    Quintic,
}
use Basis::*;

impl Basis {
    /// Number of coefficients per displacement component.
    pub fn terms(self) -> usize {
        match self {
            Sinc => 1,
            CubicLite => 4,
            Cubic => 8,
            QuinticLite => 10,
            Quintic => 27,
        }
    }
    fn bound(self) -> f32 {
        match self {
            Sinc => 0.1666,
            CubicLite => 0.0421,
            Cubic => 0.028,
            QuinticLite => 0.0267,
            Quintic => 0.0099,
        }
    }
    // HCwarp_eval_basis, HQwarp_eval_basis and HSCwarp_eval_basis,
    // paired with their analytic derivatives in normalized coordinates.
    fn axis(self, t: f32) -> [V; 2] {
        let a = t.abs();
        if a >= 1. {
            return [[0.; 3]; 2];
        }
        let u = 1. - a;
        let b = u * u;
        let sign = t.signum();
        match self {
            Sinc => {
                fn sinc(x: f32) -> (f32, f32) {
                    if x < 0.001 {
                        return (1. - 1.644934 * x * x, -3.289868 * x);
                    }
                    let z = std::f32::consts::PI * x;
                    let f = z.sin() / z;
                    (f, (z.cos() - f) / x)
                }
                let (f, df) = sinc(a);
                let (g, dg) = sinc(u);
                [
                    [0.5 * (1. + f - g), 0., 0.],
                    [if a == 0. { 0. } else { sign * 0.5 * (df + dg) }, 0., 0.],
                ]
            }
            CubicLite | Cubic => [
                [b * (1. + 2. * a), b * t * 6.75, 0.],
                [-6. * t * u, 6.75 * u * (1. - 3. * a), 0.],
            ],
            QuinticLite | Quintic => {
                let f = 1. + a * (3. + 6. * a * a);
                [
                    [
                        b * u * f,
                        b * u * t * (3. * a + 1.) * 5.0625,
                        b * u * a * a * 28.935,
                    ],
                    [
                        sign * b * (u * (3. + 18. * a * a) - 3. * f),
                        b * (u * (6. * a + 1.) - 3. * a * (3. * a + 1.)) * 5.0625,
                        b * t * (2. - 5. * a) * 28.935,
                    ],
                ]
            }
        }
    }
    /// Indices of the x, y, z functions in coefficient order.
    pub fn indices(self) -> impl Iterator<Item = [usize; 3]> {
        let n = match self {
            Sinc => 1,
            CubicLite | Cubic => 2,
            _ => 3,
        };
        (0..n * n * n)
            .map(move |i| [i / (n * n), i / n % n, i % n])
            .filter(move |t| {
                !matches!(self, CubicLite | QuinticLite) || t.iter().sum::<usize>() < n
            })
    }
    fn products(self, t: V, r: V) -> impl Iterator<Item = [f32; 4]> {
        let [x, y, z] = t.map(|v| self.axis(v));
        self.indices().map(move |[i, j, k]| {
            [
                x[0][i] * y[0][j] * z[0][k],
                x[1][i] * y[0][j] * z[0][k] / r[0],
                x[0][i] * y[1][j] * z[0][k] / r[1],
                x[0][i] * y[0][j] * z[1][k] / r[2],
            ]
        })
    }
}

/// The fourth-power bulk and shear excesses of IW3D_load_energy.
/// Supply columns of the nonlinear pull Jacobian, including identity.
pub fn strain_energy([x, y, z]: Mat) -> f32 {
    let det = x[0] * (y[1] * z[2] - y[2] * z[1])
        + y[0] * (z[1] * x[2] - z[2] * x[1])
        + z[0] * (x[1] * y[2] - x[2] * y[1]);
    let v = det.clamp(0.1, 10.);
    let strain = [x, y, z].iter().flatten().map(|a| a * a).sum::<f32>()
        + 2. * ((y[2] - z[1]).powi(2) + (x[2] - z[0]).powi(2) + (x[1] - y[0]).powi(2));
    if v > 0.5 && v < 2. && strain.powi(3) < 63. * v * v {
        return 0.;
    }
    let bulk = (0.333 * (v - 1. / v).powi(2) - 1.).max(0.);
    let shear = (strain / (v * v).cbrt() - 4.).max(0.);
    bulk.powi(4) + shear.powi(4)
}

/// AFNI hexahedron_energy from displacements at the eight voxel corners,
/// in x-fastest order. Duplicate upper-face corners at the edge of a patch.
pub fn hexahedron_energy(d: [V; 8]) -> f32 {
    strain_energy(std::array::from_fn(|axis| {
        let h = 1 << axis;
        std::array::from_fn(|j| ID[axis][j] + 0.5 * ((d[h][j] - d[0][j]) + (d[7][j] - d[7 - h][j])))
    }))
}

fn penalty(level: usize) -> f32 {
    if level < 3 {
        return 0.;
    }
    0.033333 * (level as f32).powf(0.333).min(3.21) * if level == 3 { 0.5 } else { 1. }
}

/// One nonoverlapping set of compact patches. Displacements use consecutive
/// xyz triples for each tensor term, then the next patch in x-fastest order.
#[derive(Debug, Clone)]
pub struct HermiteGrid {
    /// Tensor product family.
    pub basis: Basis,
    /// Half-widths in voxels. Global axes can have different lengths.
    pub radii: V,
    /// Level zero has one rectangular support and normalized parameters.
    pub global: bool,
    /// Center of the first patch in base IJK.
    pub origin: V,
    /// Patch counts per axis.
    pub shape: [usize; 3],
    /// Level-dependent strain multiplier.
    pub penalty: f32,
}

impl HermiteGrid {
    /// Convert whole-image [wx, wx², wy, wy², wxy, w, strain] to the
    /// objective used for this grid.
    pub fn cost(&self, moments: [f64; 7]) -> f64 {
        objective(moments, self.penalty)
    }

    // IW3D_warpomatic switches to BALLOPT after cubic lite. On tiny
    // patches IW3D_improve_warp forces this earlier and leaves it on.
    fn ball(&self) -> bool {
        self.global
            && (matches!(self.basis, Cubic | QuinticLite | Quintic)
                || self.radii.iter().any(|&r| r < 7.5))
    }
    fn bound(&self) -> f32 {
        if !self.ball() {
            return self.basis.bound();
        }
        match self.basis {
            Sinc => 0.2345,
            CubicLite => 0.1141,
            Cubic => 0.0790,
            QuinticLite => 0.1111,
            Quintic => 0.0611,
        }
    }

    // In centered coordinates the SC_BALL map in powell_int.c:calfun_
    // is an inversion, not a projection onto the surface. SC_BOX reflects
    // overshoots. The search model stays in normalized parameter space.
    fn physical(&self, params: &[f32]) -> Vec<f32> {
        let bound = self.bound();
        let mut out = params.to_vec();
        for c in out.chunks_exact_mut(self.basis.terms() * 3) {
            if self.ball() {
                let norm2 = c.iter().map(|v| v * v).sum::<f32>();
                if norm2 > bound * bound {
                    for v in &mut *c {
                        *v *= bound * bound / norm2;
                    }
                }
            } else {
                for v in &mut *c {
                    if v.abs() > bound {
                        let x = 0.5 + *v / (2. * bound);
                        *v = ((x - 2. * ((x + 1.) * 0.5).floor()).abs() - 0.5) * (2. * bound);
                    }
                }
            }
            for (i, v) in c.iter_mut().enumerate() {
                *v *= self.radii[i % 3];
            }
        }
        out
    }

    fn valid(&self, c: &[f32]) -> bool {
        let bound = self.bound() + 1e-5;

        let mut u = c.iter().enumerate().map(|(i, v)| v / self.radii[i % 3]);
        if self.ball() {
            u.map(|v| v * v).sum::<f32>() <= bound * bound
        } else {
            u.all(|v| v.abs() <= bound)
        }
    }

    fn locate(&self, p: V) -> Option<(usize, V)> {
        let mut id = 0;
        let mut t = [0.; 3];
        for i in (0..3).rev() {
            let f = (p[i] - self.origin[i]) / self.radii[i];
            let cell = 0.5 * (f + 1.);
            if cell < 0. || cell >= self.shape[i] as f32 {
                return None;
            }
            id = id * self.shape[i] + cell as usize;
            t[i] = f - 2. * cell.floor();
        }
        Some((id, t))
    }
    fn evaluate(&self, coeff: &[f32], p: V) -> (V, Mat) {
        let Some((id, t)) = self.locate(p) else {
            return ([0.; 3], ID);
        };
        let width = 3 * self.basis.terms();
        let c = &coeff[id * width..(id + 1) * width];
        if c.iter().all(|v| *v == 0.) {
            return ([0.; 3], ID);
        }
        evaluate(c, self.basis.products(t, self.radii))
    }
}

fn evaluate(c: &[f32], products: impl Iterator<Item = [f32; 4]>) -> (V, Mat) {
    let mut d = [0.; 3];
    let mut j = ID;
    for (v, b) in c.chunks_exact(3).zip(products) {
        for i in 0..3 {
            d[i] += v[i] * b[0];
            for k in 0..3 {
                j[k][i] += v[i] * b[k + 1]
            }
        }
    }
    (d, j)
}

impl Qwarp {
    /// Dense residual displacements in base voxels after ordered refinement.
    pub fn residual_field(&self) -> Option<&[V]> {
        (!self.dense.is_empty()).then_some(&self.dense)
    }
    /// Accepted coefficients in fit order. Local updates interpolate the
    /// previous dense field, so use source_ijk for the actual composed map.
    pub fn hermite_passes(&self) -> impl Iterator<Item = (&HermiteGrid, &[f32])> {
        self.hermite.iter().map(|(g, c)| (g, c.as_slice()))
    }
    pub(super) fn residual(&self, mut p: V) -> (V, Mat) {
        if !self.dense.is_empty() {
            let (d, j) = ordered::sample(&self.dense, self.dims, p);
            return (add(p, d), j);
        }
        let mut j = ID;
        for (grid, c) in self.hermite.iter().rev() {
            let (delta, d) = grid.evaluate(c, p);
            p = add(p, delta);
            j = j.map(|v| mul(d, v));
        }
        (p, j)
    }
    pub(super) fn undo_hermite(&self, mut p: V) -> V {
        if !self.dense.is_empty() {
            return ordered::inverse(&self.dense, self.dims, p);
        }
        for (g, c) in &self.hermite {
            let target = p;
            for _ in 0..20 {
                let d = g.evaluate(c, p).0;
                let next = add(target, d.map(|v| -v));
                let done = (0..3).all(|i| (p[i] - next[i]).abs() < 1e-5);
                p = next;
                if done {
                    break;
                }
            }
        }
        p
    }
}

/// Sparse samples and shared tensor products for one phase of the search.
/// Each patch has the same sample offsets. Products are sample-major
/// [value, d/di, d/dj, d/dk] with coordinates measured in voxels.
#[derive(Debug)]
pub struct HermiteBatch<'a> {
    /// Geometry and basis for this phase.
    pub grid: &'a HermiteGrid,
    /// Centers of eligible patches in base IJK.
    pub centers: Vec<V>,
    /// Shared fit images, weights and clipping limits at all levels.
    pub global: Option<&'a GlobalFit>,
    /// Offsets from each center to integer voxels (may be half-integral).
    pub offsets: Vec<V>,
    /// Tensor values and their spatial derivatives, sample first.
    pub products: Vec<[f32; 4]>,
    /// Zero for the global fit, then one-based refinement levels.
    pub level: usize,
    context: Option<([f64; 7], f64)>,
}

fn objective([x, xx, y, yy, xy, w, e]: [f64; 7], penalty: f32) -> f64 {
    let denom = (w * xx - x * x).max(0.) * (w * yy - y * y).max(0.);
    let corr = if denom > 0. {
        ((w * xy - x * y) / denom.sqrt()).clamp(-0.9993293, 0.9993293)
    } else {
        0.
    };
    -corr.atanh() + f64::from(penalty) * e.max(0.).sqrt().sqrt()
}

/// Optimization strategy for the Hermite registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HermiteOptimizer {
    /// Batched diagonal approximation on all grids.
    #[default]
    Diagonal,
    /// Powell NEWUOA for every patch.
    Newuoa,
    /// NEWUOA at level zero and through the specified local level.
    Hybrid(usize),
}

impl HermiteOptimizer {
    /// Whether a given level uses the sequential interpolation model.
    pub fn uses_newuoa(self, level: usize) -> bool {
        match self {
            Self::Diagonal => false,
            Self::Newuoa => true,
            Self::Hybrid(last) => level <= last,
        }
    }
}

impl HermiteBatch<'_> {
    /// Choose the solver while retaining the statistics layout of `optimize`.
    pub fn optimize_with(
        &self,
        method: HermiteOptimizer,
        mut score: impl FnMut(usize, &[f32]) -> Result<Vec<[f32; 7]>>,
    ) -> Result<Vec<f32>> {
        if !method.uses_newuoa(self.level) {
            return self.optimize(score);
        }
        if self.centers.len() != 1 {
            return Err(invalid("NEWUOA requires a single ordered patch"));
        }
        let mut baseline = None;
        self.grid.newuoa(|c| {
            let count = c.len() / (self.grid.basis.terms() * 3);
            let values = score(count, c)?;
            if values.len() != count
                || values
                    .iter()
                    .any(|x| x[6] < 0. || x.iter().any(|v| !v.is_finite()))
            {
                return Err(invalid("invalid NEWUOA moments"));
            }
            let zero = *baseline.get_or_insert(values[0]);
            Ok(values
                .into_iter()
                .map(|v| {
                    let stats = if let Some((total, scale)) = self.context {
                        std::array::from_fn(|k| {
                            total[k] + scale * (f64::from(v[k]) - f64::from(zero[k]))
                        })
                    } else {
                        v.map(f64::from)
                    };
                    objective(stats, self.grid.penalty)
                })
                .collect())
        })
    }
}

impl HermiteBatch<'_> {
    /// Fit a diagonal quadratic to two probes per parameter. Score joint
    /// steps at three scales and keep the best measured improvement,
    /// including single probes. A failed model contracts the trust region.
    /// Callback layout is patch, trial, parameter (fastest). Return
    /// [wx, wx², wy, wy², wxy, w, strain] sums per patch and trial.
    pub fn optimize(
        &self,
        mut score: impl FnMut(usize, &[f32]) -> Result<Vec<[f32; 7]>>,
    ) -> Result<Vec<f32>> {
        let n = self.grid.basis.terms() * 3;
        let count = self.centers.len();
        let bound = self.grid.bound();
        let initial = 0.666 * bound;
        let mut radius = vec![initial; count];
        let mut current = vec![0.; count * n];
        let mut proposals = Vec::new();
        let mut baseline = Vec::new();
        let mut total = [0f64; 7];
        let mut initial_cost = 0.;
        let mut checked = |trials: usize, c: &[f32]| {
            let values = score(trials, &self.grid.physical(c))?;
            if values.len() != count * trials
                || !values
                    .iter()
                    .all(|v| v.iter().all(|x| x.is_finite()) && v[6] >= 0.)
            {
                return Err(invalid("invalid Hermite scores"));
            }
            // Increment the current whole-image statistics by the sampled
            // change inside this patch. Accepted updates are applied densely.
            if baseline.is_empty() {
                total = self
                    .context
                    .map_or_else(|| values[0].map(f64::from), |c| c.0);
                initial_cost = objective(total, self.grid.penalty);
                baseline = values.clone();
            }
            let scale = self.context.map_or(1., |c| c.1);
            let gain = if self.context.is_some() {
                (total[5] / (f64::from(baseline[0][5]) * scale).max(1.)).max(1.)
            } else {
                1.
            };
            Ok(values
                .into_iter()
                .enumerate()
                .map(|(i, v)| {
                    let old = baseline[i / trials];
                    let stats = std::array::from_fn(|k| {
                        total[k] + scale * (f64::from(v[k]) - f64::from(old[k]))
                    });
                    ((objective(stats, self.grid.penalty) - initial_cost) * gain) as f32
                })
                .collect::<Vec<_>>())
        };
        let mut best = checked(1, &current)?;
        // Stay within IW3D_improve_warp's budget of 8*N + 31 calls per patch.
        for _ in 0..(8 * n + 30) / (2 * n + 3) {
            let mut probes = Vec::with_capacity(count * n * 2 * n);
            for (p, x) in current.chunks_exact(n).enumerate() {
                for i in 0..n {
                    for h in [radius[p], -radius[p]] {
                        let start = probes.len();
                        probes.extend_from_slice(x);
                        probes[start + i] = x[i] + h;
                    }
                }
            }
            let values = checked(2 * n, &probes)?;
            proposals.clear();
            let mut step = vec![0.; n];
            for (p, x) in current.chunks_exact(n).enumerate() {
                for i in 0..n {
                    let t = 2 * (p * n + i);
                    let a = probes[t * n + i] - x[i];
                    let b = x[i] - probes[(t + 1) * n + i];
                    let plus = values[t] - best[p];
                    let minus = values[t + 1] - best[p];
                    let slope = if a > 1e-5 && b > 1e-5 {
                        let h = (plus / a + minus / b) / (a + b);
                        if h > 1e-7 {
                            (h * a - plus / a) / (2. * h)
                        } else if plus < minus {
                            a
                        } else {
                            -b
                        }
                    } else if plus.min(minus) >= 0. {
                        0.
                    } else if plus < minus {
                        a
                    } else {
                        -b
                    };
                    step[i] = slope.clamp(-b, a);
                }
                let norm = step.iter().map(|s| s * s).sum::<f32>().sqrt();
                let scale = (2. * radius[p] / norm.max(1e-8)).min(1.);
                for gain in [1., 0.5, 0.2] {
                    proposals.extend(x.iter().zip(&step).map(|(v, d)| v + gain * scale * d));
                }
            }
            let joint = checked(3, &proposals)?;
            for (p, x) in current.chunks_exact_mut(n).enumerate() {
                let old = best[p];
                for (width, candidates, scores) in
                    [(2 * n, &probes, &values), (3, &proposals, &joint)]
                {
                    for t in p * width..(p + 1) * width {
                        if scores[t] + 1e-6 < best[p] {
                            best[p] = scores[t];
                            x.copy_from_slice(&candidates[t * n..(t + 1) * n]);
                        }
                    }
                }
                radius[p] *= if best[p] < old { 0.75 } else { 0.35 };
            }
            if radius.iter().all(|&r| r < initial * 0.009) {
                break;
            }
        }
        Ok(self.grid.physical(&current))
    }
}

/// Select a full fit or stop after the five level-zero stages (AFNI -maxlev 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HermiteScope {
    /// Only the rectangular global patch.
    Global,
    /// Follow the global fit with multiscale local refinement.
    Full,
}

fn schedule(lower: [usize; 3], widths: [usize; 3]) -> Vec<HermiteGrid> {
    let mut grids = vec![];

    for basis in [Sinc, CubicLite, Cubic, QuinticLite, Quintic] {
        grids.push(HermiteGrid {
            basis,
            origin: std::array::from_fn(|k| lower[k] as f32 + 0.5 * (widths[k] - 1) as f32),
            radii: widths.map(|w| w as f32 * 0.5),
            global: true,
            shape: [1; 3],
            penalty: 0.,
        });
    }

    grids
}

// Stratify inside each axis independently. Discard zero-weight sites
// before constructing the (potentially large) quintic product array.
fn global_samples(fit: &GlobalFit, dims: [usize; 3], center: V) -> Vec<V> {
    let n = fit.widths.map(|w| w.min(48));
    (0..n.iter().product())
        .filter_map(|i| {
            let cell = [i % n[0], i / n[0] % n[1], i / (n[0] * n[1])];
            let p = std::array::from_fn(|a| {
                (fit.lower[a] + (2 * cell[a] + 1) * fit.widths[a] / (2 * n[a])) as f32
            });
            (fit.weights[index(dims, p)?] > 0.).then(|| std::array::from_fn(|k| p[k] - center[k]))
        })
        .collect()
}

fn index(dims: [usize; 3], p: V) -> Option<usize> {
    if (0..3).any(|i| p[i] < 0. || p[i] >= dims[i] as f32) {
        return None;
    }
    let [x, y, z] = p.map(|x| x as usize);
    Some(x + dims[0] * (y + dims[1] * z))
}

/// Legacy point-sampled 2.345 voxel FWHM blur approximation.
/// The Hermite solver uses voxel-integrated taps from GlobalFit instead.
/// Entry zero multiplies the center, followed by symmetric pairs.
pub fn fit_kernel() -> [f32; 5] {
    let sigma = 2.345 / (8. * std::f32::consts::LN_2).sqrt();
    let k = std::array::from_fn(|i| (-0.5 * (i as f32 / sigma).powi(2)).exp());
    let sum = 1. + 2. * k[1..].iter().sum::<f32>();
    k.map(|v| v / sum)
}

// INCOR_addto_pearclp discounts one clipped margin by 1/2 and both by 1/3.
fn clipped(a: f32, b: f32, w: f64, clips: [[f32; 4]; 2]) -> (f32, f32, f64) {
    let mut divisor = 1.;
    let [a, b] = std::array::from_fn(|i| {
        let v = [a, b][i];
        let [lo, hi, low, high] = clips[i];
        let y = if v <= lo {
            divisor += 1.;
            low
        } else if v >= hi {
            divisor += 1.;
            high
        } else {
            v
        };
        y - 0.5 * (lo + hi)
    });
    (a, b, w / divisor)
}

impl Registration<'_> {
    /// Run the Hermite search with a caller-supplied batched patch solver.
    pub fn qwarp_hermite_with(
        &self,
        affine: Pull,
        solve: impl FnMut(&Qwarp, &HermiteBatch<'_>) -> Result<Vec<f32>>,
    ) -> Result<Qwarp> {
        self.qwarp_hermite_scoped_with(affine, HermiteScope::Full, solve)
    }

    /// Run a scoped search. The solver returns voxel-unit coefficients.
    /// All levels share the same weights and clipping data. After level
    /// zero the callback sees one box at a time in overlap order.
    pub fn qwarp_hermite_scoped_with(
        &self,
        affine: Pull,
        scope: HermiteScope,
        mut solve: impl FnMut(&Qwarp, &HermiteBatch<'_>) -> Result<Vec<f32>>,
    ) -> Result<Qwarp> {
        let (mut warp, fit) = self.fit_global(affine, &mut solve)?;
        if scope == HermiteScope::Full {
            let patches = ordered::plan(&fit, warp.dims);
            if !patches.is_empty() {
                ordered::cpu_local(self, &mut warp, &fit, &patches, solve)?;
            }
        }
        Ok(warp)
    }

    fn fit_global(
        &self,
        affine: Pull,
        mut solve: impl FnMut(&Qwarp, &HermiteBatch<'_>) -> Result<Vec<f32>>,
    ) -> Result<(Qwarp, GlobalFit)> {
        let mut warp = self.initial_warp(affine)?;
        let fit = GlobalFit::new(self, affine)?;
        let schedule = schedule(fit.lower, fit.widths);
        let offsets = global_samples(&fit, warp.dims, schedule[0].origin);
        if offsets.is_empty() {
            return Err(invalid("no weighted global samples"));
        }
        for grid in schedule {
            let products = offsets
                .iter()
                .flat_map(|v| {
                    grid.basis
                        .products(std::array::from_fn(|k| v[k] / grid.radii[k]), grid.radii)
                })
                .collect();
            let batch = HermiteBatch {
                grid: &grid,
                global: Some(&fit),
                centers: vec![grid.origin],
                offsets: offsets.clone(),
                products,
                level: 0,
                context: None,
            };
            let c = solve(&warp, &batch)?;
            if c.len() != grid.basis.terms() * 3 || !grid.valid(&c) {
                return Err(invalid("invalid Hermite coefficients"));
            }
            if c.iter().any(|&v| v != 0.) {
                warp.hermite.push((grid, c));
            }
        }
        Ok((warp, fit))
    }

    /// Backend hook for a device that can execute a complete ordered
    /// local sweep without returning to the host between patches.
    pub fn qwarp_hermite_backend(
        &self,
        affine: Pull,
        scope: HermiteScope,
        global: impl FnMut(&Qwarp, &HermiteBatch<'_>) -> Result<Vec<f32>>,
        local: impl FnOnce(&Qwarp, &GlobalFit, &[LocalPatch]) -> Result<LocalSolution>,
    ) -> Result<Qwarp> {
        self.qwarp_hermite_split(affine, scope, global, local, |_| false)
    }

    /// Run a device prefix, then switch once to CPU NEWUOA at the first
    /// selected patch. The CPU resumes from the composed device field,
    /// rebuilding whole-image statistics before processing the tail.
    pub fn qwarp_hermite_split(
        &self,
        affine: Pull,
        scope: HermiteScope,
        global: impl FnMut(&Qwarp, &HermiteBatch<'_>) -> Result<Vec<f32>>,
        local: impl FnOnce(&Qwarp, &GlobalFit, &[LocalPatch]) -> Result<LocalSolution>,
        cpu_tail: impl Fn(LocalPatch) -> bool,
    ) -> Result<Qwarp> {
        let (mut warp, fit) = self.fit_global(affine, global)?;
        if scope == HermiteScope::Full {
            let patches = ordered::plan(&fit, warp.dims);
            let split = patches
                .iter()
                .position(|p| cpu_tail(*p))
                .unwrap_or(patches.len());
            let (patches, tail) = patches.split_at(split);
            if !patches.is_empty() {
                Self::solve_local(&mut warp, &fit, patches, local)?;
            }
            if !tail.is_empty() {
                ordered::cpu_local(self, &mut warp, &fit, tail, |warp, batch| {
                    self.cpu_batch(warp, batch, HermiteOptimizer::Newuoa)
                })?;
            }
        }
        Ok(warp)
    }

    /// Continue a fit from a completed level. The x-fastest xyz triples
    /// are residual pull displacements in base voxels, before the affine.
    /// Rebuild the original schedule before skipping completed levels so
    /// sweep direction, terminal boxes and strain scaling do not change.
    pub fn qwarp_hermite_resume_with(
        &self,
        affine: Pull,
        completed: usize,
        field: Vec<V>,
        local: impl FnOnce(&Qwarp, &GlobalFit, &[LocalPatch]) -> Result<LocalSolution>,
    ) -> Result<Qwarp> {
        let mut warp = self.dense_warp(affine, field)?;
        let fit = GlobalFit::new(self, affine)?;
        let patches = ordered::plan(&fit, warp.dims);
        let next = patches.partition_point(|p| p.level <= completed);
        if next == patches.len() {
            return Err(invalid(
                "no remaining local patches after the supplied level",
            ));
        }
        Self::solve_local(&mut warp, &fit, &patches[next..], local)?;
        Ok(warp)
    }

    fn solve_local(
        warp: &mut Qwarp,
        fit: &GlobalFit,
        patches: &[LocalPatch],
        local: impl FnOnce(&Qwarp, &GlobalFit, &[LocalPatch]) -> Result<LocalSolution>,
    ) -> Result<()> {
        let solution = local(warp, fit, patches)?;
        if solution.coefficients.len() != patches.len()
            || solution.field.len() != fit.weights.len()
            || solution.field.iter().flatten().any(|v| !v.is_finite())
        {
            return Err(invalid("invalid dense local solution"));
        }
        for (p, c) in patches.iter().zip(solution.coefficients) {
            let grid = p.grid();
            if !grid.valid(&c) {
                return Err(invalid("invalid local coefficients"));
            }
            if c.iter().any(|&v| v != 0.) {
                warp.hermite.push((grid, c.to_vec()));
            }
        }
        warp.dense = solution.field;
        Ok(())
    }

    /// CPU reference. Cache each site's prior pull and Jacobian. During a
    /// trial use the first-order change of that pull. Compose accepted local
    /// increments densely before the next patch.
    pub fn qwarp_hermite(&self, affine: Pull) -> Result<Qwarp> {
        self.qwarp_hermite_scoped(affine, HermiteScope::Full)
    }

    /// CPU search with an optional stop after the global stages.
    pub fn qwarp_hermite_scoped(&self, affine: Pull, scope: HermiteScope) -> Result<Qwarp> {
        self.qwarp_hermite_optimized(affine, scope, HermiteOptimizer::default())
    }
    /// Select an optimizer for the CPU fit.
    pub fn qwarp_hermite_optimized(
        &self,
        affine: Pull,
        scope: HermiteScope,
        method: HermiteOptimizer,
    ) -> Result<Qwarp> {
        self.qwarp_hermite_scoped_with(affine, scope, |warp, batch| {
            self.cpu_batch(warp, batch, method)
        })
    }

    fn cpu_batch(
        &self,
        warp: &Qwarp,
        batch: &HermiteBatch<'_>,
        method: HermiteOptimizer,
    ) -> Result<Vec<f32>> {
        let affine = warp.affine;
        let fit = batch.global.unwrap();
        let [base, source] = &fit.images;
        let sampler = VolumeSampler::new(self.source.dimensions(), source)?;
        let clips = fit.clips;
        let sites: Vec<Vec<_>> = batch
            .centers
            .iter()
            .map(|&center| {
                batch
                    .offsets
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &offset)| {
                        let p = add(center, offset);
                        let voxel = index(warp.dims, p)?;
                        let a = base[voxel];
                        let weight = f64::from(fit.weights[voxel]);
                        let (q, j) = ordered::site(warp, p, voxel);
                        Some((i, a, q, j, weight))
                    })
                    .collect()
            })
            .collect();
        let n = batch.grid.basis.terms();
        batch.optimize_with(method, |trials, coeff| {
            coeff
                .chunks_exact(3 * n)
                .enumerate()
                .map(|(id, c)| {
                    let mut moments = [0f64; 6];
                    let mut e = 0.;
                    for &(i, a, q, j, w) in &sites[id / trials] {
                        let (d, g) =
                            evaluate(c, batch.products[i * n..(i + 1) * n].iter().copied());
                        let b = sampler.trilinear(map_ijk(&affine, add(q, mul(j, d))))?;
                        if batch.grid.penalty > 0. {
                            e += strain_energy(g.map(|v| mul(j, v)))
                        }

                        let (a, b, w) = if let Some(clips) = clips {
                            clipped(a, b, w, clips)
                        } else {
                            (a, b, w)
                        };
                        for (m, v) in moments.iter_mut().zip([a, a * a, b, b * b, a * b, 1.]) {
                            *m += w * f64::from(v)
                        }
                    }
                    let [x, xx, y, yy, xy, w] = moments.map(|v| v as f32);
                    Ok([x, xx, y, yy, xy, w, e])
                })
                .collect()
        })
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
    fn afni_tensor_values_and_derivatives() {
        assert_eq!(Cubic.axis(0.5)[0], [0.5, 0.84375, 0.]);
        assert_eq!(Quintic.axis(0.5)[0], [0.40625, 0.791_015_6, 28.935 / 32.]);
        for (basis, n) in [
            (Sinc, 1),
            (CubicLite, 4),
            (Cubic, 8),
            (QuinticLite, 10),
            (Quintic, 27),
        ] {
            assert_eq!(basis.terms(), n);
            assert_eq!(basis.indices().count(), n);
            assert_eq!(basis.axis(-1.), [[0.; 3]; 2]);
            assert_eq!(basis.axis(1.), [[0.; 3]; 2]);
            for t in [-0.83, -0.21, 0.13, 0.72] {
                let [f, d] = basis.axis(t);
                assert_eq!(basis.axis(-t)[0], [f[0], -f[1], f[2]]);
                for (k, slope) in d.iter().enumerate() {
                    let fd = (basis.axis(t + 0.001)[0][k] - basis.axis(t - 0.001)[0][k]) / 0.002;
                    assert!(
                        (fd - slope).abs() < 0.0004,
                        "{basis:?} {t} {k} {fd} {slope}"
                    );
                }
            }
        }
    }

    #[test]
    fn opposite_edges_and_replicated_faces() {
        let shear = std::array::from_fn(|i| [((i >> 1) & 1) as f32, 0., 0.]);
        assert_eq!(hexahedron_energy(shear), 16.);
        // Only the far, opposite edge carries shear. Averaging halves it.
        let mut d = [[0.; 3]; 8];
        d[5][0] = -2.;
        assert_eq!(hexahedron_energy(d), 16.);
        let face = std::array::from_fn(|i| shear[i | 2]);
        assert_eq!(hexahedron_energy(face), 0.);
    }

    #[test]
    fn energy_and_schedule() {
        assert_eq!(strain_energy(ID), 0.);
        let mut shear = ID;
        shear[1][0] = 1.;
        assert_eq!(strain_energy(shear), 16.);
        let mut scale = ID;
        scale[0][0] = 2.;
        scale[1][1] = 2.;
        scale[2][2] = 2.;
        let bulk = (0.333f32 * (8f32 - 0.125).powi(2) - 1.).powi(4);
        assert!((strain_energy(scale) / bulk - 1.).abs() < 1e-5);
        assert_eq!(penalty(2), 0.);
        assert!(penalty(3) > 0. && penalty(4) > penalty(3));
        let taps = fit_kernel();
        assert!((taps[0] + 2. * taps[1..].iter().sum::<f32>() - 1.).abs() < 1e-6);
    }

    #[test]
    fn level_zero_rectangular_support_and_normalized_constraints() {
        let g = schedule([1; 3], [191, 227, 184]);
        assert_eq!(g.len(), 5);
        assert_eq!(g[0].origin, [96., 114., 92.5]);
        assert_eq!(g[0].radii, [95.5, 113.5, 92.]);
        assert!(g[0].locate([96., 114., 184.]).is_some());
        assert!(g[0].locate([96., 114., 185.]).is_none());
        for ((grid, ball), limit) in g
            .iter()
            .zip([false, false, true, true, true])
            .zip([0.1666, 0.0421, 0.0790, 0.1111, 0.0611])
        {
            assert_eq!(grid.ball(), ball);
            assert_eq!(grid.bound(), limit);
            let mut x = vec![0.; 3 * grid.basis.terms()];
            x[0] = 1.5 * limit;
            x[1] = 0.5 * limit;
            let p = grid.physical(&x);
            assert!(grid.valid(&p));
            let expected = if ball { [0.6, 0.2] } else { [0.5, 0.5] };
            for k in 0..2 {
                assert!((p[k] / grid.radii[k] / limit - expected[k]).abs() < 1e-6);
            }
            // Two individually valid coordinates can violate the joint ball.
            x[0] = limit * grid.radii[0];
            x[1] = limit * grid.radii[1];
            assert_eq!(grid.valid(&x), !ball);
        }
        let t = [0.1, -0.3, 0.75];
        let grid = &g[2];
        let c = grid.physical(&[0.005; 24]);
        let p = std::array::from_fn(|k| grid.origin[k] + t[k] * grid.radii[k]);
        let (_, jac) = grid.evaluate(&c, p);
        for k in 0..3 {
            let mut q = p;
            q[k] += 0.02;
            let hi = grid.evaluate(&c, q).0;
            q[k] -= 0.04;
            let lo = grid.evaluate(&c, q).0;
            for i in 0..3 {
                assert!(((hi[i] - lo[i]) / 0.04 + ID[k][i] - jac[k][i]).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn clipped_pearson_inclusive_tails() {
        let clips = [[2., 8., 1., 9.], [3., 7., 2., 8.]];
        assert_eq!(clipped(5., 6., 1., clips), (0., 1., 1.));
        assert_eq!(clipped(2., 6., 1., clips), (-4., 1., 0.5));
        assert_eq!(clipped(8., 3., 1., clips), (4., -3., 1. / 3.));
    }

    #[test]
    fn afni_global_fixture() -> Result<()> {
        // AFNI 26.3.16, OMP_NUM_THREADS=1, 3dQwarp -maxlev 0 -nopad
        // -wtprefix weights.nii on this integer phantom and its shifted copy.
        let dims = [41, 45, 38];
        let image = |delta: i32| -> Vec<f32> {
            (0..41 * 45 * 38)
                .map(|i| {
                    let (x, y, z) = (i % 41, i / 41 % 45, i / (41 * 45));
                    if i == 0 {
                        return 999.;
                    }
                    if (x, y, z) == (16, 15, 18) {
                        return 800.;
                    }
                    (110 - (x - 19 - delta).pow(2) - (y - 22i32).pow(2) / 2 - (z - 17i32).pow(2))
                        .max(0) as f32
                })
                .collect()
        };
        let (x, y) = (image(0), image(1));
        let identity = AffineTransform::identity(AfniDICOM);
        let grid = *identity.matrix();
        let pair = Registration {
            base: Frame::new(dims, &x, grid)?,
            source: Frame::new(dims, &y, grid)?,
        };
        let fit = GlobalFit::new(&pair, pair.pull(&identity)?)?;
        assert_eq!(fit.lower, [1; 3]);
        assert_eq!(fit.widths, [37, 43, 35]);
        assert_eq!(fit.weights.iter().filter(|&&w| w > 0.).count(), 18269);
        assert!(
            (fit.weights.iter().map(|&w| f64::from(w)).sum::<f64>() - 4610.1984133).abs() < 0.005
        );
        assert!((fit.weights[16 + 41 * (15 + 45 * 18)] - 0.6427116).abs() < 1e-6);
        let mut stats = [0.; 7];
        for (i, &weight) in fit.weights.iter().enumerate() {
            let (a, b, w) = clipped(
                fit.images[0][i],
                fit.images[1][i],
                weight.into(),
                fit.clips.unwrap(),
            );
            for (sum, v) in stats.iter_mut().zip([a, a * a, b, b * b, a * b, 1.]) {
                *sum += w * f64::from(v);
            }
        }
        let initial = objective(stats, 0.);
        assert!((initial + 2.02896).abs() < 1e-5, "{initial}");
        Ok(())
    }

    #[test]
    fn global_scope_uses_integer_voxels_and_handles_signed_data() -> Result<()> {
        let identity = AffineTransform::identity(AfniDICOM);
        let grid = *identity.matrix();
        let dims = [20, 22, 24];
        let image: Vec<_> = (0..20 * 22 * 24).map(|i| 1. + (i % 71) as f32).collect();
        let signed: Vec<_> = image.iter().map(|v| v - 36.).collect();
        let pair = Registration {
            base: Frame::new(dims, &image, grid)?,
            source: Frame::new(dims, &signed, grid)?,
        };
        let pull = pair.pull(&identity)?;
        let mut visited = Vec::new();
        let fit = pair.qwarp_hermite_scoped_with(pull, HermiteScope::Global, |_, batch| {
            let g = batch.global.unwrap();
            assert!(g.clips.is_none());
            assert_eq!(batch.centers, [[9.5, 10.5, 11.5]]);
            for &offset in &batch.offsets {
                let p = add(batch.centers[0], offset);
                assert!(p.iter().all(|v| v.fract() == 0.));
                assert!(g.weights[index(dims, p).unwrap()] > 0.);
            }
            visited.push(batch.grid.basis);
            Ok(vec![0.; batch.grid.basis.terms() * 3])
        })?;
        assert_eq!(visited, [Sinc, CubicLite, Cubic, QuinticLite, Quintic]);
        assert_eq!(fit.hermite_passes().count(), 0);
        Ok(())
    }

    #[test]
    fn joint_search_and_inverse() -> Result<()> {
        let identity = AffineTransform::identity(AfniDICOM);
        let grid = *identity.matrix();
        let dims = [19, 17, 16];
        let image = |offset: f32| -> Vec<f32> {
            (0..19 * 17 * 16)
                .map(|i| {
                    let [x, y, z] = [i % 19, i / 19 % 17, i / 323].map(|v| v as f32);
                    let r = (x - 8. - offset).powi(2) + (y - 8.).powi(2) + (z - 7.).powi(2);
                    (36. - r).max(0.)
                })
                .collect()
        };
        let x = image(0.);
        let y = image(1.);
        let pair = Registration {
            base: Frame::new(dims, &x, grid)?,
            source: Frame::new(dims, &y, grid)?,
        };
        let pull = pair.pull(&identity)?;
        let fit = pair.qwarp_hermite(pull)?;
        assert!(fit.hermite_passes().count() > 1);
        let mse = |v: &[f32]| v.iter().zip(&x).map(|(a, b)| (a - b).powi(2)).sum::<f32>();
        assert!(mse(&pair.deform(&fit)?.image) < 0.2 * mse(&y));
        for p in [
            [8., 8., 7.],
            [0., 0., 0.],
            [12.1, 9.5, 10.3],
            [18., 16., 15.],
        ] {
            let back = fit.base_ijk(fit.source_ijk(p));
            assert!(p.iter().zip(back).all(|(v, b)| (v - b).abs() < 0.0003));
        }
        assert!(pair
            .qwarp_hermite_with(pull, |_, b| b.optimize(|_, _| Ok(vec![])))
            .is_err());
        Ok(())
    }
}
