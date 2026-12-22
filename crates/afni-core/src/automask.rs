// PUBLIC DOMAIN NOTICE
//
// This file is part of afni-core, a United States Government Work (17 U.S.C.
// 105). It is in the public domain in the United States; outside the US,
// rights are waived under CC0 1.0. See LICENSE.

//! AFNI-compatible two- and three-dimensional automasking.
//!
//! The implementation follows `THD_automask`/`mri_automask_image`: combine
//! frames, estimate fixed or spatially gradual clip levels, retain the largest
//! six-connected component, peel and restore weak boundary attachments, fill
//! axial gaps, and finally identify the exterior background. Unlike AFNI's C
//! API, every tuning parameter is an immutable option rather than process-wide
//! mutable state.

use std::collections::VecDeque;

use crate::error::{Error, Result};
use crate::numeric::ensure_finite;

/// How a 3D+time series is reduced to the image that AFNI automasks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FrameCombination {
    /// Mean absolute value across frames (`THD_aveabs_brick`, AFNI's default).
    #[default]
    MeanAbsolute,
    /// Mean of positive values, treating negative values as zero
    /// (`THD_avepos_brick`, selected by AFNI's `-pos` option).
    MeanPositive,
}

/// Explicit replacements for AFNI's process-global automask controls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutomaskOptions {
    /// Fraction of the above-cut median used as the clip level. AFNI accepts
    /// `0.1..=0.9` and defaults to `0.5`.
    pub clip_fraction: f64,
    /// Vary the threshold trilinearly between clip levels estimated in eight
    /// overlapping octants (`THD_cliplevel_gradual`).
    pub gradual: bool,
    /// Number of weak boundary layers peeled and conditionally restored.
    pub peel_count: usize,
    /// Minimum number of the 18 face/edge neighbors required to survive a
    /// peel. AFNI accepts `6..=26`, then caps this at 18 in the algorithm.
    pub peel_threshold: usize,
    /// Stop after the first component/peel/fill pass, corresponding to AFNI's
    /// internal "cheapo" mode.
    pub cheap: bool,
    /// Grow exterior background through below-threshold voxels before the
    /// final inversion (`THD_automask_extclip`).
    pub exterior_clip: bool,
}

impl Default for AutomaskOptions {
    fn default() -> Self {
        Self {
            clip_fraction: 0.5,
            gradual: true,
            peel_count: 1,
            peel_threshold: 17,
            cheap: false,
            exterior_clip: false,
        }
    }
}

impl AutomaskOptions {
    fn validate(self) -> Result<Self> {
        ensure_finite("automask clip fraction", self.clip_fraction)?;
        if !(0.1..=0.9).contains(&self.clip_fraction) {
            return Err(Error::InvalidParameter {
                name: "automask clip fraction".into(),
                reason: format!("must be in 0.1..=0.9, got {}", self.clip_fraction),
            });
        }
        if !(6..=26).contains(&self.peel_threshold) {
            return Err(Error::InvalidParameter {
                name: "automask peel threshold".into(),
                reason: format!("must be in 6..=26, got {}", self.peel_threshold),
            });
        }
        Ok(self)
    }
}

/// Diagnostics and the final domain-order mask produced by [`automask_3d`].
#[derive(Debug, Clone, PartialEq)]
pub struct AutomaskResult {
    /// One entry per voxel in AFNI order, `i + nx * (j + ny * k)`.
    pub mask: Vec<bool>,
    /// Whole-image `THD_cliplevel` value.
    pub clip_level: f64,
    /// Lowest and highest threshold actually used. This equals
    /// `(clip_level, clip_level)` when gradual clipping is disabled.
    pub threshold_range: (f64, f64),
    /// Voxels selected by thresholding, before morphology.
    pub initial_voxels: usize,
}

fn voxel_count(dims: [usize; 3]) -> Result<usize> {
    if dims.contains(&0) {
        return Err(Error::Empty("automask volume dimensions".into()));
    }
    dims[0]
        .checked_mul(dims[1])
        .and_then(|count| count.checked_mul(dims[2]))
        .ok_or_else(|| Error::InvalidParameter {
            name: "automask dimensions".into(),
            reason: format!("{dims:?} voxels overflow usize"),
        })
}

