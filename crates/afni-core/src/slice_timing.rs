// PUBLIC DOMAIN NOTICE
//
// This file is part of afni-core, a United States Government Work (17 U.S.C.
// 105). It is in the public domain in the United States; outside the US,
// rights are waived under CC0 1.0. See LICENSE.

//! AFNI-compatible slice-time correction.
//!
//! This module implements the public `THD_dataset_tshift`/`3dTshift`
//! interpolation paths: each voxel series is linearly detrended, shifted with
//! the selected Fourier, polynomial, or weighted-sinc interpolator, clipped to
//! the detrended input range, and given its trend back.
//! File timing metadata stays in `afni-io`; this module accepts seconds and
//! caller-owned values explicitly.

use crate::column::{ColumnData, ValueMetadataPolicy};
use crate::dataset::Dataset;
use crate::domain::Domain;
use crate::error::{Error, Result};
use crate::numeric::ensure_finite;
use crate::signal::fourier_shift_zero_padded;

/// The common acquisition time to which every slice is shifted.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum SliceTimeReference {
    /// Mean of all supplied slice offsets, AFNI's default.
    #[default]
    Mean,
    /// An explicit offset in seconds. It must lie between the minimum and
    /// maximum slice offsets, like `3dTshift -tzero`.
    Offset(f64),
    /// The acquisition offset of one zero-based slice, like `3dTshift -slice`.
    Slice(usize),
}

/// Interpolation method used to shift each slice time series.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SliceTimeInterpolation {
    /// Zero-padded Fourier interpolation (`3dTshift -Fourier`), AFNI's default.
    #[default]
    Fourier,
    /// Two-point linear interpolation (`3dTshift -linear`).
    Linear,
    /// Four-point cubic interpolation (`3dTshift -cubic`).
    Cubic,
    /// Six-point quintic interpolation (`3dTshift -quintic`).
    Quintic,
    /// Eight-point heptic interpolation (`3dTshift -heptic`).
    Heptic,
    /// Ten-point tapered sinc interpolation (`3dTshift -wsinc5`).
    WeightedSinc5,
    /// Eighteen-point tapered sinc interpolation (`3dTshift -wsinc9`).
    WeightedSinc9,
}

/// Explicit controls for [`slice_time_correct_frames`] and
/// [`slice_time_correct_dataset`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SliceTimeOptions {
    /// Initial time points copied unchanged and excluded from detrending and
    /// interpolation (`3dTshift -ignore`). At least four points must remain.
    pub ignore: usize,
    /// Common acquisition time for the corrected slices.
    pub reference: SliceTimeReference,
    /// Interpolator used for fractional-sample shifts.
    pub interpolation: SliceTimeInterpolation,
}

/// Diagnostics describing one completed slice-time correction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliceTimeReport {
    /// Resolved common acquisition offset in seconds.
    pub reference_seconds: f64,
    /// Zero-padded transform length selected for Fourier interpolation. Other
    /// interpolation modes do not use this value.
    pub fft_len: usize,
    /// Number of slices whose fractional shift was at least AFNI's `0.001`
    /// sample cutoff.
    pub shifted_slices: usize,
}

fn voxel_count(dims: [usize; 3]) -> Result<usize> {
    if dims.contains(&0) {
        return Err(Error::Empty("slice-time volume dimensions".into()));
    }
    dims[0]
        .checked_mul(dims[1])
        .and_then(|count| count.checked_mul(dims[2]))
        .ok_or_else(|| Error::InvalidParameter {
            name: "slice-time dimensions".into(),
            reason: format!("{dims:?} voxels overflow usize"),
        })
}

