//! Same-contrast registration. Like 3dAllineate, the estimated transform pulls
//! from base DICOM millimeters to source DICOM millimeters. Use its inverse
//! to carry source points to the base. The optimizer is independent of AFNI.
use crate::{
    affine::{AffineMatrix, AffineTransform, CoordinateConvention::AfniDICOM},
    sampling::VolumeSampler,
    Error, Result,
};

/// A base-IJK to source-IJK pull map, three rows including translations.
pub type Pull = [[f32; 4]; 3];

/// Degrees of freedom follow 3dAllineate's nested transformation families.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    /// Three translations in DICOM mm.
    Translation,
    /// Add three rotations about the base center of mass.
    Rigid,
    /// Add independent scales.
    ShiftRotateScale,
    /// Add three shears, for twelve parameters.
    Affine,
}

/// A validated, x-fastest scalar frame with an IJK to DICOM grid.
#[derive(Debug, Clone)]
pub struct Frame<'a> {
    dims: [usize; 3],
    values: &'a [f32],
    grid: AffineTransform,
    center: [f64; 3],
}

fn invalid(reason: &str) -> Error {
    Error::InvalidParameter {
        name: "registration".into(),
        reason: reason.into(),
    }
}

impl<'a> Frame<'a> {
    /// Supply millimeter geometry, including any obliquity. Requires finite,
    /// nonconstant intensities and a nonsingular grid.
    pub fn new(dims: [usize; 3], values: &'a [f32], ijk_to_dicom: AffineMatrix) -> Result<Self> {
        VolumeSampler::new(dims, values)?;
        let grid = AffineTransform::new(ijk_to_dicom, AfniDICOM)?;
        let [nx, ny, _] = dims;
        let mut moment = [0.; 3];
        let mut mass = 0.;
        let mut varying = false;
        for (k, plane) in values.chunks_exact(nx * ny).enumerate() {
            let mut plane_mass = 0.;
            for (j, row) in plane.chunks_exact(nx).enumerate() {
                let mut row_mass = 0.;
                for (i, &v) in row.iter().enumerate() {
                    varying |= v != values[0];
                    let a = f64::from(v.abs());
                    row_mass += a;
                    moment[0] += a * i as f64;
                }
                plane_mass += row_mass;
                moment[1] += row_mass * j as f64;
            }
            mass += plane_mass;
            moment[2] += plane_mass * k as f64;
        }
        if !mass.is_finite() || !varying {
            return Err(invalid("need finite, nonconstant intensities"));
        }
        let center = grid.apply_point(moment.map(|m| m / mass))?;
        Ok(Self {
            dims,
            values,
            grid,
            center,
        })
    }
    /// Frame dimensions in IJK order.
    pub fn dimensions(&self) -> [usize; 3] {
        self.dims
    }
    /// Borrow the original voxel intensities.
    pub fn values(&self) -> &'a [f32] {
        self.values
    }
    /// IJK to DICOM millimeters.
    pub fn grid(&self) -> &AffineTransform {
        &self.grid
    }
}

/// The same pair is held for the entire fit, so accelerators can upload once.
#[derive(Debug, Clone)]
pub struct Registration<'a> {
    /// Fixed reference volume.
    pub base: Frame<'a>,
    /// Moving volume sampled by the pull.
    pub source: Frame<'a>,
}

/// Search diagnostics. Both costs use the same final sampling lattice.
#[derive(Debug, Clone)]
pub struct Fit {
    /// Pull in DICOM millimeters, suitable for an AFNI aff12 file.
    pub base_to_source: AffineTransform,
    /// Identity cost at the final stride.
    pub initial_cost: f64,
    /// Selected cost at the final stride.
    pub cost: f64,
    /// Total transforms scored, including reseeding across lattices.
    pub evaluations: usize,
    /// Final sampling step along each voxel axis.
    pub stride: usize,
}

/// Apply a pull to a fractional voxel coordinate.
pub fn map_ijk(m: &Pull, [x, y, z]: [f32; 3]) -> [f32; 3] {
    m.map(|a| a[0] * x + a[1] * y + a[2] * z + a[3])
}