fn validate_values(values: &[f64], dims: [usize; 3], what: &str) -> Result<()> {
    let expected = voxel_count(dims)?;
    if values.len() != expected {
        return Err(Error::LengthMismatch {
            what: what.into(),
            expected,
            found: values.len(),
        });
    }
    for (voxel, &value) in values.iter().enumerate() {
        ensure_finite(&format!("{what} voxel {voxel}"), value)?;
    }
    Ok(())
}

fn validate_mask(mask: &[bool], dims: [usize; 3]) -> Result<()> {
    let expected = voxel_count(dims)?;
    if mask.len() != expected {
        return Err(Error::LengthMismatch {
            what: "volume mask".into(),
            expected,
            found: mask.len(),
        });
    }
    Ok(())
}

/// Combine equal-sized frames the way `THD_automask` prepares its input.
pub fn combine_frames(
    frames: &[&[f64]],
    dims: [usize; 3],
    combination: FrameCombination,
) -> Result<Vec<f64>> {
    if frames.is_empty() {
        return Err(Error::Empty("automask frames".into()));
    }
    for (frame, values) in frames.iter().enumerate() {
        validate_values(values, dims, &format!("automask frame {frame}"))?;
    }
    let mut combined = vec![0.0; voxel_count(dims)?];
    for values in frames {
        for (output, &value) in combined.iter_mut().zip(*values) {
            *output += match combination {
                FrameCombination::MeanAbsolute => value.abs(),
                FrameCombination::MeanPositive => value.max(0.0),
            };
        }
    }
    let scale = 1.0 / frames.len() as f64;
    combined.iter_mut().for_each(|value| *value *= scale);
    Ok(combined)
}

fn round_ties_even(value: f64) -> f64 {
    let rounded = value.round();
    if (value - value.trunc()).abs() == 0.5 {
        2.0 * (value / 2.0).round()
    } else {
        rounded
    }
}

/// AFNI's histogram-based `THD_cliplevel` for floating-point input.
///
/// Negative and zero values do not enter the histogram. Fewer than 223
/// positive voxels yield zero, as in AFNI.
#[doc(alias = "THD_cliplevel")]
pub fn clip_level(values: &[f64], fraction: f64) -> Result<f64> {
    ensure_finite("clip fraction", fraction)?;
    let fraction = if fraction <= 0.0 || fraction >= 0.99 {
        0.5
    } else {
        fraction
    };
    for (voxel, &value) in values.iter().enumerate() {
        ensure_finite(&format!("clip-level voxel {voxel}"), value)?;
    }
    Ok(clip_finite(values, fraction))
}

// Registration frames have already been validated. Avoid allocating and
// formatting a diagnostic string for each voxel of each f32 fit image.
pub(crate) fn clip_finite<T: Copy + Into<f64>>(values: &[T], fraction: f64) -> f64 {
    let maximum = values
        .iter()
        .copied()
        .map(Into::into)
        .fold(f64::NEG_INFINITY, f64::max);
    if maximum < 1e-100 {
        return 0.0;
    }

    const HISTOGRAM_MAX: usize = 10_000;
    let scale = HISTOGRAM_MAX as f64 / maximum;
    let mut histogram = vec![0_usize; HISTOGRAM_MAX + 1];
    let (mut positive, mut sum_squares) = (0_usize, 0.0);
    for &value in values {
        let value = value.into();
        if value > 0.0 {
            let bin = (scale * value + 0.499).trunc() as usize;
            if bin <= HISTOGRAM_MAX {
                histogram[bin] += 1;
                sum_squares += (bin * bin) as f64;
                positive += 1;
            }
        }
    }
    if positive <= 222 {
        return 0.0;
    }

    let target = (0.65 * positive as f64) as usize;
    let bottom = round_ties_even(0.5 * (sum_squares / positive as f64).sqrt()) as usize;
    let (mut accumulated, mut cursor) = (0_usize, HISTOGRAM_MAX - 1);
    while cursor >= bottom && accumulated < target {
        accumulated += histogram[cursor];
        if cursor == 0 {
            break;
        }
        cursor -= 1;
    }
    let mut cut = cursor;
    for _ in 0..66 {
        let count: usize = histogram[cut..HISTOGRAM_MAX].iter().sum();
        let half = count / 2;
        let (mut seen, mut median_bin) = (0_usize, cut);
        while median_bin < HISTOGRAM_MAX && seen < half {
            seen += histogram[median_bin];
            median_bin += 1;
        }
        let old = cut;
        cut = (fraction * median_bin as f64) as usize;
        if cut == old {
            break;
        }
    }
    (cut as f64 / scale).min(1e38)
}