fn fft_length_at_least(minimum: usize) -> Result<usize> {
    fn supported(mut value: usize) -> bool {
        if value % 2 != 0 {
            return false;
        }
        while value % 2 == 0 {
            value /= 2;
        }
        if value % 3 == 0 {
            value /= 3;
        }
        if value % 5 == 0 {
            value /= 5;
        }
        value == 1
    }

    let mut candidate = minimum.max(2);
    loop {
        if supported(candidate) {
            return Ok(candidate);
        }
        candidate = candidate
            .checked_add(1)
            .ok_or_else(|| Error::InvalidParameter {
                name: "slice-time FFT length".into(),
                reason: format!("no supported transform length at or above {minimum}"),
            })?;
    }
}

fn validate_and_reference(
    frame_count: usize,
    dims: [usize; 3],
    tr_seconds: f64,
    slice_offsets_seconds: &[f64],
    options: SliceTimeOptions,
) -> Result<(f64, usize)> {
    ensure_finite("slice-time TR", tr_seconds)?;
    if tr_seconds <= 0.0 {
        return Err(Error::InvalidParameter {
            name: "slice-time TR".into(),
            reason: format!("must be positive, got {tr_seconds}"),
        });
    }
    if slice_offsets_seconds.len() != dims[2] {
        return Err(Error::LengthMismatch {
            what: "slice offsets".into(),
            expected: dims[2],
            found: slice_offsets_seconds.len(),
        });
    }
    if frame_count < 4 || options.ignore > frame_count - 4 {
        return Err(Error::InvalidParameter {
            name: "slice-time ignored points".into(),
            reason: format!(
                "at least four of {frame_count} time points must remain, got ignore={}",
                options.ignore
            ),
        });
    }
    let mut minimum = f64::INFINITY;
    let mut maximum = f64::NEG_INFINITY;
    let mut sum = 0.0;
    for (slice, &offset) in slice_offsets_seconds.iter().enumerate() {
        ensure_finite(&format!("slice {slice} time offset"), offset)?;
        if offset < 0.0 || offset > tr_seconds {
            return Err(Error::InvalidParameter {
                name: "slice-time offset".into(),
                reason: format!("slice {slice} offset {offset} is outside 0..={tr_seconds}"),
            });
        }
        minimum = minimum.min(offset);
        maximum = maximum.max(offset);
        sum += offset;
    }
    if minimum >= maximum {
        return Err(Error::InvalidParameter {
            name: "slice-time offsets".into(),
            reason: "at least two different offsets are required".into(),
        });
    }
    let reference = match options.reference {
        SliceTimeReference::Mean => sum / slice_offsets_seconds.len() as f64,
        SliceTimeReference::Offset(offset) => {
            ensure_finite("slice-time reference", offset)?;
            if offset < minimum || offset > maximum {
                return Err(Error::InvalidParameter {
                    name: "slice-time reference".into(),
                    reason: format!("must be in {minimum}..={maximum}, got {offset}"),
                });
            }
            offset
        }
        SliceTimeReference::Slice(slice) => {
            *slice_offsets_seconds
                .get(slice)
                .ok_or(Error::IndexOutOfRange {
                    index: i64::try_from(slice).unwrap_or(i64::MAX),
                    len: dims[2],
                })?
        }
    };
    // AFNI chooses padding from the complete dataset length even when initial
    // points are ignored, then transforms only the retained suffix.
    let padded_minimum = frame_count
        .checked_add(4)
        .ok_or_else(|| Error::InvalidParameter {
            name: "slice-time frame count".into(),
            reason: format!("{frame_count} plus AFNI's four padding samples overflows usize"),
        })?;
    Ok((reference, fft_length_at_least(padded_minimum)?))
}

fn linear_detrend(values: &mut [f64]) -> (f64, f64) {
    let n = values.len() as f64;
    let sum: f64 = values.iter().sum();
    let weighted: f64 = values
        .iter()
        .enumerate()
        .map(|(index, value)| index as f64 * value)
        .sum();
    // Algebraically identical to AFNI's get_linear_trend.
    let f0 = 2.0 / (n + 1.0) / n * (2.0 * n * sum - 3.0 * weighted - sum);
    let f1 = -6.0 / (n * n - 1.0) / n * (-sum - 2.0 * weighted + n * sum);
    for (index, value) in values.iter_mut().enumerate() {
        *value -= f0 + index as f64 * f1;
    }
    (f0, f1)
}

