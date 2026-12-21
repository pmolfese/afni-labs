//! Sample a decoded volume at fractional voxel coordinates, as in AFNI's
//! `mri_genalign_util.c`. Use [`VolumeDomain::world_to_ijk`] first for world points.
//!
//! ```
//! use afni_core::sampling::VolumeSampler;
//!
//! let frame = [0., 1., 10., 11., 100., 101., 110., 111.];
//! let sampler = VolumeSampler::new([2, 2, 2], &frame)?;
//! let q = [0.5, 0.5, 0.5];
//! assert_eq!(sampler.nearest_neighbor(q)?, 111.);
//! assert_eq!(sampler.trilinear(q)?, 55.5);
//! # Ok::<(), afni_core::Error>(())
//! ```

use crate::{domain::VolumeDomain, numeric::ensure_finite, Error, Result};

/// One term of a trilinear sample. Multiply the intensity by the weight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoxelCorner {
    /// Zero-based location in the original frame.
    pub ijk: [usize; 3],
    /// Stored intensity.
    pub value: f32,
    /// Product of three axis weights, before rounding the weighted sum.
    pub weight: f64,
}

/// A borrowed, i-fastest float frame. Validate it once and reuse it across points.
///
/// Like `GA_interp_NN` and `GA_interp_linear`, each axis admits coordinates
/// from `-0.499f32` through `size as f32 - 0.501`, inclusive. Inside that
/// margin the edge voxel extends to the boundary. Farther out, both methods
/// return the outside value (default zero). Non-finite coordinates are errors.
/// Frame values follow IEEE float arithmetic, including NaN propagation.
#[derive(Clone, Copy, Debug)]
pub struct VolumeSampler<'a> {
    dims: [usize; 3],
    data: &'a [f32],
    outside: f32,
}

impl<'a> VolumeSampler<'a> {
    /// Borrow exactly one frame of shape `[nx, ny, nz]`.
    pub fn new(dims: [usize; 3], data: &'a [f32]) -> Result<Self> {
        let expected = VolumeDomain::new(None, dims, None)?.voxel_count();
        if data.len() != expected {
            return Err(Error::LengthMismatch {
                what: "volume frame".into(),
                expected,
                found: data.len(),
            });
        }
        Ok(Self {
            dims,
            data,
            outside: 0.0,
        })
    }

    /// Set the fill value for this sampler without changing other samplers.
    #[doc(alias = "GA_set_outval")]
    pub fn with_outside_value(mut self, value: f32) -> Self {
        self.outside = value;
        self
    }

    fn inside(&self, q: [f32; 3]) -> Result<bool> {
        for v in q {
            ensure_finite("voxel coordinate", f64::from(v))?;
        }
        Ok((0..3).all(|a| q[a] >= -0.499 && q[a] <= self.dims[a] as f32 - 0.501))
    }

    fn value(&self, [i, j, k]: [usize; 3]) -> f32 {
        self.data[i + self.dims[0] * (j + self.dims[1] * k)]
    }

    /// Sample the closest voxel. Half steps select the higher index, as in AFNI.
    #[doc(alias = "GA_interp_NN")]
    pub fn nearest_neighbor(&self, q: [f32; 3]) -> Result<f32> {
        Ok(self
            .nearest_ijk(q)?
            .map_or(self.outside, |ijk| self.value(ijk)))
    }

    /// Identify the voxel used by [`Self::nearest_neighbor`], or `None` outside.
    pub fn nearest_ijk(&self, q: [f32; 3]) -> Result<Option<[usize; 3]>> {
        if !self.inside(q)? {
            return Ok(None);
        }
        Ok(Some(std::array::from_fn(|a| {
            ((q[a] + 0.5) as usize).min(self.dims[a] - 1)
        })))
    }

    /// Interpolate in i, then j, then k using AFNI's single-precision order.
    #[doc(alias = "GA_interp_linear")]
    pub fn trilinear(&self, q: [f32; 3]) -> Result<f32> {
        if !self.inside(q)? {
            return Ok(self.outside);
        }
        // Clip each endpoint separately after taking the fractional part.
        let [i, j, k] = std::array::from_fn(|a| {
            let floor = q[a].floor();
            let end = self.dims[a] - 1;
            Axis {
                low: (floor as usize).min(end),
                high: ((floor + 1.0) as usize).min(end),
                t: q[a] - floor,
            }
        });
        let row = |y, z| i.blend(self.value([i.low, y, z]), self.value([i.high, y, z]));
        let plane = |z| j.blend(row(j.low, z), row(j.high, z));
        Ok(k.blend(plane(k.low), plane(k.high)))
    }

    /// Inspect the eight corners in i-fastest order. Bit 0 selects high i,
    /// bit 1 high j, and bit 2 high k. The last center uses the last pair
    /// with weights (0, 1). A singleton axis repeats its only index.
    ///
    /// Returns an error outside the sampling extent, where there is no cell.
    /// For a point in the edge margin the weights represent the clamped point.
    /// The explicit double-precision products can sum a few ulps differently
    /// from [`Self::trilinear`], which rounds after each axis.
    pub fn trilinear_corners(&self, q: [f32; 3]) -> Result<[VoxelCorner; 8]> {
        if !self.inside(q)? {
            return Err(Error::InvalidParameter {
                name: "ijk".into(),
                reason: "outside sampling extent".into(),
            });
        }
        let axes: [Axis; 3] = std::array::from_fn(|a| {
            let end = self.dims[a] - 1;
            let low = (q[a] as usize).min(end.saturating_sub(1));
            Axis {
                low,
                high: (low + 1).min(end),
                t: (q[a] - low as f32).clamp(0.0, 1.0),
            }
        });
        Ok(std::array::from_fn(|n| {
            let mut weight = 1.0;
            let ijk = std::array::from_fn(|a| {
                let axis = axes[a];
                let t = f64::from(axis.t);
                if n & (1 << a) == 0 {
                    weight *= 1.0 - t;
                    axis.low
                } else {
                    weight *= t;
                    axis.high
                }
            });
            VoxelCorner {
                ijk,
                value: self.value(ijk),
                weight,
            }
        }))
    }
}

#[derive(Clone, Copy)]
struct Axis {
    low: usize,
    high: usize,
    t: f32,
}

impl Axis {
    fn blend(self, low: f32, high: f32) -> f32 {
        (1.0 - self.t) * low + self.t * high
    }
}