#[derive(Debug, Clone, Copy)]
struct ClipGrid {
    clips: [f64; 8],
    low: [f64; 3],
    inverse_span: [f64; 3],
}

fn region_values(values: &[f64], dims: [usize; 3], lo: [usize; 3], hi: [usize; 3]) -> Vec<f64> {
    let [nx, ny, _] = dims;
    let mut output = Vec::new();
    for k in lo[2]..=hi[2] {
        for j in lo[1]..=hi[1] {
            for i in lo[0]..=hi[0] {
                output.push(values[i + nx * (j + ny * k)]);
            }
        }
    }
    output
}

fn gradual_clip_grid(
    values: &[f64],
    dims: [usize; 3],
    fraction: f64,
    fixed: f64,
) -> Result<ClipGrid> {
    let [nx, ny, nz] = dims;
    let (mut sum, mut weighted) = (0.0, [0.0; 3]);
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                let weight = values[i + nx * (j + ny * k)].abs();
                sum += weight;
                weighted[0] += weight * i as f64;
                weighted[1] += weight * j as f64;
                weighted[2] += weight * k as f64;
            }
        }
    }
    let center = if sum > 0.0 {
        weighted.map(|value| value / sum)
    } else {
        [
            0.5 * (nx - 1) as f64,
            0.5 * (ny - 1) as f64,
            0.5 * (nz - 1) as f64,
        ]
    };
    let center = center.map(|value| round_ties_even(value) as usize);
    let overlap = [nx, ny, nz].map(|size| round_ties_even(0.01 * size as f64).max(1.0) as usize);
    let lower: [usize; 3] = std::array::from_fn(|axis| center[axis].saturating_sub(overlap[axis]));
    let upper: [usize; 3] =
        std::array::from_fn(|axis| (center[axis] + overlap[axis]).min(dims[axis] - 1));
    let ends = dims.map(|size| size - 1);
    let floor = fixed / 3.0;
    let mut clips = [0.0; 8];
    for (octant, clip) in clips.iter_mut().enumerate() {
        let lo = std::array::from_fn(|axis| {
            if octant & (1 << axis) == 0 {
                0
            } else {
                lower[axis]
            }
        });
        let hi = std::array::from_fn(|axis| {
            if octant & (1 << axis) == 0 {
                upper[axis]
            } else {
                ends[axis]
            }
        });
        *clip = clip_level(&region_values(values, dims, lo, hi), fraction)?.max(floor);
    }
    let low = std::array::from_fn(|axis| 0.5 * center[axis] as f64);
    let high: [f64; 3] = std::array::from_fn(|axis| 0.5 * (center[axis] + ends[axis]) as f64);
    let inverse_span = std::array::from_fn(|axis| {
        if high[axis] > low[axis] {
            1.0 / (high[axis] - low[axis])
        } else {
            0.0
        }
    });
    Ok(ClipGrid {
        clips,
        low,
        inverse_span,
    })
}