fn sample_or_zero(values: &[f64], index: isize) -> f64 {
    usize::try_from(index)
        .ok()
        .and_then(|index| values.get(index))
        .copied()
        .unwrap_or(0.0)
}

fn lagrange_shift(values: &mut [f64], shift: f64, lower: isize, upper: isize) {
    let source_offset = -shift;
    let integer = source_offset.floor() as isize;
    if integer <= -(values.len() as isize) || integer >= values.len() as isize {
        values.fill(0.0);
        return;
    }
    let fraction = source_offset - integer as f64;
    let weights: Vec<f64> = (lower..=upper)
        .map(|node| {
            (lower..=upper)
                .filter(|&other| other != node)
                .map(|other| (fraction - other as f64) / (node - other) as f64)
                .product()
        })
        .collect();
    let input = values.to_vec();
    for (output_index, output) in values.iter_mut().enumerate() {
        let base = output_index as isize + integer;
        *output = (lower..=upper)
            .zip(&weights)
            .map(|(node, weight)| weight * sample_or_zero(&input, base + node))
            .sum();
    }
}

fn weighted_sinc(distance: f64, radius: usize) -> f64 {
    let absolute = distance.abs();
    let sinc = if absolute > 0.01 {
        (std::f64::consts::PI * distance).sin() / (std::f64::consts::PI * distance)
    } else {
        1.0 - 1.644_934_1 * distance * distance
    };
    let window_scale = if radius == 5 { 0.199_99 } else { 0.111_11 };
    let angle = std::f64::consts::PI * distance * window_scale;
    let window = 0.424_380_1 + 0.497_340_6 * angle.cos() + 0.078_279_3 * (2.0 * angle).cos();
    sinc * window
}

fn weighted_sinc_shift(values: &mut [f64], shift: f64, radius: usize) {
    let source_offset = -shift;
    let integer = source_offset.floor() as isize;
    if integer <= -(values.len() as isize) || integer >= values.len() as isize {
        values.fill(0.0);
        return;
    }
    let fraction = source_offset - integer as f64;
    let lower = 1 - radius as isize;
    let upper = radius as isize;
    let input = values.to_vec();
    for (output_index, output) in values.iter_mut().enumerate() {
        let base = output_index as isize + integer;
        *output = (lower..=upper)
            .map(|node| {
                weighted_sinc(fraction - node as f64, radius) * sample_or_zero(&input, base + node)
            })
            .sum();
    }
}

fn interpolate_shift(
    values: &mut [f64],
    fft_len: usize,
    shift: f64,
    interpolation: SliceTimeInterpolation,
) {
    match interpolation {
        SliceTimeInterpolation::Fourier => fourier_shift_zero_padded(values, fft_len, shift),
        SliceTimeInterpolation::Linear => lagrange_shift(values, shift, 0, 1),
        SliceTimeInterpolation::Cubic => lagrange_shift(values, shift, -1, 2),
        SliceTimeInterpolation::Quintic => lagrange_shift(values, shift, -2, 3),
        SliceTimeInterpolation::Heptic => lagrange_shift(values, shift, -3, 4),
        SliceTimeInterpolation::WeightedSinc5 => weighted_sinc_shift(values, shift, 5),
        SliceTimeInterpolation::WeightedSinc9 => weighted_sinc_shift(values, shift, 9),
    }
}

