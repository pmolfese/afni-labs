//! Experimental 3dQwarp-style nonlinear refinement. Choose between the
//! seven-trial cubic model and a multiscale Hermite trust-region search.
mod global;
mod hermite;
use super::registration::{map_ijk, Moments, Pull, Registration};
use crate::{sampling::VolumeSampler, Error, Result};
pub use global::GlobalFit;
pub use hermite::{
    fit_kernel, hexahedron_energy, strain_energy, Basis, HermiteBatch, HermiteGrid,
    HermiteOptimizer, HermiteScope, LocalPatch, LocalSolution,
};

/// Scores for identity, +i, -i, +j, -j, +k, -k. Lower is better.
pub type PatchScores = [f32; 7];

/// Non-overlapping patches on one staggered grid, in base index units.
/// Consecutive grids overlap. All trials in a grid see the same prior warp.
#[derive(Clone, Debug)]
pub struct Patches {
    radius: usize,
    origin: [usize; 3],
    shape: [usize; 3],
    stride: usize,
    amplitude: f32,
}

impl Patches {
    fn new(dims: [usize; 3], r: usize, phase: usize) -> Self {
        let origin = std::array::from_fn(|i| r * ((phase >> i) & 1));
        let shape = std::array::from_fn(|i| (dims[i] + r - origin[i]).div_ceil(2 * r));
        Self {
            radius: r,
            origin,
            shape,
            stride: (r / 8).max(2),
            amplitude: r as f32 * 0.09,
        }
    }
    /// Half the patch width, in voxels.
    pub fn radius(&self) -> usize {
        self.radius
    }
    /// Center of the first patch.
    pub fn origin(&self) -> [usize; 3] {
        self.origin
    }
    /// Number of patch centers along each axis.
    pub fn shape(&self) -> [usize; 3] {
        self.shape
    }
    /// Spacing of trial samples in voxels.
    pub fn stride(&self) -> usize {
        self.stride
    }
    /// Maximum incremental displacement in voxels.
    pub fn amplitude(&self) -> f32 {
        self.amplitude
    }
    /// Number of independent patches in this pass.
    pub fn count(&self) -> usize {
        self.shape.iter().product()
    }
    fn center(&self, id: usize) -> [f32; 3] {
        let [nx, ny, _] = self.shape;
        let cell = [id % nx, id / nx % ny, id / (nx * ny)];
        std::array::from_fn(|a| (self.origin[a] + cell[a] * 2 * self.radius) as f32)
    }
    fn basis(&self, p: [f32; 3], center: [f32; 3]) -> f32 {
        let mut weight = 1.;
        for a in 0..3 {
            let t = (p[a] - center[a]).abs() / self.radius as f32;
            let b = (1. - t).max(0.);
            weight *= b * b * (1. + 2. * t);
        }
        weight
    }
    fn index(&self, p: [f32; 3]) -> Option<usize> {
        let mut i = 0;
        for a in (0..3).rev() {
            let cell = ((p[a] - self.origin[a] as f32) / self.radius as f32 + 1.) * 0.5;
            if cell < 0. || cell >= self.shape[a] as f32 {
                return None;
            }
            i = i * self.shape[a] + cell as usize;
        }
        Some(i)
    }
}

/// A sequence of compact base-grid deformations, followed by the affine pull.
/// A fit contains either seven-trial directions or tensor Hermite coefficients.
#[derive(Clone, Debug)]
pub struct Qwarp {
    affine: Pull,
    inverse: Pull,
    dims: [usize; 3],
    passes: Vec<(Patches, Vec<u32>)>,
    dense: Vec<[f32; 3]>,
    hermite: Vec<(HermiteGrid, Vec<f32>)>,
}

fn bump(mut p: [f32; 3], trial: u32, d: f32) -> [f32; 3] {
    if trial > 0 {
        p[(trial as usize - 1) / 2] += if trial % 2 == 1 { d } else { -d };
    }
    p
}

impl Qwarp {
    /// Base IJK to source IJK after the residual warp.
    pub fn affine(&self) -> &Pull {
        &self.affine
    }
    /// Inverse affine portion, from source IJK to affine-aligned base IJK.
    pub fn inverse_affine(&self) -> &Pull {
        &self.inverse
    }