impl ClipGrid {
    fn at(self, coordinates: [usize; 3]) -> f64 {
        let high_weight: [f64; 3] = std::array::from_fn(|axis| {
            ((coordinates[axis] as f64 - self.low[axis]) * self.inverse_span[axis]).clamp(0.0, 1.0)
        });
        let low_weight = high_weight.map(|weight| 1.0 - weight);
        let mut value = 0.0;
        for octant in 0..8 {
            let weight = (0..3)
                .map(|axis| {
                    if octant & (1 << axis) == 0 {
                        low_weight[axis]
                    } else {
                        high_weight[axis]
                    }
                })
                .product::<f64>();
            value += self.clips[octant] * weight;
        }
        value
    }
}

/// Keep only the first largest six-connected component (`THD_mask_clust`).
/// Returns its voxel count.
#[doc(alias = "THD_mask_clust")]
pub fn keep_largest_component_6(mask: &mut [bool], dims: [usize; 3]) -> Result<usize> {
    validate_mask(mask, dims)?;
    let [nx, ny, nz] = dims;
    let mut visited = vec![false; mask.len()];
    let mut best = Vec::new();
    for start in 0..mask.len() {
        if !mask[start] || visited[start] {
            continue;
        }
        let mut component = Vec::new();
        let mut queue = VecDeque::from([start]);
        visited[start] = true;
        while let Some(index) = queue.pop_front() {
            component.push(index);
            let i = index % nx;
            let j = (index / nx) % ny;
            let k = index / (nx * ny);
            let neighbors = [
                (i.checked_sub(1), Some(j), Some(k)),
                ((i + 1 < nx).then_some(i + 1), Some(j), Some(k)),
                (Some(i), j.checked_sub(1), Some(k)),
                (Some(i), (j + 1 < ny).then_some(j + 1), Some(k)),
                (Some(i), Some(j), k.checked_sub(1)),
                (Some(i), Some(j), (k + 1 < nz).then_some(k + 1)),
            ];
            for (ni, nj, nk) in neighbors {
                let (Some(ni), Some(nj), Some(nk)) = (ni, nj, nk) else {
                    continue;
                };
                let neighbor = ni + nx * (nj + ny * nk);
                if mask[neighbor] && !visited[neighbor] {
                    visited[neighbor] = true;
                    queue.push_back(neighbor);
                }
            }
        }
        if component.len() > best.len() {
            best = component;
        }
    }
    mask.fill(false);
    for &index in &best {
        mask[index] = true;
    }
    Ok(best.len())
}

pub(crate) const NEIGHBORS_18: [[isize; 3]; 18] = [
    [-1, 0, 0],
    [1, 0, 0],
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, -1, 0],
    [-1, 1, 0],
    [1, -1, 0],
    [1, 1, 0],
    [-1, 0, -1],
    [-1, 0, 1],
    [1, 0, -1],
    [1, 0, 1],
    [0, -1, -1],
    [0, -1, 1],
    [0, 1, -1],
    [0, 1, 1],
];

fn count_neighbors_18_clamped(mask: &[bool], dims: [usize; 3], coordinates: [usize; 3]) -> usize {
    NEIGHBORS_18
        .iter()
        .filter(|offset| {
            let point: [usize; 3] = std::array::from_fn(|axis| {
                (coordinates[axis] as isize + offset[axis]).clamp(0, dims[axis] as isize - 1)
                    as usize
            });
            mask[point[0] + dims[0] * (point[1] + dims[1] * point[2])]
        })
        .count()
}