fn correct_series(
    values: &mut [f64],
    ignore: usize,
    fft_len: usize,
    shift: f64,
    interpolation: SliceTimeInterpolation,
) {
    if shift.abs() < 0.001 {
        return;
    }
    let shifted = &mut values[ignore..];
    let original_min = shifted.iter().copied().fold(f64::INFINITY, f64::min);
    let original_max = shifted.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (intercept, slope) = linear_detrend(shifted);
    let detrended_min = shifted.iter().copied().fold(f64::INFINITY, f64::min);
    let detrended_max = shifted.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    interpolate_shift(shifted, fft_len, shift, interpolation);
    for (index, value) in shifted.iter_mut().enumerate() {
        *value = value.clamp(detrended_min, detrended_max);
        *value += intercept + index as f64 * slope;
        *value = value.clamp(original_min, original_max);
    }
}

/// Correct frame-major volume data in place using an AFNI `3dTshift`
/// interpolation mode.
///
/// Every frame must contain `nx * ny * nz` finite values in AFNI voxel order
/// (`i + nx * (j + ny * k)`). Validation of all input finishes before any
/// frame is changed.
pub fn slice_time_correct_frames(
    frames: &mut [Vec<f64>],
    dims: [usize; 3],
    tr_seconds: f64,
    slice_offsets_seconds: &[f64],
    options: SliceTimeOptions,
) -> Result<SliceTimeReport> {
    let voxels = voxel_count(dims)?;
    let (reference, fft_len) = validate_and_reference(
        frames.len(),
        dims,
        tr_seconds,
        slice_offsets_seconds,
        options,
    )?;
    for (frame, values) in frames.iter().enumerate() {
        if values.len() != voxels {
            return Err(Error::LengthMismatch {
                what: format!("slice-time frame {frame}"),
                expected: voxels,
                found: values.len(),
            });
        }
        for (voxel, &value) in values.iter().enumerate() {
            ensure_finite(&format!("slice-time frame {frame} voxel {voxel}"), value)?;
        }
    }

    let slice_voxels = dims[0] * dims[1];
    let shifts: Vec<f64> = slice_offsets_seconds
        .iter()
        .map(|offset| (offset - reference) / tr_seconds)
        .collect();
    let shifted_slices = shifts.iter().filter(|shift| shift.abs() >= 0.001).count();
    let mut series = vec![0.0; frames.len()];
    for (slice, &shift) in shifts.iter().enumerate() {
        if shift.abs() < 0.001 {
            continue;
        }
        for within_slice in 0..slice_voxels {
            let voxel = slice * slice_voxels + within_slice;
            for (sample, frame) in frames.iter().enumerate() {
                series[sample] = frame[voxel];
            }
            correct_series(
                &mut series,
                options.ignore,
                fft_len,
                shift,
                options.interpolation,
            );
            for (frame, &value) in frames.iter_mut().zip(&series) {
                frame[voxel] = value;
            }
        }
    }
    Ok(SliceTimeReport {
        reference_seconds: reference,
        fft_len,
        shifted_slices,
    })
}

