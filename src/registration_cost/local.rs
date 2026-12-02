// PUBLIC DOMAIN NOTICE: United States Government work; see LICENSE.
use super::invalid;
use crate::Result;
use std::collections::BTreeMap;

/// AFNI local-correlation block geometry.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum BlockShape {
    /// Overlapping balls on a compressed hexagonal lattice.
    Ball,
    /// Cubes on a simple cubic lattice.
    Cube,
    /// Rhombic dodecahedra on a face-centered cubic lattice.
    RhombicDodecahedron,
    /// Truncated octahedra on a body-centered cubic lattice (current CLI default).
    #[default]
    TruncatedOctahedron,
}
impl BlockShape {
    /// Radius containing nominally 555 voxels, as in current 3dAllineate.
    pub fn default_radius(self, spacing: [f32; 3]) -> Result<f32> {
        validate_spacing(spacing)?;
        let factor = match self {
            Self::Ball => 4.188,
            Self::Cube => 8.0,
            Self::RhombicDodecahedron => 2.0,
            Self::TruncatedOctahedron => 4.0,
        };
        let radius = (555.0 * spacing[0] * spacing[1] * spacing[2] / factor).cbrt();
        if !radius.is_finite() || radius <= 0.0 {
            return Err(invalid(
                "voxel spacing",
                "default block radius overflowed or underflowed",
            ));
        }
        Ok(radius)
    }
}

/// Explicit replacements for AFNI_LPC_POWER, AFNI_LPC_UNWTBLOK and AFNI_LPC_OLDWSUM.
#[derive(Debug, Clone)]
pub struct LocalOptions {
    /// Power on absolute stretched correlation, in (0,2]; default 1.
    pub power: f32,
    /// Give every block weight one, even when voxel weights are supplied.
    pub unweighted_blocks: bool,
    /// Include constant blocks' weights in the denominator (historical behavior).
    pub old_weight_sum: bool,
}
impl Default for LocalOptions {
    fn default() -> Self {
        Self {
            power: 1.0,
            unweighted_blocks: false,
            old_weight_sum: false,
        }
    }
}