/// Peel weakly connected layers and restore peeled voxels neighboring the
/// survivor, matching `THD_mask_erodemany`.
pub fn peel_and_restore(
    mask: &mut [bool],
    dims: [usize; 3],
    layers: usize,
    threshold: usize,
) -> Result<()> {
    validate_mask(mask, dims)?;
    if layers == 0 || mask.len() < 27 {
        return Ok(());
    }
    let threshold = threshold.min(18);
    let mut peeled_at = vec![0_usize; mask.len()];
    for layer in 1..=layers {
        for index in 0..mask.len() {
            if !mask[index] {
                continue;
            }
            let coordinates = [
                index % dims[0],
                (index / dims[0]) % dims[1],
                index / (dims[0] * dims[1]),
            ];
            if count_neighbors_18_clamped(mask, dims, coordinates) < threshold {
                peeled_at[index] = layer;
            }
        }
        for (selected, &peeled) in mask.iter_mut().zip(&peeled_at) {
            if peeled != 0 {
                *selected = false;
            }
        }
    }
    for layer in (1..=layers).rev() {
        let minimum = usize::from(layer != layers);
        let mut restore = vec![false; mask.len()];
        for index in 0..mask.len() {
            if peeled_at[index] < layer || mask[index] {
                continue;
            }
            let coordinates = [
                index % dims[0],
                (index / dims[0]) % dims[1],
                index / (dims[0] * dims[1]),
            ];
            restore[index] = count_neighbors_18_clamped(mask, dims, coordinates) > minimum;
        }
        for (selected, restore) in mask.iter_mut().zip(restore) {
            *selected |= restore;
        }
    }
    Ok(())
}

/// Fill zero voxels bracketed by selected voxels along any grid axis, matching
/// one call to `THD_mask_fillin_once`. Returns the number filled.
pub fn fill_axis_gaps_once(mask: &mut [bool], dims: [usize; 3], radius: usize) -> Result<usize> {
    validate_mask(mask, dims)?;
    if radius == 0 {
        return Ok(0);
    }
    let reach: [usize; 3] = std::array::from_fn(|axis| radius.min((dims[axis] - 1) / 2));
    let mut fill = vec![false; mask.len()];
    for k in reach[2]..dims[2] - reach[2] {
        for j in reach[1]..dims[1] - reach[1] {
            for i in reach[0]..dims[0] - reach[0] {
                let index = i + dims[0] * (j + dims[1] * k);
                if mask[index] {
                    continue;
                }
                let coordinates = [i, j, k];
                for axis in 0..3 {
                    if reach[axis] == 0 {
                        continue;
                    }
                    let bracketed = [false, true].into_iter().all(|positive| {
                        (1..=reach[axis]).any(|distance| {
                            let mut point = coordinates;
                            point[axis] = if positive {
                                point[axis] + distance
                            } else {
                                point[axis] - distance
                            };
                            mask[point[0] + dims[0] * (point[1] + dims[1] * point[2])]
                        })
                    });
                    if bracketed {
                        fill[index] = true;
                        break;
                    }
                }
            }
        }
    }
    let count = fill.iter().filter(|&&selected| selected).count();
    for (selected, fill) in mask.iter_mut().zip(fill) {
        *selected |= fill;
    }
    Ok(count)
}

fn fill_axis_gaps_completely(mask: &mut [bool], dims: [usize; 3], radius: usize) -> Result<usize> {
    let mut total = 0;
    loop {
        let filled = fill_axis_gaps_once(mask, dims, radius)?;
        total += filled;
        if filled == 0 {
            return Ok(total);
        }
    }
}

fn grow_exterior_through_low_values(
    exterior: &mut [bool],
    values: &[f64],
    dims: [usize; 3],
    clip: f64,
) -> usize {
    let [nx, ny, nz] = dims;
    let nxy = nx * ny;
    let top = 9999.9 * clip;
    let mut total = 0;
    loop {
        let mut added = 0;
        for k in 1..nz - 1 {
            for j in 1..ny - 1 {
                for i in 1..nx - 1 {
                    let index = i + nx * (j + ny * k);
                    if exterior[index] || (values[index] >= clip && values[index] <= top) {
                        continue;
                    }
                    if exterior[index - 1]
                        || exterior[index + 1]
                        || exterior[index - nx]
                        || exterior[index + nx]
                        || exterior[index - nxy]
                        || exterior[index + nxy]
                    {
                        exterior[index] = true;
                        added += 1;
                    }
                }
            }
        }
        total += added;
        if added == 0 {
            return total;
        }
    }
}