/// Return a corrected dense volume time-series dataset.
///
/// The dataset TR supplies the sampling interval. Temporal columns become
/// `f64`, retain their labels and roles, and discard value-derived metadata.
/// Non-temporal columns are preserved unchanged. The returned time origin is
/// the resolved reference offset, matching modern `3dTshift` output metadata.
#[doc(alias = "THD_dataset_tshift")]
pub fn slice_time_correct_dataset(
    dataset: &Dataset,
    slice_offsets_seconds: &[f64],
    options: SliceTimeOptions,
) -> Result<(Dataset, SliceTimeReport)> {
    if dataset.is_sparse() {
        return Err(Error::InvalidParameter {
            name: "slice-time dataset".into(),
            reason: "slice-time correction requires a dense volume".into(),
        });
    }
    let Domain::Volume(domain) = dataset.domain() else {
        return Err(Error::InvalidParameter {
            name: "slice-time dataset".into(),
            reason: "slice-time correction requires a volume domain".into(),
        });
    };
    let view = dataset.time_series()?;
    let tr = view
        .time_step_seconds()
        .ok_or_else(|| Error::InvalidParameter {
            name: "slice-time dataset TR".into(),
            reason: "the dataset has no time step".into(),
        })?;
    let indices: Vec<usize> = view.column_indices().collect();
    let mut frames: Vec<Vec<f64>> = indices
        .iter()
        .map(|&column| {
            (0..dataset.row_count())
                .map(|row| {
                    dataset.columns()[column]
                        .values()
                        .get_f64(row)
                        .expect("time-series view validated numeric values")
                })
                .collect()
        })
        .collect();
    let report = slice_time_correct_frames(
        &mut frames,
        domain.dims(),
        tr,
        slice_offsets_seconds,
        options,
    )?;
    let mut columns = dataset.columns().to_vec();
    for (&column, values) in indices.iter().zip(frames) {
        columns[column] = columns[column].with_values(
            ColumnData::Float64(values),
            ValueMetadataPolicy::DiscardValueMetadata,
        )?;
    }
    let corrected = dataset
        .replace_columns(columns)?
        .with_time_start_seconds(Some(report.reference_seconds))?;
    Ok((corrected, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::column::{ColumnRole, DataColumn};
    use crate::dataset::DatasetKind;
    use crate::domain::{Domain, VolumeDomain};

    fn frames(dims: [usize; 3], count: usize) -> Vec<Vec<f64>> {
        (0..count)
            .map(|time| {
                (0..dims.into_iter().product())
                    .map(|voxel| {
                        20.0 + 0.1 * time as f64 + (0.4 * time as f64 + 0.07 * voxel as f64).sin()
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn validation_is_atomic_and_reference_modes_resolve() {
        let dims = [2, 2, 3];
        let original = frames(dims, 12);
        let mut bad = original.clone();
        bad[3][2] = f64::NAN;
        assert!(slice_time_correct_frames(
            &mut bad,
            dims,
            2.0,
            &[0.0, 0.5, 1.0],
            SliceTimeOptions::default()
        )
        .is_err());
        assert!(bad[0].iter().zip(&original[0]).all(|(a, b)| a == b));

        let mut by_slice = original.clone();
        let report = slice_time_correct_frames(
            &mut by_slice,
            dims,
            2.0,
            &[0.0, 0.5, 1.0],
            SliceTimeOptions {
                ignore: 2,
                reference: SliceTimeReference::Slice(1),
                ..SliceTimeOptions::default()
            },
        )
        .unwrap();
        assert_eq!(report.reference_seconds, 0.5);
        assert_eq!(report.shifted_slices, 2);
        assert!(by_slice.iter().take(2).zip(&original).all(|(a, b)| a == b));
        // The reference slice is copied exactly.
        for (actual, expected) in by_slice.iter().zip(&original) {
            assert_eq!(&actual[4..8], &expected[4..8]);
        }
    }

    #[test]
    fn dataset_wrapper_preserves_shape_and_updates_time_origin() {
        let dims = [2, 2, 3];
        let input = frames(dims, 10);
        let columns = input
            .iter()
            .enumerate()
            .map(|(time, values)| {
                DataColumn::new(
                    format!("t{time}"),
                    ColumnRole::TimePoint,
                    ColumnData::Float64(values.clone()),
                )
                .unwrap()
            })
            .collect();
        let dataset = Dataset::dense(
            DatasetKind::TimeSeries,
            Domain::Volume(VolumeDomain::new(None, dims, None).unwrap()),
            columns,
        )
        .unwrap()
        .with_time_step_seconds(Some(2.0))
        .unwrap();
        let (corrected, report) =
            slice_time_correct_dataset(&dataset, &[0.0, 0.5, 1.0], SliceTimeOptions::default())
                .unwrap();
        assert_eq!(corrected.columns().len(), 10);
        assert_eq!(corrected.row_count(), 12);
        assert_eq!(corrected.time_step_seconds(), Some(2.0));
        assert_eq!(corrected.time_start_seconds(), Some(0.5));
        assert_eq!(report.reference_seconds, 0.5);
    }
}