    /// Base grid dimensions.
    pub fn dimensions(&self) -> [usize; 3] {
        self.dims
    }
    /// Seven-trial directions in each pass, x-fastest. Empty for Hermite fits.
    pub fn passes(&self) -> impl Iterator<Item = (&Patches, &[u32])> {
        self.passes.iter().map(|(p, v)| (p, v.as_slice()))
    }
    /// Carry a source vertex to base IJK. Invert the affine, then solve
    /// against the composed residual field for ordered Hermite fits.
    /// For analytic fits, undo each increment in acceptance order.
    pub fn base_ijk(&self, source: [f32; 3]) -> [f32; 3] {
        let mut p = map_ijk(&self.inverse, source);
        for (grid, codes) in &self.passes {
            if let Some(i) = grid.index(p) {
                let code = codes[i];
                if code != 0 {
                    let to = p;
                    let center = grid.center(i);
                    for _ in 0..9 {
                        let next = bump(to, code, -grid.amplitude * grid.basis(p, center));
                        if next == p {
                            break;
                        }
                        p = next;
                    }
                }
            }
        }
        self.undo_hermite(p)
    }
    /// Evaluate the composed pull continuously. Each new increment acts
    /// before the existing deformation. No intermediate image is resampled.
    pub fn source_ijk(&self, mut p: [f32; 3]) -> [f32; 3] {
        p = self.residual(p).0;
        for (patches, codes) in self.passes.iter().rev() {
            if let Some(i) = patches.index(p) {
                let trial = codes[i];
                if trial != 0 {
                    p = bump(
                        p,
                        trial,
                        patches.amplitude * patches.basis(p, patches.center(i)),
                    );
                }
            }
        }
        map_ijk(&self.affine, p)
    }
}

fn invalid(reason: &str) -> Error {
    Error::InvalidParameter {
        name: "qwarp".into(),
        reason: reason.into(),
    }
}

impl Registration<'_> {
    /// CPU reference for the 7 trial directions of every patch. Signed
    /// local Pearson, with zeros included and flat patches left alone.
    pub fn patch_scores(&self, warp: &Qwarp, grid: &Patches) -> Result<Vec<PatchScores>> {
        let dims = self.base.dimensions();
        if warp.dims != dims {
            return Err(invalid("base grid mismatch"));
        }
        let s = VolumeSampler::new(self.source.dimensions(), self.source.values())?;
        let r = grid.radius as isize;
        let offsets = (-r + (grid.stride / 2) as isize..r).step_by(grid.stride);
        (0..grid.count())
            .map(|id| {
                let c = grid.center(id);
                let mut x = Moments::default();
                let mut y = [Moments::default(); 7];
                let mut xy = [0.; 7];
                let mut n = 0;
                for z in offsets.clone() {
                    for j in offsets.clone() {
                        for i in offsets.clone() {
                            let p = [c[0] + i as f32, c[1] + j as f32, c[2] + z as f32];
                            if (0..3).any(|a| p[a] < 0. || p[a] >= dims[a] as f32) {
                                continue;
                            }
                            let [u, v, w] = p.map(|q| q as usize);
                            let a = self.base.values()[u + dims[0] * (v + dims[1] * w)] as f64;
                            let d = grid.amplitude * grid.basis(p, c);
                            x.add(a);
                            n += 1;
                            for t in 0..7 {
                                let b = s.trilinear(warp.source_ijk(bump(p, t as u32, d)))? as f64;
                                y[t].add(b);
                                xy[t] += a * b;
                            }
                        }
                    }
                }
                Ok(std::array::from_fn(|t| {
                    if n < 64 || xy[t] * n as f64 <= x.sum * y[t].sum {
                        1.
                    } else {
                        x.cost(y[t], xy[t], n) as f32
                    }
                }))
            })
            .collect()
    }

    /// Refine an existing affine with the serial reference scorer.
    #[doc(alias = "3dQwarp")]
    pub fn qwarp(&self, affine: Pull) -> Result<Qwarp> {
        self.qwarp_with(affine, |warp, patches| self.patch_scores(warp, patches))
    }

    /// Stagger the non-overlapping patches over all eight half-width offsets
    /// before reducing the support. The callback may process a whole pass
    /// in parallel. A small gain threshold discourages noise-driven motion.
    pub fn qwarp_with(
        &self,
        affine: Pull,
        mut scores: impl FnMut(&Qwarp, &Patches) -> Result<Vec<PatchScores>>,
    ) -> Result<Qwarp> {
        let mut warp = self.initial_warp(affine)?;
        let dims = warp.dims;
        for r in [32, 24, 16, 12, 8] {
            if dims.iter().any(|&d| d < 2 * r) {
                continue;
            }
            for phase in [7, 0, 3, 4, 5, 2, 1, 6] {
                let grid = Patches::new(dims, r, phase);
                let rows = scores(&warp, &grid)?;
                if rows.len() != grid.count()
                    || !rows
                        .iter()
                        .flatten()
                        .all(|c| c.is_finite() && (0.0..=1.0).contains(c))
                {
                    return Err(invalid("invalid patch scores"));
                }
                let codes = rows
                    .into_iter()
                    .map(|row| {
                        let t = (0..7).min_by(|&i, &j| row[i].total_cmp(&row[j])).unwrap();
                        if row[t] + 0.001 < row[0] {
                            t as u32
                        } else {
                            0
                        }
                    })
                    .collect();
                warp.passes.push((grid, codes));
            }
        }
        Ok(warp)
    }
}