/// Automask a prepared three-dimensional image (`mri_automask_image`).
///
/// `values` normally comes from [`combine_frames`]. All three dimensions must
/// be at least two; AFNI's distinct 2D automask algorithm is intentionally not
/// selected implicitly by this 3D API.
pub fn automask_3d(
    values: &[f64],
    dims: [usize; 3],
    options: AutomaskOptions,
) -> Result<AutomaskResult> {
    validate_values(values, dims, "automask image")?;
    let options = options.validate()?;
    if dims.iter().any(|&size| size < 2) {
        return Err(Error::InvalidParameter {
            name: "automask dimensions".into(),
            reason: format!("the 3D algorithm needs every dimension >= 2, got {dims:?}"),
        });
    }
    let fixed = clip_level(values, options.clip_fraction)?;
    let grid = options
        .gradual
        .then(|| gradual_clip_grid(values, dims, options.clip_fraction, fixed))
        .transpose()?;
    let mut mask = vec![false; values.len()];
    let mut threshold_min = fixed;
    let mut threshold_max = fixed;
    for k in 0..dims[2] {
        for j in 0..dims[1] {
            for i in 0..dims[0] {
                let index = i + dims[0] * (j + dims[1] * k);
                let threshold = grid.map_or(fixed, |grid| grid.at([i, j, k]));
                threshold_min = threshold_min.min(threshold);
                threshold_max = threshold_max.max(threshold);
                mask[index] = values[index] >= threshold;
            }
        }
    }
    let initial_voxels = mask.iter().filter(|&&selected| selected).count();
    if initial_voxels == 0 {
        return Ok(AutomaskResult {
            mask,
            clip_level: fixed,
            threshold_range: (threshold_min, threshold_max),
            initial_voxels,
        });
    }

    keep_largest_component_6(&mut mask, dims)?;
    peel_and_restore(&mut mask, dims, options.peel_count, options.peel_threshold)?;
    keep_largest_component_6(&mut mask, dims)?;
    for _ in 0..3 {
        if fill_axis_gaps_once(&mut mask, dims, 1)? == 0 {
            break;
        }
    }
    if !options.cheap {
        let radius = [dims[0], dims[1], dims[2]]
            .into_iter()
            .map(|size| round_ties_even(0.016 * size as f64) as usize)
            .fold(1, usize::max);
        for current in 2..radius {
            fill_axis_gaps_once(&mut mask, dims, current)?;
        }
        fill_axis_gaps_completely(&mut mask, dims, radius)?;
        peel_and_restore(&mut mask, dims, 1, options.peel_threshold)?;
        keep_largest_component_6(&mut mask, dims)?;

        let mut exterior: Vec<bool> = mask.iter().map(|selected| !selected).collect();
        keep_largest_component_6(&mut exterior, dims)?;
        let clipped = if options.exterior_clip {
            grow_exterior_through_low_values(&mut exterior, values, dims, fixed)
        } else {
            0
        };
        mask = exterior.into_iter().map(|selected| !selected).collect();
        if clipped != 0 {
            peel_and_restore(&mut mask, dims, 1, options.peel_threshold)?;
            keep_largest_component_6(&mut mask, dims)?;
        }
    }
    Ok(AutomaskResult {
        mask,
        clip_level: fixed,
        threshold_range: (threshold_min, threshold_max),
        initial_voxels,
    })
}

/// Combine frames and run [`automask_3d`], the file-neutral equivalent of
/// `THD_automask` on a 3D+time dataset.
#[doc(alias = "THD_automask")]
pub fn automask_frames(
    frames: &[&[f64]],
    dims: [usize; 3],
    combination: FrameCombination,
    options: AutomaskOptions,
) -> Result<AutomaskResult> {
    automask_3d(&combine_frames(frames, dims, combination)?, dims, options)
}