/// Reusable spatial neighborhoods. Indices refer to sample positions, not
/// necessarily full-volume voxel indexes. No mutable global state is required.
#[derive(Debug, Clone)]
pub struct LocalBlocks {
    sample_count: usize,
    blocks: Vec<Vec<usize>>,
}
impl LocalBlocks {
    /// Use externally prepared blocks (e.g. imported from an AFNI setup).
    /// Blocks with fewer than nine samples are retained but skipped in evaluation.
    pub fn from_indices(sample_count: usize, blocks: Vec<Vec<usize>>) -> Result<Self> {
        if blocks.is_empty() {
            return Err(invalid("local blocks", "at least one block is required"));
        }
        for block in &blocks {
            if block.iter().any(|i| *i >= sample_count) {
                return Err(invalid("local block", "sample index out of bounds"));
            }
            let mut sorted = block.clone();
            sorted.sort_unstable();
            if sorted.windows(2).any(|p| p[0] == p[1]) {
                return Err(invalid("local block", "duplicate sample index"));
            }
        }
        Ok(Self {
            sample_count,
            blocks,
        })
    }
    /// Construct `create_GA_BLOK_set` neighborhoods. `sample_voxels=None` uses all
    /// voxels in x-fastest order; otherwise indexes in each block refer to the
    /// supplied coordinate list, in its supplied order. Radius is in the same
    /// physical units as spacing. `minimum_points < 9` selects C's adaptive cutoff.
    ///
    /// This is the geometry kernel. For GA_pearson_local's smoothing/minimum-radius
    /// adjustment use [`Self::for_volume`].
    pub fn from_grid(
        dimensions: [usize; 3],
        spacing: [f32; 3],
        sample_voxels: Option<&[[usize; 3]]>,
        shape: BlockShape,
        radius: f32,
        minimum_points: usize,
    ) -> Result<Self> {
        validate_spacing(spacing)?;
        if dimensions[0] < 3
            || dimensions[1] < 3
            || dimensions[2] < 1
            || dimensions.iter().any(|n| *n > i32::MAX as usize)
        {
            return Err(invalid(
                "local grid",
                "requires nx>=3, ny>=3, nz>=1 within C index range",
            ));
        }
        let count = dimensions
            .iter()
            .try_fold(1_usize, |a, &b| a.checked_mul(b))
            .ok_or_else(|| invalid("local grid", "size overflow"))?;
        if !radius.is_finite() || radius <= 0.0 {
            return Err(invalid("local radius", "must be finite and positive"));
        }
        let a = radius;
        let matrix = match shape {
            BlockShape::Ball => {
                let a = a * 0.866025;
                [
                    [2.0 * a, a, a],
                    [0.0, a * 1.73205, a / 1.73205],
                    [0.0, 0.0, a * 0.666667 * 2.44949],
                ]
            }
            BlockShape::Cube => [
                [2.0 * a, 0.0, 0.0],
                [0.0, 2.0 * a, 0.0],
                [0.0, 0.0, 2.0 * a],
            ],
            BlockShape::RhombicDodecahedron => [[a, 0.0, a], [a, a, 0.0], [0.0, a, a]],
            BlockShape::TruncatedOctahedron => [[-a, a, a], [a, -a, a], [a, a, -a]],
        };
        let inverse = invert(matrix)?;
        let mut bottom = [0_i32; 3];
        let mut top = [0_i32; 3];
        for corner in 1..8 {
            let xyz = std::array::from_fn(|i| {
                if corner & (1 << i) != 0 {
                    (dimensions[i] - 1) as f32 * spacing[i]
                } else {
                    0.0
                }
            });
            let p = matvec(inverse, xyz);
            for i in 0..3 {
                if !p[i].is_finite() || p[i].abs() > 1e8 {
                    return Err(invalid("local lattice", "radius too small for grid extent"));
                }
                let k = p[i].floor() as i32;
                bottom[i] = bottom[i].min(k);
                top[i] = top[i].max(k + 1);
            }
        }
        let sample_count = sample_voxels.map_or(count, |p| p.len());
        // Sparse map retains C's r/q/p ordering without allocating empty blocks
        // across the entire bounding box (important for sparse masks).
        let mut blocks: BTreeMap<(i32, i32, i32), Vec<usize>> = BTreeMap::new();
        for i in 0..sample_count {
            let voxel = sample_voxels.map_or_else(
                || {
                    [
                        i % dimensions[0],
                        (i / dimensions[0]) % dimensions[1],
                        i / (dimensions[0] * dimensions[1]),
                    ]
                },
                |p| p[i],
            );
            if (0..3).any(|k| voxel[k] >= dimensions[k]) {
                return Err(invalid("sample voxel", "outside grid"));
            }
            let xyz = std::array::from_fn(|k| voxel[k] as f32 * spacing[k]);
            let p = matvec(inverse, xyz).map(|p| (p + 0.499).floor() as i32);
            for r in p[2] - 1..=p[2] + 1 {
                if r < bottom[2] || r > top[2] {
                    continue;
                }
                for q in p[1] - 1..=p[1] + 1 {
                    if q < bottom[1] || q > top[1] {
                        continue;
                    }
                    for s in p[0] - 1..=p[0] + 1 {
                        if s < bottom[0] || s > top[0] {
                            continue;
                        }
                        let center = matvec(matrix, [s as f32, q as f32, r as f32]);
                        let [u, v, w] = std::array::from_fn(|k| xyz[k] - center[k]);
                        let inside = match shape {
                            BlockShape::Ball => u * u + v * v + w * w <= a * a,
                            BlockShape::Cube => u.abs() <= a && v.abs() <= a && w.abs() <= a,
                            BlockShape::RhombicDodecahedron => {
                                [u + v, u - v, u + w, u - w, v + w, v - w]
                                    .iter()
                                    .all(|t| t.abs() <= a)
                            }
                            BlockShape::TruncatedOctahedron => {
                                [u, v, w].iter().all(|t| t.abs() <= a)
                                    && [u + v + w, u - v + w, u + v - w, u - v - w]
                                        .iter()
                                        .all(|t| t.abs() <= 1.5 * a)
                            }
                        };
                        if inside {
                            blocks.entry((r, q, s)).or_default().push(i);
                        }
                    }
                }
            }
        }
        let minimum = if minimum_points < 9 {
            (0.456 * blocks.values().map(Vec::len).max().unwrap_or(0) as f64) as usize + 1
        } else {
            minimum_points
        };
        Self::from_indices(
            sample_count,
            blocks
                .into_values()
                .filter(|b| b.len() >= minimum)
                .collect(),
        )
    }
    /// Construct the current default volume neighborhoods, including AFNI's
    /// smoothing adjustment and minimum radius 1.2345*(dx+dy+dz).
    pub fn for_volume(
        dimensions: [usize; 3],
        spacing: [f32; 3],
        sample_voxels: Option<&[[usize; 3]]>,
        smoothing_radius: f32,
    ) -> Result<Self> {
        if !smoothing_radius.is_finite() || smoothing_radius < 0.0 {
            return Err(invalid(
                "smoothing radius",
                "must be finite and nonnegative",
            ));
        }
        let shape = BlockShape::default();
        let r = shape.default_radius(spacing)?;
        let radius = (r * r + smoothing_radius * smoothing_radius)
            .sqrt()
            .max(1.2345 * (spacing[0] + spacing[1] + spacing[2]));
        Self::from_grid(dimensions, spacing, sample_voxels, shape, radius, 0)
    }
    /// The sample index lists in AFNI's block order.
    pub fn indices(&self) -> &[Vec<usize>] {
        &self.blocks
    }
    pub(super) fn evaluate(
        &self,
        x: &[f32],
        y: &[f32],
        weights: Option<&[f32]>,
        options: &LocalOptions,
    ) -> Result<f32> {
        if x.len() != self.sample_count {
            return Err(invalid(
                "local blocks",
                "sample count differs from geometry",
            ));
        }
        if !options.power.is_finite() || options.power <= 0.0 || options.power > 2.0 {
            return Err(invalid("local power", "must be in (0,2]"));
        }
        let (mut sum, mut total) = (0.0_f32, 0.0_f32);
        for block in &self.blocks {
            if block.len() < 9 {
                continue;
            }
            let (mut xm, mut ym, mut ws) = (0.0_f32, 0.0_f32, 0.0_f32);
            for &i in block {
                let w = weights.map_or(1.0, |w| w[i]);
                xm += x[i] * w;
                ym += y[i] * w;
                ws += w;
            }
            // C's all-zero-weight block generates NaNs. A masked-out block has
            // no information and is explicitly omitted here.
            if ws <= 0.0 {
                continue;
            }
            xm /= ws;
            ym /= ws;
            let (mut xv, mut yv, mut xy) = (0.0_f32, 0.0_f32, 0.0_f32);
            for &i in block {
                let w = weights.map_or(1.0, |w| w[i]);
                let a = x[i] - xm;
                let b = y[i] - ym;
                xv += w * a * a;
                yv += w * b * b;
                xy += w * a * b;
            }
            if weights.is_none() || options.unweighted_blocks {
                ws = 1.0;
            }
            if options.old_weight_sum {
                total += ws;
            }
            if xv <= 0.0 || yv <= 0.0 {
                continue;
            }
            let r = (xy / (xv * yv).sqrt()).clamp(-0.9999, 0.9999);
            let stretched = ((1.0 + r) / (1.0 - r)).ln();
            let magnitude = if options.power == 1.0 {
                stretched.abs()
            } else {
                stretched.abs().powf(options.power)
            };
            sum += ws * stretched * magnitude;
            if !options.old_weight_sum {
                total += ws;
            }
        }
        let value = 0.25 * sum / total;
        Ok(value)
    }
}
fn validate_spacing(spacing: [f32; 3]) -> Result<()> {
    if spacing.iter().any(|s| !s.is_finite() || *s <= 0.0) {
        Err(invalid("voxel spacing", "must be finite and positive"))
    } else {
        Ok(())
    }
}
fn matvec(a: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    a.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}
// AFNI MAT_INV: float determinant/cofactors, double reciprocal, float result.
fn invert(a: [[f32; 3]; 3]) -> Result<[[f32; 3]; 3]> {
    let d = a[0][0] * a[1][1] * a[2][2] - a[0][0] * a[1][2] * a[2][1] - a[1][0] * a[0][1] * a[2][2]
        + a[1][0] * a[0][2] * a[2][1]
        + a[2][0] * a[0][1] * a[1][2]
        - a[2][0] * a[0][2] * a[1][1];
    if !d.is_finite() || d == 0.0 {
        return Err(invalid("block lattice", "singular or overflowed"));
    }
    let inv = 1.0 / d as f64;
    Ok(std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            let rows: Vec<_> = (0..3).filter(|k| *k != j).collect();
            let cols: Vec<_> = (0..3).filter(|k| *k != i).collect();
            let c = a[rows[0]][cols[0]] * a[rows[1]][cols[1]]
                - a[rows[0]][cols[1]] * a[rows[1]][cols[0]];
            ((if (i + j) % 2 == 0 { c } else { -c }) as f64 * inv) as f32
        })
    }))
}