/// Aligned intensities and three contiguous DICOM displacement components.
#[derive(Debug)]
pub struct Deformed {
    /// Source sampled on the base grid.
    pub image: Vec<f32>,
    /// World offsets in mm, axis first, voxel fastest.
    pub displacement: Vec<f32>,
}

impl Registration<'_> {
    /// Construct a pull from an x-fastest dense field of residual XYZ
    /// displacements in base voxels. The affine follows the residual.
    pub fn dense_warp(&self, affine: Pull, field: Vec<[f32; 3]>) -> Result<Qwarp> {
        let mut warp = self.initial_warp(affine)?;
        if field.len() != self.base.values().len() || field.iter().flatten().any(|v| !v.is_finite())
        {
            return Err(invalid("expected a finite residual for every base voxel"));
        }
        warp.dense = field;
        Ok(warp)
    }

    /// Resample the original source once and compute an AFNI-compatible
    /// combined displacement in base-grid order, with the affine included.
    pub fn deform(&self, warp: &Qwarp) -> Result<Deformed> {
        if self.base.dimensions() != warp.dims {
            return Err(invalid("base dimensions differ"));
        }
        let [nx, ny, nz] = warp.dims;
        let n = self.base.values().len();
        let mut image = Vec::with_capacity(n);
        let mut displacement = vec![0.; n * 3];
        let sampler = VolumeSampler::new(self.source.dimensions(), self.source.values())?;
        for k in 0..nz {
            for j in 0..ny {
                for i in 0..nx {
                    let p = [i as f32, j as f32, k as f32];
                    let q = warp.source_ijk(p);
                    let src = self.source.grid().apply_point(q.map(f64::from))?;
                    let base = self.base.grid().apply_point(p.map(f64::from))?;
                    for a in 0..3 {
                        displacement[a * n + image.len()] = (src[a] - base[a]) as f32;
                    }
                    image.push(sampler.trilinear(q)?);
                }
            }
        }
        Ok(Deformed {
            image,
            displacement,
        })
    }
}

impl Registration<'_> {
    fn initial_warp(&self, affine: Pull) -> Result<Qwarp> {
        let dims = self.base.dimensions();
        if !affine.iter().flatten().all(|v| v.is_finite()) || dims.iter().any(|&v| v < 16) {
            return Err(invalid(
                "need a finite affine and at least 16 voxels per axis",
            ));
        }
        // Invert just the linear pull once for mapping source vertices.
        let row = std::array::from_fn(|i| affine[i / 4][i % 4] as f64);
        let inv = crate::affine::AffineTransform::from_aff12_row(row)?.inverse()?;
        let inverse = std::array::from_fn(|i| inv.matrix()[i].map(|v| v as f32));
        Ok(Qwarp {
            inverse,
            affine,
            dims,
            passes: Vec::new(),
            dense: Vec::new(),
            hermite: Vec::new(),
        })
    }
}