fn keep_large_components_2d(mask: &mut [bool], dims: [usize; 2], fraction: f64) {
    let [nx, ny] = dims;
    let mut visited = vec![false; mask.len()];
    let mut components = Vec::new();
    for start in 0..mask.len() {
        if !mask[start] || visited[start] {
            continue;
        }
        let mut component = Vec::new();
        let mut queue = VecDeque::from([start]);
        visited[start] = true;
        while let Some(index) = queue.pop_front() {
            component.push(index);
            let i = index % nx;
            let j = index / nx;
            for neighbor in [
                i.checked_sub(1).map(|value| value + nx * j),
                (i + 1 < nx).then_some(i + 1 + nx * j),
                j.checked_sub(1).map(|value| i + nx * value),
                (j + 1 < ny).then_some(i + nx * (j + 1)),
            ]
            .into_iter()
            .flatten()
            {
                if mask[neighbor] && !visited[neighbor] {
                    visited[neighbor] = true;
                    queue.push_back(neighbor);
                }
            }
        }
        components.push(component);
    }
    let largest = components.iter().map(Vec::len).max().unwrap_or(0);
    let minimum = ((fraction * largest as f64) as usize).clamp(1, largest.max(1));
    mask.fill(false);
    for component in components
        .into_iter()
        .filter(|component| component.len() >= minimum)
    {
        for index in component {
            mask[index] = true;
        }
    }
}

fn count_neighbors_8_clamped(mask: &[bool], dims: [usize; 2], coordinates: [usize; 2]) -> usize {
    let [nx, ny] = dims;
    let mut count = 0;
    for dj in -1_isize..=1 {
        for di in -1_isize..=1 {
            if di == 0 && dj == 0 {
                continue;
            }
            let i = (coordinates[0] as isize + di).clamp(0, nx as isize - 1) as usize;
            let j = (coordinates[1] as isize + dj).clamp(0, ny as isize - 1) as usize;
            count += usize::from(mask[i + nx * j]);
        }
    }
    count
}

fn peel_and_restore_2d(mask: &mut [bool], dims: [usize; 2], layers: usize) {
    let mut peeled_at = vec![0_usize; mask.len()];
    for layer in 1..=layers {
        for index in 0..mask.len() {
            if mask[index]
                && count_neighbors_8_clamped(mask, dims, [index % dims[0], index / dims[0]]) < 6
            {
                peeled_at[index] = layer;
            }
        }
        for (selected, &peeled) in mask.iter_mut().zip(&peeled_at) {
            if peeled != 0 {
                *selected = false;
            }
        }
    }
    for layer in (1..=layers).rev() {
        let minimum = usize::from(layer != layers);
        let mut restore = vec![false; mask.len()];
        for index in 0..mask.len() {
            if peeled_at[index] >= layer && !mask[index] {
                restore[index] =
                    count_neighbors_8_clamped(mask, dims, [index % dims[0], index / dims[0]])
                        > minimum;
            }
        }
        for (selected, restore) in mask.iter_mut().zip(restore) {
            *selected |= restore;
        }
    }
}