/// Sufficient statistics for 1 - |Pearson| (AFNI ls). Accumulate in
/// double precision on CPU, with tree reductions on parallel hardware.
#[derive(Clone, Copy, Debug, Default)]
pub struct Moments {
    /// Sum of sampled values.
    pub sum: f64,
    /// Sum of squared values.
    pub square: f64,
}
impl Moments {
    /// Accumulate one observation.
    pub fn add(&mut self, v: f64) {
        self.sum += v;
        self.square += v * v;
    }
    /// Return the ls cost given matched cross-products and sample count.
    pub fn cost(self, other: Self, cross: f64, n: usize) -> f64 {
        let n = n as f64;
        let xx = n * self.square - self.sum * self.sum;
        let yy = n * other.square - other.sum * other.sum;
        if xx <= 0. || yy <= 0. {
            return 1.;
        }
        let r = (n * cross - self.sum * other.sum) / (xx.sqrt() * yy.sqrt());
        1. - r.abs().min(1.)
    }
}

impl Registration<'_> {
    /// Convert the world transform once in f64 before passing a batch to the scorer.
    pub fn pull(&self, world: &AffineTransform) -> Result<Pull> {
        let m = self
            .base
            .grid
            .then(world)?
            .then(&self.source.grid.inverse()?)?;
        Ok(std::array::from_fn(|i| m.matrix()[i].map(|v| v as f32)))
    }

    /// Linear interpolation on the entire base grid with AFNI's edge margin.
    pub fn resample(&self, pull: &Pull) -> Result<Vec<f32>> {
        let s = VolumeSampler::new(self.source.dims, self.source.values)?;
        let [nx, ny, nz] = self.base.dims;
        let mut out = Vec::with_capacity(self.base.values.len());
        for k in 0..nz {
            for j in 0..ny {
                for i in 0..nx {
                    out.push(s.trilinear(map_ijk(pull, [i as f32, j as f32, k as f32]))?);
                }
            }
        }
        Ok(out)
    }

    /// Score the lattice starting at (0,0,0), including zero background.
    pub fn score(&self, pulls: &[Pull], stride: usize) -> Result<Vec<f64>> {
        if stride == 0 {
            return Err(invalid("zero sampling stride"));
        }
        let s = VolumeSampler::new(self.source.dims, self.source.values)?;
        let [nx, ny, nz] = self.base.dims;
        pulls
            .iter()
            .map(|m| {
                let (mut x, mut y) = (Moments::default(), Moments::default());
                let (mut cross, mut count) = (0., 0);
                for k in (0..nz).step_by(stride) {
                    for j in (0..ny).step_by(stride) {
                        for i in (0..nx).step_by(stride) {
                            let a = self.base.values[i + nx * (j + ny * k)] as f64;
                            let b = s.trilinear(map_ijk(m, [i as f32, j as f32, k as f32]))? as f64;
                            x.add(a);
                            y.add(b);
                            cross += a * b;
                            count += 1;
                        }
                    }
                }
                Ok(x.cost(y, cross, count))
            })
            .collect()
    }

    /// Serial reference solver for the same grid, candidates and stopping rules.
    #[doc(alias = "3dAllineate")]
    pub fn allineate(&self, model: Model) -> Result<Fit> {
        self.allineate_with(model, |batch, stride| self.score(batch, stride))
    }

    /// Multiscale pattern search. Each callback returns one ls cost per pull.
    /// Candidate batches are independent. A bad batch must stop the fit.
    pub fn allineate_with(
        &self,
        model: Model,
        mut score: impl FnMut(&[Pull], usize) -> Result<Vec<f64>>,
    ) -> Result<Fit> {
        let axes = match model {
            Model::Translation => 3,
            Model::Rigid => 6,
            Model::ShiftRotateScale => 9,
            Model::Affine => 12,
        };
        let pivot = self.base.center;
        let mut calls = 0;
        let mut evaluate = |set: &[[f64; 12]], stride| -> Result<Vec<f64>> {
            let batch = set
                .iter()
                .map(|p| self.pull(&matrix(*p, pivot)?))
                .collect::<Result<Vec<_>>>()?;
            let costs = score(&batch, stride)?;
            if costs.len() != set.len()
                || !costs
                    .iter()
                    .all(|c| c.is_finite() && (0.0..=1.0).contains(c))
            {
                return Err(invalid("invalid batch of ls costs"));
            }
            calls += batch.len();
            Ok(costs)
        };
        let mut params = [0.; 12];
        let mut centered = params;
        for i in 0..3 {
            centered[i] = self.source.center[i] - pivot[i];
        }
        let edge = *self.base.dims.iter().min().unwrap();
        let stride_for = |divisor: usize| (edge / divisor).max(1usize);
        let fine = stride_for(60);
        let seed = evaluate(&[params, centered], fine)?;
        if seed[1] < seed[0] {
            params = centered;
        }
        // Scale radians and dimensionless strains by a brain-sized lever arm.
        let radius = (0..3)
            .map(|a| {
                let m = self.base.grid.matrix();
                self.base.dims[a] as f64
                    * (m[0][a].powi(2) + m[1][a].powi(2) + m[2][a].powi(2)).sqrt()
            })
            .fold(f64::INFINITY, f64::min)
            * 0.32;
        for (step, divisor) in [
            (8., 24),
            (4., 32),
            (2., 40),
            (1., 48),
            (0.5, 60),
            (0.25, 60),
            (0.125, 60),
        ] {
            let stride = stride_for(divisor);
            let mut extra = Vec::new();
            for _ in 0..12 {
                let mut set = vec![params];
                for axis in 0..axes {
                    let delta = if axis < 3 { step } else { step / radius };
                    for sign in [-1., 1.] {
                        let mut p = params;
                        p[axis] += sign * delta;
                        if axis >= 6 {
                            p[axis] = p[axis].clamp(-0.4, 0.4);
                        }
                        set.push(p);
                    }
                }
                set.append(&mut extra);
                let costs = evaluate(&set, stride)?;
                let winner = (0..set.len())
                    .min_by(|&a, &b| costs[a].total_cmp(&costs[b]))
                    .unwrap();
                if costs[winner] >= costs[0] - 1e-7 {
                    break;
                }
                // Also test a damped joint step on the next iteration, using
                // parabolic fits through the two axial neighbors and center.
                for factor in [0.5, 1.] {
                    let mut joint = params;
                    for i in 0..axes {
                        let (a, b) = (costs[1 + 2 * i], costs[2 + 2 * i]);
                        let d = ((a - b) * 0.5 / (a + b - 2. * costs[0]).max(1e-10)).clamp(-1., 1.);
                        let end = if d > 0. { 2 + 2 * i } else { 1 + 2 * i };
                        joint[i] += factor * d.abs() * (set[end][i] - params[i]);
                    }
                    extra.push(joint);
                }
                params = set[winner];
            }
        }
        let options = [[0.; 12], centered, params];
        let costs = evaluate(&options, fine)?;
        let best = (0..3)
            .min_by(|&a, &b| costs[a].total_cmp(&costs[b]))
            .unwrap();
        if costs[best] >= 1. - 1e-7 {
            return Err(invalid("no usable correlation on final grid"));
        }
        Ok(Fit {
            base_to_source: matrix(options[best], pivot)?,
            initial_cost: costs[0],
            cost: costs[best],
            evaluations: calls,
            stride: fine,
        })
    }
}

// Rz Ry Rx times an upper triangular scale/shear matrix. Positive scales
// exclude reflections even for differently oriented source and base arrays.
fn matrix(p: [f64; 12], pivot: [f64; 3]) -> Result<AffineTransform> {
    let (x, cx) = p[3].sin_cos();
    let (y, cy) = p[4].sin_cos();
    let (z, cz) = p[5].sin_cos();
    let rot = [
        [cz * cy, cz * y * x - z * cx, cz * y * cx + z * x],
        [z * cy, z * y * x + cz * cx, z * y * cx - cz * x],
        [-y, cy * x, cy * cx],
    ];
    let mut rows = [0.; 12];
    for (i, [a, b, c]) in rot.into_iter().enumerate() {
        let row = &mut rows[4 * i..4 * i + 4];
        row[0] = a * p[6].exp();
        row[1] = b * p[7].exp() + a * p[9];
        row[2] = c * p[8].exp() + a * p[10] + b * p[11];
        row[3] = p[i] + pivot[i] - (row[0] * pivot[0] + row[1] * pivot[1] + row[2] * pivot[2]);
    }
    AffineTransform::from_aff12_row(rows)
}