/// AFNI's distinct two-dimensional automask (`mri_automask_image2D`).
///
/// Both dimensions must be at least 16. The image is converted to absolute
/// values, thresholded with [`clip_level`], peeled three times, and filtered
/// with AFNI's relative component-size rules.
pub fn automask_2d(values: &[f64], dims: [usize; 2], clip_fraction: f64) -> Result<AutomaskResult> {
    if dims[0] < 16 || dims[1] < 16 {
        return Err(Error::InvalidParameter {
            name: "2D automask dimensions".into(),
            reason: format!("both dimensions must be at least 16, got {dims:?}"),
        });
    }
    validate_values(values, [dims[0], dims[1], 1], "2D automask image")?;
    let absolute: Vec<f64> = values.iter().map(|value| value.abs()).collect();
    let clip = clip_level(&absolute, clip_fraction)?;
    let mut mask: Vec<bool> = absolute.iter().map(|&value| value >= clip).collect();
    let initial_voxels = mask.iter().filter(|&&selected| selected).count();
    if initial_voxels > 2 && initial_voxels != mask.len() {
        peel_and_restore_2d(&mut mask, dims, 3);
        keep_large_components_2d(&mut mask, dims, 0.5);
        mask.iter_mut().for_each(|selected| *selected = !*selected);
        keep_large_components_2d(&mut mask, dims, 0.9);
        mask.iter_mut().for_each(|selected| *selected = !*selected);
    }
    Ok(AutomaskResult {
        mask,
        clip_level: clip,
        threshold_range: (clip, clip),
        initial_voxels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_combinations_match_afni_definitions() {
        let a = [-2.0, 4.0];
        let b = [6.0, -8.0];
        assert_eq!(
            combine_frames(&[&a, &b], [2, 1, 1], FrameCombination::MeanAbsolute).unwrap(),
            vec![4.0, 6.0]
        );
        assert_eq!(
            combine_frames(&[&a, &b], [2, 1, 1], FrameCombination::MeanPositive).unwrap(),
            vec![3.0, 2.0]
        );
    }

    #[test]
    fn clip_level_has_afnis_small_image_and_scale_rules() {
        assert_eq!(clip_level(&vec![10.0; 222], 0.5).unwrap(), 0.0);
        let values: Vec<f64> = (1..=500).map(|value| value as f64).collect();
        let value = clip_level(&values, 0.5).unwrap();
        assert!(value > 0.0 && value < 500.0);
        let scaled_values: Vec<f64> = values.iter().map(|value| 2.5 * value).collect();
        let scaled = clip_level(&scaled_values, 0.5).unwrap();
        assert!((scaled / value - 2.5).abs() < 1e-12);
    }

    #[test]
    fn largest_component_uses_faces_and_keeps_first_tie() {
        let dims = [5, 3, 2];
        let mut mask = vec![false; 30];
        mask[0] = true;
        mask[1] = true;
        mask[3] = true;
        mask[4] = true;
        // A corner contact does not merge the components.
        mask[5 + 4] = true;
        assert_eq!(keep_largest_component_6(&mut mask, dims).unwrap(), 3);
        assert!(!mask[0] && mask[3] && mask[4] && mask[9]);
    }

    #[test]
    fn axis_gap_fill_is_simultaneous() {
        let dims = [7, 3, 3];
        let mut mask = vec![false; 63];
        let index = |i: usize, j: usize, k: usize| i + 7 * (j + 3 * k);
        mask[index(1, 1, 1)] = true;
        mask[index(3, 1, 1)] = true;
        mask[index(5, 1, 1)] = true;
        assert_eq!(fill_axis_gaps_once(&mut mask, dims, 1).unwrap(), 2);
        assert!(mask[index(2, 1, 1)] && mask[index(4, 1, 1)]);
    }

    #[test]
    fn automask_retains_a_bright_volume_and_rejects_bad_inputs() {
        let dims = [14, 14, 14];
        let mut image = vec![0.0; 14 * 14 * 14];
        for k in 3..10 {
            for j in 3..10 {
                for i in 3..10 {
                    image[i + 14 * (j + 14 * k)] = 20.0 + (i + j + k) as f64 * 0.01;
                }
            }
        }
        let result = automask_3d(
            &image,
            dims,
            AutomaskOptions {
                gradual: false,
                ..AutomaskOptions::default()
            },
        )
        .unwrap();
        assert!(result.clip_level > 0.0);
        assert!(result.mask[6 + 14 * (6 + 14 * 6)]);
        assert!(!result.mask[0]);
        assert!(automask_3d(&image[..100], dims, AutomaskOptions::default()).is_err());
        image[0] = f64::NAN;
        assert!(automask_3d(&image, dims, AutomaskOptions::default()).is_err());
    }

    #[test]
    fn two_dimensional_automask_uses_absolute_values() {
        let dims = [20, 20];
        let mut image = vec![0.0; 400];
        for j in 2..18 {
            for i in 2..18 {
                let value = 20.0 + 0.01 * (i + j) as f64;
                image[i + 20 * j] = if (i + j) % 2 == 0 { value } else { -value };
            }
        }
        let result = automask_2d(&image, dims, 0.5).unwrap();
        assert!(result.mask[10 + 20 * 10]);
        assert!(!result.mask[0]);
        assert!(automask_2d(&image[..100], dims, 0.5).is_err());
    }
}
