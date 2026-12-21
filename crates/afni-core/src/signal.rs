// PUBLIC DOMAIN NOTICE
//
// This file is part of afni-core, which was written by employees of the United
// States Government (National Institutes of Health) as part of their official
// duties. It is a "United States Government Work" (17 U.S.C. 105) and is in the
// public domain; outside the US, rights are waived under CC0 1.0. See LICENSE.
//
// ---------------------------------------------------------------------------
// WHAT THIS FILE IS
//
// The generic signal operations behind AFNI's resting-state correlation tools,
// with no knowledge of surfaces, seeds or files:
//
// * least-squares and robust L1 detrending (`Detrend` and `detrend_l1`),
// * polynomial and Fourier nuisance regressors (`legendre_basis` and
//   `trigonometric_basis`, AFNI's `THD_build_polyref`/`THD_build_trigref`),
// * nine-point local median/MAD despiking (`despike9`),
// * projecting regressors ("orts") out of a series (`OrtProjector`),
// * L2 normalization (`normalize_l2`, AFNI's `THD_normalize`),
// * an FFT bandpass with orts, exactly as `THD_bandpass_vectors` does it
//   (`bandpass_vectors`), including the number of degrees of freedom it removes.
//
// HOW IT RELATES TO THE REST OF THE CRATE
//
// * `instacorr.rs` builds the seed-correlation pipeline from these pieces; this
//   file knows nothing about correlation.
// * There is no dependency: the FFT here is a small radix-2 / Bluestein
//   implementation (any length), written for clarity and checked against AFNI's
//   own `1dBandpass` in tests/signal_conformance.rs.
//
// WHAT IS EXACT, AND WHAT IS NOT
//
// The arithmetic follows AFNI step by step: the same FFT length (the series length
// rounded up to an even number), the same band indices (computed in 32-bit float
// like AFNI, ties to even), the same edge taper (0.5, or 0.05 when orts are removed),
// the 0 and Nyquist frequencies always dropped, filtered orts projected out, and the
// same count of removed degrees of freedom. AFNI computes in `f32` and this crate in
// `f64`, so results agree to about 1e-5 relative, not bit for bit.
//
// Differences on purpose (see the roadmap log):
// * Bad input is an error. AFNI quietly substitutes a time step of 1.0 for a
//   non-positive one and, for `ftop <= fbot`, assigns the value to `fbot` (a typo in
//   thd_bandpass.c that turns the call into a low-pass).
// * Orts are projected out by orthonormalizing them (modified Gram-Schmidt, dropping
//   directions smaller than 1e-8 of the column) instead of AFNI's SVD pseudo-inverse
//   with the same 1e-8 cutoff; the two agree for any sensible set of regressors.
// ---------------------------------------------------------------------------

//! Generic signal operations: nuisance bases, detrending, despiking, spectra,
//! and FFT bandpass.

use crate::error::{Error, Result};
use crate::numeric::{ensure_finite, narrow_to_f32, NonFinitePolicy};

/// AFNI's `ICOR_MAX_FTOP`: a top frequency at or above this means "no upper limit"
/// (a high-pass filter).
pub const MAX_FTOP_HZ: f64 = 99_999.0;

/// The shortest series AFNI will bandpass.
pub const MIN_BANDPASS_SAMPLES: usize = 9;

// ---------------------------------------------------------------------------
// Legendre polynomials and detrending
// ---------------------------------------------------------------------------

/// The Legendre polynomial of order `m` at `x` (the recurrence
/// `k P_k = (2k-1) x P_{k-1} - (k-1) P_{k-2}`).
pub fn legendre(x: f64, m: usize) -> f64 {
    match m {
        0 => 1.0,
        1 => x,
        _ => {
            let (mut p0, mut p1) = (1.0, x);
            for k in 2..=m {
                let kf = k as f64;
                let next = ((2.0 * kf - 1.0) * x * p1 - (kf - 1.0) * p0) / kf;
                p0 = p1;
                p1 = next;
            }
            p1
        }
    }
}

/// `count` Legendre polynomial regressors of orders `0..count` sampled at `len`
/// equally spaced points over `[-1, 1]` (AFNI's `THD_build_polyref`). Errors unless
/// `count >= 1` and `len > count`.
#[doc(alias = "THD_build_polyref")]
pub fn legendre_basis(count: usize, len: usize) -> Result<Vec<Vec<f64>>> {
    if count < 1 || len <= count {
        return Err(Error::InvalidParameter {
            name: "Legendre basis".into(),
            reason: format!("{count} regressors need more than {count} samples, got {len}"),
        });
    }
    let step = 2.0 / (len as f64 - 1.0);
    Ok((0..count)
        .map(|order| {
            (0..len)
                .map(|k| legendre(step * k as f64 - 1.0, order))
                .collect()
        })
        .collect())
}

/// AFNI's polynomial-plus-Fourier nuisance basis (`THD_build_trigref`).
///
/// The first three rows are a constant, a centered linear term, and its
/// square. They are followed by sine/cosine pairs for frequencies
/// `1..=harmonics`, for a total of `2 * harmonics + 3` rows. As in AFNI, the
/// basis is rejected unless there are more samples than regressors.
#[doc(alias = "THD_build_trigref")]
pub fn trigonometric_basis(harmonics: usize, len: usize) -> Result<Vec<Vec<f64>>> {
    let count = harmonics
        .checked_mul(2)
        .and_then(|n| n.checked_add(3))
        .ok_or_else(|| Error::InvalidParameter {
            name: "trigonometric basis order".into(),
            reason: format!("{harmonics} is too large"),
        })?;
    if len <= count {
        return Err(Error::InvalidParameter {
            name: "trigonometric basis".into(),
            reason: format!("{count} regressors need more than {count} samples, got {len}"),
        });
    }

    let midpoint = 0.5 * (len as f64 - 1.0);
    let linear_scale = 2.0 / len as f64;
    let mut basis = Vec::with_capacity(count);
    basis.push(vec![1.0; len]);
    basis.push(
        (0..len)
            .map(|sample| (sample as f64 - midpoint) * linear_scale)
            .collect(),
    );
    basis.push(
        (0..len)
            .map(|sample| {
                let centered = sample as f64 - midpoint;
                centered * centered * linear_scale * linear_scale
            })
            .collect(),
    );
    for harmonic in 1..=harmonics {
        let frequency = 2.0 * std::f64::consts::PI * harmonic as f64 / len as f64;
        basis.push(
            (0..len)
                .map(|sample| (frequency * sample as f64).sin())
                .collect(),
        );
        basis.push(
            (0..len)
                .map(|sample| (frequency * sample as f64).cos())
                .collect(),
        );
    }
    Ok(basis)
}

/// What trend to remove before filtering (AFNI's `qdet`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Detrend {
    /// Nothing.
    None,
    /// Subtract the mean.
    Mean,
    /// Subtract the least-squares line.
    Linear,
    /// Subtract the least-squares quadratic.
    #[default]
    Quadratic,
    /// Subtract the least-squares cubic (`THD_cubic_detrend`).
    Cubic,
}

impl Detrend {
    /// The polynomial degree removed, if any.
    fn degree(self) -> Option<usize> {
        match self {
            Self::None => Option::None,
            Self::Mean => Some(0),
            Self::Linear => Some(1),
            Self::Quadratic => Some(2),
            Self::Cubic => Some(3),
        }
    }

    /// The shortest series AFNI detrends: below it the series is left alone (a mean
    /// needs 2 points, a line 3, a quadratic 4).
    fn min_len(self) -> usize {
        match self {
            Self::None => usize::MAX,
            Self::Mean => 2,
            Self::Linear => 3,
            Self::Quadratic => 4,
            Self::Cubic => 5,
        }
    }

    /// Remove the trend from `values` in place, as AFNI's `THD_const_detrend`,
    /// `THD_linear_detrend`, `THD_quadratic_detrend`, and
    /// `THD_cubic_detrend` do (a least-squares
    /// polynomial fit in the sample index). Series shorter than the minimum are
    /// left untouched, like AFNI.
    pub fn apply(self, values: &mut [f64]) {
        let Some(degree) = self.degree() else { return };
        if values.len() < self.min_len() {
            return;
        }
        // Projecting out an orthonormal basis of the polynomials is the same least
        // squares fit (and stays accurate for long series).
        let basis = orthonormal_basis(
            &legendre_basis(degree + 1, values.len()).expect("length checked above"),
            1e-8,
        );
        project_out(values, &basis);
    }
}

/// Diagnostics from [`detrend_l1`].
#[derive(Debug, Clone, PartialEq)]
pub struct L1DetrendReport {
    /// Coefficients for polynomial terms first, followed by the supplied orts.
    pub coefficients: Vec<f64>,
    /// Minimum sum of absolute residuals reported by AFNI's L1 solver.
    pub absolute_error: f64,
    /// Number of simplex pivots used by the fit.
    pub iterations: usize,
}

fn checked_f32(name: &str, value: f64) -> Result<f32> {
    ensure_finite(name, value)?;
    let narrowed = narrow_to_f32(value);
    if narrowed.is_finite() {
        Ok(narrowed)
    } else {
        Err(Error::InvalidParameter {
            name: name.into(),
            reason: format!("{value} is outside the finite f32 range used by AFNI"),
        })
    }
}

fn cl1_unconstrained(data: &[f32], references: &[Vec<f32>]) -> Result<(Vec<f32>, f32, usize)> {
    let k = data.len();
    let n = references.len();
    let n1 = n + 1;
    let n2 = n + 2;
    let klm1 = k + 1;
    let klm2 = k + 2;
    let rows = k + 3;
    let cols = n + 3;
    let at = |row: usize, column: usize| column * rows + row;
    let mut q = vec![0.0_f32; rows * cols];

    for (column, reference) in references.iter().enumerate() {
        for (row, &value) in reference.iter().enumerate() {
            q[at(row + 1, column + 1)] = value;
        }
    }
    for (row, &value) in data.iter().enumerate() {
        q[at(row + 1, n1)] = value;
    }
    for column in 1..=n {
        q[at(klm2, column)] = column as f32;
    }
    for row in 1..=k {
        q[at(row, n2)] = (n + row) as f32;
        if q[at(row, n1)] < 0.0 {
            for column in 1..=n2 {
                q[at(row, column)] = -q[at(row, column)];
            }
        }
    }

    // This is the unconstrained K-by-N specialization of AFNI's cl1_fort,
    // retaining its f32 arithmetic, pivot order, tolerance, and iteration cap.
    let tolerance = 0.0001_f32;
    let maximum_iterations = 11 * k;
    let mut iterations = 0;
    let mut force_model_columns = true;

    for column in 1..=n1 {
        let mut sum = 0.0_f64;
        for row in 1..=k {
            let label = q[at(row, n2)] as isize;
            let cost = if label.unsigned_abs() > n { 1.0 } else { 0.0 };
            sum += f64::from(q[at(row, column)]) * cost;
        }
        q[at(klm1, column)] = sum as f32;
    }

    loop {
        let mut largest = 0.0_f32;
        let mut entering = None;
        for column in 1..=n {
            let marginal = q[at(klm1, column)];
            let signed_label = q[at(klm2, column)] as isize;
            let label = signed_label.unsigned_abs();
            let two_sided_cost = if label > n { 2.0 } else { 0.0 };
            let (positive, negative) = if signed_label > 0 {
                (marginal, -marginal - two_sided_cost)
            } else {
                (-marginal - two_sided_cost, marginal)
            };
            if !(force_model_columns && label > n) {
                if positive > largest {
                    largest = positive;
                    entering = Some(column);
                }
                if negative > largest {
                    largest = negative;
                    entering = Some(column);
                }
            }
        }

        if largest <= tolerance {
            if force_model_columns {
                force_model_columns = false;
                continue;
            }
            break;
        }
        let entering = entering.expect("a positive marginal cost selected a column");
        if q[at(klm1, entering)] != largest {
            for row in 1..=klm2 {
                q[at(row, entering)] = -q[at(row, entering)];
            }
            q[at(klm1, entering)] = largest;
        }

        let mut candidates: Vec<(f32, usize)> = (1..=k)
            .filter_map(|row| {
                let value = q[at(row, entering)];
                (value > tolerance).then(|| (q[at(row, n1)] / value, row))
            })
            .collect();
        let (leaving, pivot) = loop {
            if candidates.is_empty() {
                return Err(Error::NoSolution(
                    "AFNI L1 regression terminated because no stable pivot remained".into(),
                ));
            }
            let mut selected = 0;
            for index in 1..candidates.len() {
                if candidates[index].0 < candidates[selected].0 {
                    selected = index;
                }
            }
            let (_, row) = candidates.swap_remove(selected);
            let pivot = q[at(row, entering)];
            let label = (q[at(row, n2)] as isize).unsigned_abs();
            let two_sided_cost = if label > n { 2.0 } else { 0.0 };
            if q[at(klm1, entering)] - pivot * two_sided_cost <= tolerance {
                break (row, pivot);
            }
            for column in 1..=n1 {
                let value = q[at(row, column)];
                q[at(klm1, column)] -= value * two_sided_cost;
                q[at(row, column)] = -value;
            }
            q[at(row, n2)] = -q[at(row, n2)];
        };

        if iterations >= maximum_iterations {
            return Err(Error::NoSolution(format!(
                "AFNI L1 regression exceeded its {maximum_iterations}-pivot limit"
            )));
        }
        iterations += 1;
        for column in 1..=n1 {
            if column != entering {
                q[at(leaving, column)] /= pivot;
            }
        }
        for column in 1..=n1 {
            if column == entering {
                continue;
            }
            let multiple = -q[at(leaving, column)];
            for row in 1..=klm1 {
                if row != leaving {
                    q[at(row, column)] += multiple * q[at(row, entering)];
                }
            }
        }
        let negative_pivot = -pivot;
        for row in 1..=klm1 {
            if row != leaving {
                q[at(row, entering)] /= negative_pivot;
            }
        }
        q[at(leaving, entering)] = 1.0 / pivot;
        let old_label = q[at(leaving, n2)];
        q[at(leaving, n2)] = q[at(klm2, entering)];
        q[at(klm2, entering)] = old_label;
    }

    let mut coefficients = vec![0.0_f32; n];
    let mut absolute_error = 0.0_f64;
    for row in 1..=k {
        let signed_label = q[at(row, n2)] as isize;
        let sign = if signed_label > 0 { 1.0 } else { -1.0 };
        let label = signed_label.unsigned_abs();
        if label <= n {
            coefficients[label - 1] = sign * q[at(row, n1)];
        } else if label <= n + k {
            absolute_error += f64::from(q[at(row, n1)]);
        }
    }
    Ok((coefficients, absolute_error as f32, iterations))
}

/// Robustly remove a polynomial trend and optional nuisance regressors using
/// AFNI's `THD_generic_detrend_L1` algorithm.
///
/// Polynomial terms use Legendre orders `0..=degree`; pass `None` to fit only
/// the supplied `orts`. Coefficients are returned in that same order. AFNI's
/// Barrodale–Roberts simplex is reproduced in `f32`, including its `1e-4`
/// pivot tolerance and iteration limit. Validation completes before `values`
/// is changed.
#[doc(alias = "THD_generic_detrend_L1")]
pub fn detrend_l1(
    values: &mut [f64],
    polynomial_degree: Option<usize>,
    orts: &[Vec<f64>],
) -> Result<L1DetrendReport> {
    if values.len() <= 1 {
        return Err(Error::InvalidParameter {
            name: "L1 detrending samples".into(),
            reason: format!("needs at least 2 samples, got {}", values.len()),
        });
    }
    let polynomial_count = match polynomial_degree {
        Some(degree) => degree
            .checked_add(1)
            .ok_or_else(|| Error::InvalidParameter {
                name: "L1 polynomial degree".into(),
                reason: "is too large".into(),
            })?,
        None => 0,
    };
    let reference_count =
        polynomial_count
            .checked_add(orts.len())
            .ok_or_else(|| Error::InvalidParameter {
                name: "L1 reference count".into(),
                reason: "overflows usize".into(),
            })?;
    if reference_count == 0 || reference_count >= values.len() - 1 {
        return Err(Error::InvalidParameter {
            name: "L1 reference count".into(),
            reason: format!(
                "must be between 1 and samples - 2, got {reference_count} references for {} samples",
                values.len()
            ),
        });
    }

    let data: Vec<f32> = values
        .iter()
        .enumerate()
        .map(|(index, &value)| checked_f32(&format!("L1 sample {index}"), value))
        .collect::<Result<_>>()?;
    let midpoint = 0.5_f32 * (values.len() as f32 - 1.0);
    let scale = 1.0_f32 / midpoint;
    let mut references = Vec::with_capacity(reference_count);
    for order in 0..polynomial_count {
        references.push(
            (0..values.len())
                .map(|sample| {
                    narrow_to_f32(legendre(
                        f64::from(scale * (sample as f32 - midpoint)),
                        order,
                    ))
                })
                .collect(),
        );
    }
    for (ort_index, ort) in orts.iter().enumerate() {
        if ort.len() != values.len() {
            return Err(Error::LengthMismatch {
                what: format!("L1 ort {ort_index}"),
                expected: values.len(),
                found: ort.len(),
            });
        }
        let converted: Vec<f32> = ort
            .iter()
            .enumerate()
            .map(|(sample, &value)| {
                checked_f32(&format!("L1 ort {ort_index} sample {sample}"), value)
            })
            .collect::<Result<_>>()?;
        if converted.iter().all(|&value| value == 0.0) {
            return Err(Error::InvalidParameter {
                name: format!("L1 ort {ort_index}"),
                reason: "must not be identically zero".into(),
            });
        }
        references.push(converted);
    }

    let (coefficients, absolute_error, iterations) = cl1_unconstrained(&data, &references)?;
    let mut residuals = data;
    for (sample, residual) in residuals.iter_mut().enumerate() {
        for (coefficient, reference) in coefficients.iter().zip(&references) {
            *residual -= coefficient * reference[sample];
        }
    }
    for (value, residual) in values.iter_mut().zip(residuals) {
        *value = f64::from(residual);
    }
    Ok(L1DetrendReport {
        coefficients: coefficients.into_iter().map(f64::from).collect(),
        absolute_error: f64::from(absolute_error),
        iterations,
    })
}

/// Fit the same robust trend as [`detrend_l1`] without changing the samples.
///
/// This is the typed equivalent of passing a negative sample count to
/// `THD_generic_detrend_L1` to request coefficients without subtraction.
pub fn fit_l1_trend(
    values: &[f64],
    polynomial_degree: Option<usize>,
    orts: &[Vec<f64>],
) -> Result<L1DetrendReport> {
    let mut working = values.to_vec();
    detrend_l1(&mut working, polynomial_degree, orts)
}

// ---------------------------------------------------------------------------
// Local despiking
// ---------------------------------------------------------------------------

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len() % 2 == 0 {
        0.5 * (values[middle - 1] + values[middle])
    } else {
        values[middle]
    }
}

/// Replace isolated outliers using AFNI's nine-point local median rule
/// (`THD_despike9`) and return the number replaced.
///
/// Each sample is compared with the median of a centered nine-sample window;
/// the first and last four samples use the first and last complete window.
/// The threshold is `6.789` times the median of the windows' median absolute
/// deviations. Series shorter than nine samples and series whose global local
/// MAD is zero are left unchanged, matching AFNI. Non-finite samples are
/// rejected before anything is changed. Arithmetic is `f64`, so the result is
/// numerically equivalent rather than bit-identical to AFNI's `f32`.
#[doc(alias = "THD_despike9")]
pub fn despike9(values: &mut [f64]) -> Result<usize> {
    for (sample, &value) in values.iter().enumerate() {
        ensure_finite(&format!("despike sample {sample}"), value)?;
    }
    if values.len() < 9 {
        return Ok(0);
    }
    let len = values.len();
    let mut medians = Vec::with_capacity(len);
    let mut deviations = Vec::with_capacity(len);
    for sample in 0..len {
        let start = sample.saturating_sub(4).min(len - 9);
        let mut window = values[start..start + 9].to_vec();
        let local_median = median(&mut window);
        window
            .iter_mut()
            .for_each(|value| *value = (*value - local_median).abs());
        medians.push(local_median);
        deviations.push(median(&mut window));
    }
    let threshold = 6.789 * median(&mut deviations);
    ensure_finite("despike threshold", threshold)?;
    if threshold <= 0.0 {
        return Ok(0);
    }
    let mut replaced = 0;
    for (value, &local_median) in values.iter_mut().zip(&medians) {
        if (*value - local_median).abs() > threshold {
            *value = local_median;
            replaced += 1;
        }
    }
    Ok(replaced)
}

/// Summary returned by [`despike9_rows`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DespikeReport {
    /// Number of rows in which at least one sample was replaced.
    pub affected_rows: usize,
    /// Total number of replaced samples across all rows.
    pub replaced_samples: usize,
}

/// Apply [`despike9`] to each row, corresponding to AFNI's
/// `THD_vectim_despike9` without the `MRI_vectim` container.
pub fn despike9_rows(rows: &mut [Vec<f64>]) -> Result<DespikeReport> {
    // Validate the entire collection first so an error cannot leave earlier
    // rows changed and later rows untouched.
    for (row, values) in rows.iter().enumerate() {
        for (sample, &value) in values.iter().enumerate() {
            ensure_finite(&format!("despike row {row} sample {sample}"), value)?;
        }
    }
    let mut report = DespikeReport::default();
    for row in rows {
        let replaced = despike9(row)?;
        if replaced != 0 {
            report.affected_rows += 1;
            report.replaced_samples += replaced;
        }
    }
    Ok(report)
}

// ---------------------------------------------------------------------------
// Orts
// ---------------------------------------------------------------------------

/// Modified Gram-Schmidt: an orthonormal basis for the span of `columns`. A column
/// whose part outside the span so far is smaller than `relative_tolerance` times its
/// own length adds nothing and is dropped.
fn orthonormal_basis(columns: &[Vec<f64>], relative_tolerance: f64) -> Vec<Vec<f64>> {
    let mut basis: Vec<Vec<f64>> = Vec::new();
    // Like a pseudo-inverse, judge "negligible" against the LARGEST column, so a
    // column that a filter has reduced to rounding noise is dropped instead of being
    // blown up to unit length.
    let scale = columns.iter().map(|c| norm(c)).fold(0.0_f64, f64::max);
    for column in columns {
        let original = scale;
        if original == 0.0 {
            continue;
        }
        let mut v = column.clone();
        // Subtract the parts along the basis so far; do it twice, which keeps the
        // basis orthogonal to machine precision even for awkward columns.
        for _ in 0..2 {
            project_out(&mut v, &basis);
        }
        let n = norm(&v);
        if n > relative_tolerance * original {
            v.iter_mut().for_each(|x| *x /= n);
            basis.push(v);
        }
    }
    basis
}

fn norm(v: &[f64]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

/// Subtract from `values` its components along each (orthonormal) basis vector.
fn project_out(values: &mut [f64], basis: &[Vec<f64>]) {
    for b in basis {
        let w: f64 = values.iter().zip(b).map(|(x, y)| x * y).sum();
        values.iter_mut().zip(b).for_each(|(x, y)| *x -= w * y);
    }
}

/// Removes the part of a series that lies in the span of some regressors (orts):
/// ordinary least squares, `y - X (X'X)^-1 X' y`.
#[derive(Debug, Clone, PartialEq)]
pub struct OrtProjector {
    basis: Vec<Vec<f64>>,
    len: usize,
}

impl OrtProjector {
    /// Build from regressors that all have `len` samples. Regressors that are zero or
    /// (nearly) combinations of earlier ones add nothing and are ignored.
    pub fn new(orts: &[Vec<f64>], len: usize) -> Result<Self> {
        for (i, ort) in orts.iter().enumerate() {
            if ort.len() != len {
                return Err(Error::LengthMismatch {
                    what: format!("ort {i}"),
                    expected: len,
                    found: ort.len(),
                });
            }
            if ort.iter().any(|v| !v.is_finite()) {
                return Err(Error::NonFinite {
                    what: format!("ort {i}"),
                    value: f64::NAN,
                });
            }
        }
        Ok(Self {
            basis: orthonormal_basis(orts, 1e-8),
            len,
        })
    }

    /// Number of independent directions that will be removed.
    pub fn rank(&self) -> usize {
        self.basis.len()
    }

    /// Remove the regressors' part from `values` (which must have the same length).
    pub fn apply(&self, values: &mut [f64]) {
        debug_assert_eq!(values.len(), self.len);
        project_out(values, &self.basis);
    }
}

// ---------------------------------------------------------------------------
// Normalization
// ---------------------------------------------------------------------------

/// Scale `values` to unit L2 length and return the scale factor, as AFNI's
/// `THD_normalize` does. A vector whose squared length is `<= 1e-20` is left
/// unchanged and `None` is returned.
#[doc(alias = "THD_normalize")]
pub fn normalize_l2(values: &mut [f64]) -> Option<f64> {
    let sumsq: f64 = values.iter().map(|x| x * x).sum();
    // Too small, or not a number (NaN or infinite): nothing sensible to scale.
    if !sumsq.is_finite() || sumsq <= 1e-20 {
        return None;
    }
    let factor = 1.0 / sumsq.sqrt();
    values.iter_mut().for_each(|x| *x *= factor);
    Some(factor)
}

// ---------------------------------------------------------------------------
// FFT (radix-2 and Bluestein, any length)
// ---------------------------------------------------------------------------

/// A complex number (just what the FFT needs).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Complex {
    re: f64,
    im: f64,
}

impl Complex {
    const ZERO: Self = Self { re: 0.0, im: 0.0 };

    fn mul(self, o: Self) -> Self {
        Self {
            re: self.re * o.re - self.im * o.im,
            im: self.re * o.im + self.im * o.re,
        }
    }

    fn conj(self) -> Self {
        Self {
            re: self.re,
            im: -self.im,
        }
    }

    fn scale(self, s: f64) -> Self {
        Self {
            re: self.re * s,
            im: self.im * s,
        }
    }
}

/// In-place iterative radix-2 FFT; `data.len()` must be a power of two. `inverse`
/// flips the sign of the exponent (no 1/n scaling).
fn fft_pow2(data: &mut [Complex], inverse: bool) {
    let n = data.len();
    debug_assert!(n.is_power_of_two());
    // Reorder into bit-reversed order.
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            data.swap(i, j);
        }
    }
    let sign = if inverse { 1.0 } else { -1.0 };
    let mut len = 2;
    while len <= n {
        let angle = sign * 2.0 * std::f64::consts::PI / len as f64;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let w = Complex {
                    re: (angle * k as f64).cos(),
                    im: (angle * k as f64).sin(),
                };
                let a = data[start + k];
                let b = data[start + k + len / 2].mul(w);
                data[start + k] = Complex {
                    re: a.re + b.re,
                    im: a.im + b.im,
                };
                data[start + k + len / 2] = Complex {
                    re: a.re - b.re,
                    im: a.im - b.im,
                };
            }
        }
        len <<= 1;
    }
}

/// FFT of any length: radix-2 when the length is a power of two, otherwise
/// Bluestein's algorithm (a convolution done with power-of-two FFTs).
fn fft(data: &mut [Complex], inverse: bool) {
    let n = data.len();
    if n <= 1 {
        return;
    }
    if n.is_power_of_two() {
        fft_pow2(data, inverse);
        return;
    }
    let sign = if inverse { 1.0 } else { -1.0 };
    // chirp[k] = exp(sign * i * pi * k^2 / n); k^2 is reduced mod 2n to keep the
    // angle small and the cosines accurate.
    let chirp: Vec<Complex> = (0..n)
        .map(|k| {
            let k2 = ((k as u128 * k as u128) % (2 * n as u128)) as f64;
            let a = sign * std::f64::consts::PI * k2 / n as f64;
            Complex {
                re: a.cos(),
                im: a.sin(),
            }
        })
        .collect();
    let m = (2 * n - 1).next_power_of_two();
    let mut a = vec![Complex::ZERO; m];
    let mut b = vec![Complex::ZERO; m];
    for k in 0..n {
        a[k] = data[k].mul(chirp[k]);
    }
    b[0] = chirp[0].conj();
    for k in 1..n {
        b[k] = chirp[k].conj();
        b[m - k] = chirp[k].conj();
    }
    fft_pow2(&mut a, false);
    fft_pow2(&mut b, false);
    for k in 0..m {
        a[k] = a[k].mul(b[k]);
    }
    fft_pow2(&mut a, true);
    let inv_m = 1.0 / m as f64;
    for k in 0..n {
        data[k] = a[k].scale(inv_m).mul(chirp[k]);
    }
}

/// Shift a real series by a fractional number of samples through a zero-padded
/// Fourier transform. This is the single-row arithmetic used by AFNI's
/// `fft_shift2`; the caller chooses the even transform length.
pub(crate) fn fourier_shift_zero_padded(values: &mut [f64], fft_len: usize, shift: f64) {
    debug_assert!(fft_len >= values.len());
    debug_assert_eq!(fft_len % 2, 0);
    let mut transformed = vec![Complex::ZERO; fft_len];
    for (output, &value) in transformed.iter_mut().zip(values.iter()) {
        output.re = value;
    }
    fft(&mut transformed, false);

    let half = fft_len / 2;
    let radians = -shift * 2.0 * std::f64::consts::PI / fft_len as f64;
    for frequency in 1..half {
        let angle = radians * frequency as f64;
        let phase = Complex {
            re: angle.cos(),
            im: angle.sin(),
        };
        transformed[frequency] = transformed[frequency].mul(phase);
        transformed[fft_len - frequency] = transformed[fft_len - frequency].mul(phase.conj());
    }
    // A real signal's Nyquist coefficient is real. AFNI rotates it, then
    // discards the imaginary component before the inverse transform.
    transformed[half].re *= (radians * half as f64).cos();
    transformed[half].im = 0.0;

    fft(&mut transformed, true);
    let scale = 1.0 / fft_len as f64;
    for (value, shifted) in values.iter_mut().zip(transformed) {
        *value = shifted.re * scale;
    }
}

/// Which bins a real-input [`power_spectrum`] returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpectrumLayout {
    /// All `nfft` bins, including the redundant negative-frequency half.
    Full,
    /// Bins `0..=floor(nfft / 2)`.
    ///
    /// Interior bins are not doubled. This is exactly the corresponding prefix
    /// of [`Full`](Self::Full), which keeps the operation unambiguous for
    /// callers that want to combine particular bins themselves.
    OneSided,
}

/// Scaling applied to squared FFT magnitudes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpectrumNormalization {
    /// Raw squared magnitude of the unnormalized forward transform.
    Raw,
    /// Divide every squared magnitude by the FFT length.
    ///
    /// For [`SpectrumLayout::Full`], the sum of the returned powers equals the
    /// sum of squares of the zero-padded input (Parseval scaling).
    DivideByFftLength,
}

/// Explicit choices for [`power_spectrum`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PowerSpectrumOptions {
    /// Transform length. `None` uses the input length; `Some(n)` zero-pads to
    /// `n` and must not be shorter than the input.
    pub fft_len: Option<usize>,
    /// Whether to return the full transform or its nonnegative-frequency half.
    pub layout: SpectrumLayout,
    /// Scaling applied after squared magnitudes are computed.
    pub normalization: SpectrumNormalization,
    /// Policy for NaN and infinity in the ordered input series.
    ///
    /// `Reject` reports the first bad sample and `Propagate` lets ordinary FFT
    /// arithmetic carry it into the result. `Skip` cannot preserve temporal
    /// positions and returns an error if a non-finite sample is encountered;
    /// replace such samples explicitly before calling when that is intended.
    pub non_finite: NonFinitePolicy,
}

impl PowerSpectrumOptions {
    /// Construct a spectrum request while making every convention explicit.
    pub const fn new(
        fft_len: Option<usize>,
        layout: SpectrumLayout,
        normalization: SpectrumNormalization,
        non_finite: NonFinitePolicy,
    ) -> Self {
        Self {
            fft_len,
            layout,
            normalization,
            non_finite,
        }
    }
}

/// Full or one-sided power spectrum of a real-valued series.
///
/// The input is copied into a zero-filled transform buffer and passed through
/// the same arbitrary-length FFT used by [`bandpass_vectors`]. The forward FFT
/// itself is unnormalized. [`PowerSpectrumOptions`] makes padding, returned
/// bins, output scaling, and non-finite handling visible at the call site.
///
/// This function computes only squared magnitudes. The private complex FFT and
/// its inverse remain implementation details so callers cannot accidentally
/// depend on their internal representation or scaling convention.
pub fn power_spectrum(values: &[f64], options: PowerSpectrumOptions) -> Result<Vec<f64>> {
    if values.is_empty() {
        return Err(Error::Empty("power spectrum input".into()));
    }
    let fft_len = options.fft_len.unwrap_or(values.len());
    if fft_len < values.len() {
        return Err(Error::InvalidParameter {
            name: "FFT length".into(),
            reason: format!(
                "must be at least the {} input samples, got {fft_len}",
                values.len()
            ),
        });
    }

    let mut transformed = vec![Complex::ZERO; fft_len];
    for (sample, &value) in values.iter().enumerate() {
        transformed[sample].re = if value.is_finite() {
            // Keep the hot path allocation-free; the diagnostic string below
            // is needed only for an actual bad sample.
            value
        } else {
            match options.non_finite {
                NonFinitePolicy::Reject => {
                    return Err(Error::NonFinite {
                        what: format!("power spectrum sample {sample}"),
                        value,
                    });
                }
                NonFinitePolicy::Skip => {
                    return Err(Error::InvalidParameter {
                    name: "power spectrum non-finite policy".into(),
                    reason: "Skip cannot remove a sample from an ordered time series; replace it explicitly or choose Reject/Propagate".into(),
                });
                }
                NonFinitePolicy::Propagate => value,
            }
        };
    }
    fft(&mut transformed, false);

    let bins = match options.layout {
        SpectrumLayout::Full => fft_len,
        SpectrumLayout::OneSided => fft_len / 2 + 1,
    };
    let scale = match options.normalization {
        SpectrumNormalization::Raw => 1.0,
        SpectrumNormalization::DivideByFftLength => 1.0 / fft_len as f64,
    };
    Ok(transformed
        .into_iter()
        .take(bins)
        .map(|value| (value.re * value.re + value.im * value.im) * scale)
        .collect())
}

// ---------------------------------------------------------------------------
// Bandpass
// ---------------------------------------------------------------------------

/// A pass band: the time step between samples and the lowest and highest frequency
/// kept, in Hz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandSpec {
    /// Seconds between samples. Must be positive.
    pub dt: f64,
    /// Lowest frequency kept (`0` for a low-pass). Must be `>= 0`.
    pub fbot: f64,
    /// Highest frequency kept. Must be above `fbot`; a value of
    /// [`MAX_FTOP_HZ`] or more means no upper limit (a high-pass), and one above the
    /// Nyquist frequency is clipped to it, as in AFNI.
    pub ftop: f64,
}

/// How a pass band maps onto the FFT of a series of a given length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BandPlan {
    /// FFT length: the series length rounded up to an even number.
    pub nfft: usize,
    /// First FFT bin kept (0 means no low cut).
    pub jbot: usize,
    /// Last FFT bin kept (`nfft / 2 - 1` means no high cut).
    pub jtop: usize,
}

impl BandPlan {
    /// Whether the band actually removes frequencies (otherwise only the mean and
    /// Nyquist bins would go, and AFNI skips the FFT entirely).
    pub fn filters(&self) -> bool {
        self.jbot > 0 || self.jtop < self.nfft / 2 - 1
    }
}

/// Round half to even, in `f32` (C's `rintf`). Stable Rust only has this for `f64`
/// from 1.77, and AFNI does the band-index arithmetic in `f32`.
fn rint_f32(x: f32) -> f32 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 {
        2.0 * (x / 2.0).round()
    } else {
        r
    }
}

/// Round half to even (C's `rint`).
fn rint_f64(x: f64) -> f64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 {
        2.0 * (x / 2.0).round()
    } else {
        r
    }
}

/// Work out the FFT length and the kept bins for a series of `len` samples, the way
/// `THD_bandpass_vectors` does. Errors for a series shorter than 9, a non-positive
/// time step or a band with `fbot < 0` or `ftop <= fbot`.
pub fn band_plan(len: usize, band: &BandSpec) -> Result<BandPlan> {
    if len < MIN_BANDPASS_SAMPLES {
        return Err(Error::InvalidParameter {
            name: "series length".into(),
            reason: format!("bandpass needs at least {MIN_BANDPASS_SAMPLES} samples, got {len}"),
        });
    }
    ensure_finite("time step", band.dt)?;
    ensure_finite("low frequency", band.fbot)?;
    if band.dt <= 0.0 {
        return Err(Error::InvalidParameter {
            name: "time step".into(),
            reason: format!("{} is not positive", band.dt),
        });
    }
    if band.fbot < 0.0 || band.ftop.is_nan() || band.ftop <= band.fbot {
        return Err(Error::InvalidParameter {
            name: "pass band".into(),
            reason: format!(
                "needs 0 <= fbot < ftop, got fbot {} and ftop {}",
                band.fbot, band.ftop
            ),
        });
    }
    let nfft = len + len % 2;
    let nby2 = nfft / 2;
    let nhalf = nby2 - 1;
    // AFNI does these three lines in 32-bit float.
    let df = 1.0_f32 / (nfft as f32 * band.dt as f32);
    let qbot = rint_f32(band.fbot as f32 / df);
    let qtop = rint_f32(band.ftop as f32 / df);
    let mut jbot = if qbot < nhalf as f32 {
        qbot as usize
    } else {
        0
    };
    let mut jtop = if qtop < nhalf as f32 {
        qtop as usize
    } else {
        nhalf
    };
    if band.ftop >= MAX_FTOP_HZ {
        jtop = nhalf;
    }
    if jtop >= nby2 {
        jtop = nhalf;
    }
    if jbot > jtop {
        // The band collapsed (both cutoffs round to the same bin): AFNI keeps it all.
        jbot = 0;
        jtop = nhalf;
    }
    Ok(BandPlan { nfft, jbot, jtop })
}

/// The number of dimensions left after bandpassing (twice the number of kept bins,
/// at most the series length): `THD_bandpass_remain_dim`.
pub fn bandpass_remaining_dimension(len: usize, band: &BandSpec) -> Result<usize> {
    let plan = band_plan(len, band)?;
    // This function (unlike the filter) treats a band of one or two bins as "ignore
    // the filter" and keeps everything.
    let (jbot, jtop) = if plan.jbot + 1 >= plan.jtop {
        (0, plan.nfft / 2 - 1)
    } else {
        (plan.jbot, plan.jtop)
    };
    Ok((2 * (jtop - jbot + 1)).min(len))
}

/// What [`bandpass_vectors`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BandpassReport {
    /// The number of linear dimensions projected out: AFNI's return value. This is
    /// what to subtract from the degrees of freedom of anything computed afterwards.
    pub removed_dof: usize,
    /// The FFT length used (0 if no filtering was done).
    pub nfft: usize,
}

/// Detrend, bandpass and remove orts from a set of equal-length series, in place;
/// AFNI's `THD_bandpass_vectors`.
///
/// In order: (1) the `detrend` is removed from each series; (2) if `band` is given
/// and removes anything, each series is FFT-filtered, with the 0 and Nyquist bins
/// dropped and the band edges tapered (0.5, or 0.05 when there are orts); (3) the
/// orts are filtered the same way and then projected out of every series, so the
/// filter cannot reintroduce them.
///
/// Returns how many dimensions were removed (see [`BandpassReport`]), which includes
/// the detrend (a line counts 1, a quadratic 2, a mean 0, as in AFNI), the removed
/// frequency bins, and the orts, all scaled by `len / nfft` when the FFT was
/// zero-padded.
///
/// Errors: any series of the wrong length, fewer than 9 samples when a band or
/// detrend is requested, as many orts as samples, or a bad band (see [`band_plan`]).
/// With no band, no detrend and no orts, nothing happens and the report says so.
#[doc(alias = "THD_bandpass_vectors")]
pub fn bandpass_vectors(
    vectors: &mut [Vec<f64>],
    band: Option<&BandSpec>,
    detrend: Detrend,
    orts: &[Vec<f64>],
) -> Result<BandpassReport> {
    let len = vectors.first().map_or(0, Vec::len);
    if band.is_none() && detrend == Detrend::None && orts.is_empty() {
        return Ok(BandpassReport {
            removed_dof: 0,
            nfft: 0,
        });
    }
    if len < MIN_BANDPASS_SAMPLES {
        return Err(Error::InvalidParameter {
            name: "series length".into(),
            reason: format!("filtering needs at least {MIN_BANDPASS_SAMPLES} samples, got {len}"),
        });
    }
    if let Some(bad) = vectors.iter().position(|v| v.len() != len) {
        return Err(Error::LengthMismatch {
            what: format!("series {bad}"),
            expected: len,
            found: vectors[bad].len(),
        });
    }
    if orts.len() >= len {
        return Err(Error::InvalidParameter {
            name: "orts".into(),
            reason: format!("{} regressors for {len} samples", orts.len()),
        });
    }
    let plan = match band {
        Some(b) => Some(band_plan(len, b)?),
        None => None,
    };
    let nfft = plan.map_or(len + len % 2, |p| p.nfft);
    let mut ndof = 0_usize;

    // 1. Detrend. (AFNI counts nothing for a plain mean here; the FFT step below
    //    counts the zero-frequency bin.)
    match detrend {
        Detrend::Linear => ndof += 1,
        Detrend::Quadratic => ndof += 2,
        Detrend::Cubic => ndof += 3,
        _ => {}
    }
    vectors.iter_mut().for_each(|v| detrend.apply(v));

    // 2. Bandpass by FFT, two real series per complex FFT like AFNI.
    let mut filtered = false;
    if let Some(plan) = plan.filter(|p| p.filters()) {
        filtered = true;
        let nby2 = plan.nfft / 2;
        ndof += 2; // the zero and Nyquist bins
        if plan.jbot >= 1 {
            ndof += 2 * plan.jbot - 1;
        }
        ndof += 2 * (nby2 - plan.jtop) - 1;
        let taper = if orts.is_empty() { 0.5 } else { 0.05 };
        filter_series(vectors, &plan, taper);
    }

    // 3. Orts: filter a copy of each the same way, then project them out.
    if !orts.is_empty() {
        let mut q: Vec<Vec<f64>> = orts.to_vec();
        // The recursion in AFNI has no orts of its own, so the taper is 0.5 here.
        bandpass_vectors(&mut q, band, detrend, &[])?;
        let projector = OrtProjector::new(&q, len)?;
        vectors.iter_mut().for_each(|v| projector.apply(v));
        ndof += orts.len();
    }

    if nfft > len {
        ndof = rint_f64(len as f64 / nfft as f64 * ndof as f64) as usize;
    }
    Ok(BandpassReport {
        removed_dof: ndof,
        nfft: if filtered { nfft } else { 0 },
    })
}

/// FFT-filter every series in place (pairs share one complex FFT).
fn filter_series(vectors: &mut [Vec<f64>], plan: &BandPlan, taper: f64) {
    let (nfft, nby2) = (plan.nfft, plan.nfft / 2);
    let len = vectors[0].len();
    let mut buffer = vec![Complex::ZERO; nfft];
    let mut i = 0;
    while i < vectors.len() {
        let paired = i + 1 < vectors.len();
        // Load one or two series: x in the real part, y in the imaginary part.
        buffer.iter_mut().for_each(|c| *c = Complex::ZERO);
        for k in 0..len {
            buffer[k].re = vectors[i][k];
            if paired {
                buffer[k].im = vectors[i + 1][k];
            }
        }
        fft(&mut buffer, false);
        // Zero the mean and Nyquist bins; taper the band edges; zero the rest.
        buffer[0] = Complex::ZERO;
        buffer[nby2] = Complex::ZERO;
        if plan.jbot >= 1 {
            buffer[plan.jbot] = buffer[plan.jbot].scale(taper);
            buffer[nfft - plan.jbot] = buffer[nfft - plan.jbot].scale(taper);
            for j in 1..plan.jbot {
                buffer[j] = Complex::ZERO;
                buffer[nfft - j] = Complex::ZERO;
            }
        }
        buffer[plan.jtop] = buffer[plan.jtop].scale(taper);
        buffer[nfft - plan.jtop] = buffer[nfft - plan.jtop].scale(taper);
        for j in (plan.jtop + 1)..nby2 {
            buffer[j] = Complex::ZERO;
            buffer[nfft - j] = Complex::ZERO;
        }
        fft(&mut buffer, true);
        let inv = 1.0 / nfft as f64;
        for k in 0..len {
            vectors[i][k] = buffer[k].re * inv;
            if paired {
                vectors[i + 1][k] = buffer[k].im * inv;
            }
        }
        i += 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(n: usize) -> Vec<f64> {
        (0..n).map(|i| i as f64).collect()
    }

    #[test]
    fn legendre_polynomials_and_basis() {
        assert_eq!(legendre(0.5, 0), 1.0);
        assert_eq!(legendre(0.5, 1), 0.5);
        assert!((legendre(0.5, 2) - (3.0 * 0.25 - 1.0) / 2.0).abs() < 1e-15);
        assert!((legendre(0.3, 3) - (5.0 * 0.027 - 3.0 * 0.3) / 2.0).abs() < 1e-14);
        // P_k(1) = 1 for every order.
        for m in 0..30 {
            assert!((legendre(1.0, m) - 1.0).abs() < 1e-12);
        }
        let basis = legendre_basis(3, 5).unwrap();
        assert_eq!(basis[0], vec![1.0; 5]);
        assert_eq!(basis[1], vec![-1.0, -0.5, 0.0, 0.5, 1.0]);
        assert!(legendre_basis(0, 5).is_err() && legendre_basis(5, 5).is_err());
    }

    #[test]
    fn trigonometric_basis_matches_afni_layout() {
        let basis = trigonometric_basis(2, 12).unwrap();
        assert_eq!(basis.len(), 7);
        assert!(basis.iter().all(|row| row.len() == 12));
        assert_eq!(basis[0], vec![1.0; 12]);
        assert!((basis[1][0] + 11.0 / 12.0).abs() < 1e-15);
        assert!((basis[1][11] - 11.0 / 12.0).abs() < 1e-15);
        assert!((basis[2][0] - (11.0 / 12.0_f64).powi(2)).abs() < 1e-15);
        assert!(basis[3][0].abs() < 1e-15);
        assert!((basis[4][0] - 1.0).abs() < 1e-15);
        assert!((basis[3][3] - 1.0).abs() < 1e-15);
        assert!(trigonometric_basis(2, 7).is_err());
    }

    #[test]
    fn detrending_removes_exactly_what_it_should() {
        let n = 20;
        // A line plus a constant disappears under a linear detrend...
        let mut v: Vec<f64> = ramp(n).iter().map(|t| 3.0 + 0.5 * t).collect();
        Detrend::Linear.apply(&mut v);
        assert!(v.iter().all(|x| x.abs() < 1e-12));
        // ...a quadratic under the quadratic one, but not under the linear one.
        let quad: Vec<f64> = ramp(n).iter().map(|t| 1.0 + t + 0.1 * t * t).collect();
        let mut q = quad.clone();
        Detrend::Quadratic.apply(&mut q);
        assert!(q.iter().all(|x| x.abs() < 1e-10));
        let mut l = quad.clone();
        Detrend::Linear.apply(&mut l);
        assert!(l.iter().any(|x| x.abs() > 0.1));
        // The mean detrend changes only the level.
        let mut m = vec![1.0, 2.0, 3.0, 6.0];
        Detrend::Mean.apply(&mut m);
        assert_eq!(m, vec![-2.0, -1.0, 0.0, 3.0]);
        // AFNI leaves short series alone: line < 3 samples, quadratic < 4, mean < 2.
        let mut two = vec![1.0, 5.0];
        Detrend::Linear.apply(&mut two);
        assert_eq!(two, vec![1.0, 5.0]);
        let mut three = vec![1.0, 5.0, 2.0];
        Detrend::Quadratic.apply(&mut three);
        assert_eq!(three, vec![1.0, 5.0, 2.0]);
        let mut one = vec![4.0];
        Detrend::Mean.apply(&mut one);
        assert_eq!(one, vec![4.0]);
        let mut none = vec![1.0, 2.0, 3.0];
        Detrend::None.apply(&mut none);
        assert_eq!(none, vec![1.0, 2.0, 3.0]);

        let mut cubic: Vec<f64> = ramp(n)
            .iter()
            .map(|t| 2.0 - 0.5 * t + 0.1 * t * t - 0.003 * t * t * t)
            .collect();
        Detrend::Cubic.apply(&mut cubic);
        assert!(cubic.iter().all(|x| x.abs() < 1e-9));
        let mut four = vec![1.0, 3.0, 2.0, 8.0];
        Detrend::Cubic.apply(&mut four);
        assert_eq!(four, vec![1.0, 3.0, 2.0, 8.0]);
    }

    #[test]
    fn l1_detrending_is_robust_and_checked() {
        let n = 9;
        let x: Vec<f64> = (0..n)
            .map(|sample| 2.0 * sample as f64 / (n as f64 - 1.0) - 1.0)
            .collect();
        let mut values: Vec<f64> = x.iter().map(|&x| 2.0 + 3.0 * x).collect();
        values[4] += 100.0;
        let report = detrend_l1(&mut values, Some(1), &[]).unwrap();
        assert!((report.coefficients[0] - 2.0).abs() < 1e-5);
        assert!((report.coefficients[1] - 3.0).abs() < 1e-5);
        assert!(values
            .iter()
            .enumerate()
            .all(|(sample, value)| sample == 4 || value.abs() < 1e-5));
        assert!((values[4] - 100.0).abs() < 1e-4);
        assert!((report.absolute_error - 100.0).abs() < 1e-4);

        let untouched: Vec<f64> = x.iter().map(|&x| 2.0 + 3.0 * x).collect();
        let fit = fit_l1_trend(&untouched, Some(1), &[]).unwrap();
        assert_eq!(
            untouched,
            x.iter().map(|&x| 2.0 + 3.0 * x).collect::<Vec<_>>()
        );
        assert!((fit.coefficients[0] - 2.0).abs() < 1e-5);
        assert!((fit.coefficients[1] - 3.0).abs() < 1e-5);

        let mut invalid = vec![1.0, 2.0, 3.0, 4.0];
        let unchanged = invalid.clone();
        assert!(detrend_l1(&mut invalid, None, &[vec![0.0; 4]]).is_err());
        assert_eq!(invalid, unchanged);
        assert!(detrend_l1(&mut invalid, Some(2), &[]).is_err());
        assert_eq!(invalid, unchanged);
    }

    #[test]
    fn nine_point_despiking_matches_afni_rules() {
        let mut short = vec![0.0; 8];
        short[3] = 100.0;
        assert_eq!(despike9(&mut short).unwrap(), 0);
        assert_eq!(short[3], 100.0);

        let baseline: Vec<f64> = (0..21).map(|i| (i % 3) as f64).collect();
        let mut spiky = baseline.clone();
        spiky[0] = 100.0;
        spiky[10] = -100.0;
        spiky[20] = 100.0;
        assert_eq!(despike9(&mut spiky).unwrap(), 3);
        assert_eq!(spiky[0], 1.0);
        assert_eq!(spiky[10], 1.0);
        assert_eq!(spiky[20], 1.0);

        let mut rows = vec![baseline, spiky.clone()];
        rows[1][10] = 200.0;
        assert_eq!(
            despike9_rows(&mut rows).unwrap(),
            DespikeReport {
                affected_rows: 1,
                replaced_samples: 1,
            }
        );

        let mut bad_rows = vec![vec![0.0; 9], vec![0.0; 9]];
        bad_rows[0][4] = 100.0;
        bad_rows[1][4] = f64::NAN;
        let unchanged = bad_rows.clone();
        assert!(despike9_rows(&mut bad_rows).is_err());
        assert_eq!(bad_rows[0], unchanged[0]);
        assert!(bad_rows[1][4].is_nan());
    }

    #[test]
    fn ort_projection_is_least_squares() {
        let n = 12;
        let x: Vec<f64> = ramp(n);
        let ones = vec![1.0; n];
        // y = 2 x + 5 + wiggle; removing {1, x} leaves only the wiggle's residual.
        let wiggle: Vec<f64> = (0..n)
            .map(|i| if i % 2 == 0 { 1.0 } else { -1.0 })
            .collect();
        let mut y: Vec<f64> = (0..n).map(|i| 2.0 * x[i] + 5.0 + wiggle[i]).collect();
        let p = OrtProjector::new(&[ones.clone(), x.clone()], n).unwrap();
        assert_eq!(p.rank(), 2);
        p.apply(&mut y);
        // What is left is orthogonal to both regressors.
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(p, q)| p * q).sum::<f64>();
        assert!(dot(&y, &ones).abs() < 1e-10 && dot(&y, &x).abs() < 1e-10);
        // A duplicate or zero regressor adds no dimension.
        let p = OrtProjector::new(&[ones.clone(), ones.clone(), vec![0.0; n]], n).unwrap();
        assert_eq!(p.rank(), 1);
        assert!(OrtProjector::new(&[vec![1.0; 3]], n).is_err());
        assert!(OrtProjector::new(&[vec![f64::NAN; n]], n).is_err());
    }

    #[test]
    fn normalization_matches_afni_including_the_tiny_vector_case() {
        let mut v = vec![3.0, 4.0];
        assert_eq!(normalize_l2(&mut v), Some(0.2));
        assert!((v[0] - 0.6).abs() < 1e-15 && (v[1] - 0.8).abs() < 1e-15);
        // Squared length <= 1e-20 is left alone, like THD_normalize.
        let mut tiny = vec![1e-11, 0.0];
        assert_eq!(normalize_l2(&mut tiny), None);
        assert_eq!(tiny, vec![1e-11, 0.0]);
        let mut empty: Vec<f64> = vec![];
        assert_eq!(normalize_l2(&mut empty), None);
    }

    #[test]
    fn fft_matches_a_direct_dft_for_every_kind_of_length() {
        for n in [1, 2, 3, 5, 8, 12, 30, 53, 64, 100, 138] {
            let signal: Vec<Complex> = (0..n)
                .map(|k| Complex {
                    re: (k as f64 * 0.7).sin() + 0.1 * k as f64,
                    im: (k as f64 * 1.3).cos(),
                })
                .collect();
            let mut fast = signal.clone();
            fft(&mut fast, false);
            for (k, got) in fast.iter().enumerate() {
                let mut want = Complex::ZERO;
                for (t, x) in signal.iter().enumerate() {
                    let a = -2.0 * std::f64::consts::PI * (k * t) as f64 / n as f64;
                    let w = Complex {
                        re: a.cos(),
                        im: a.sin(),
                    };
                    let p = x.mul(w);
                    want.re += p.re;
                    want.im += p.im;
                }
                assert!(
                    (got.re - want.re).abs() < 1e-9 && (got.im - want.im).abs() < 1e-9,
                    "n={n} k={k}"
                );
            }
            // And the inverse undoes it (after scaling by 1/n).
            fft(&mut fast, true);
            for (a, b) in fast.iter().zip(&signal) {
                assert!((a.re / n as f64 - b.re).abs() < 1e-10);
                assert!((a.im / n as f64 - b.im).abs() < 1e-10);
            }
        }
    }

    #[test]
    fn public_power_spectrum_makes_padding_layout_and_scaling_explicit() {
        let full_raw = PowerSpectrumOptions::new(
            Some(4),
            SpectrumLayout::Full,
            SpectrumNormalization::Raw,
            NonFinitePolicy::Reject,
        );
        let constant = power_spectrum(&[1.0; 4], full_raw).unwrap();
        assert_eq!(constant.len(), 4);
        assert!((constant[0] - 16.0).abs() < 1.0e-12);
        assert!(constant[1..].iter().all(|power| power.abs() < 1.0e-12));

        // Zero padding a unit impulse gives unit power in every full-spectrum
        // bin, which also fixes the forward-transform normalization convention.
        assert_eq!(power_spectrum(&[1.0, 0.0], full_raw).unwrap(), vec![1.0; 4]);

        let one_sided = PowerSpectrumOptions::new(
            Some(4),
            SpectrumLayout::OneSided,
            SpectrumNormalization::Raw,
            NonFinitePolicy::Reject,
        );
        assert_eq!(power_spectrum(&[1.0, 0.0], one_sided).unwrap().len(), 3);

        let parseval = PowerSpectrumOptions::new(
            None,
            SpectrumLayout::Full,
            SpectrumNormalization::DivideByFftLength,
            NonFinitePolicy::Reject,
        );
        let signal = [1.0, -2.0, 3.0, -4.0, 5.0];
        let spectral_energy: f64 = power_spectrum(&signal, parseval).unwrap().iter().sum();
        let signal_energy: f64 = signal.iter().map(|value| value * value).sum();
        assert!((spectral_energy - signal_energy).abs() < 1.0e-10);

        assert!(power_spectrum(
            &signal,
            PowerSpectrumOptions {
                fft_len: Some(4),
                ..parseval
            }
        )
        .is_err());
        assert!(power_spectrum(&[], parseval).is_err());
    }

    #[test]
    fn public_power_spectrum_non_finite_policy_is_order_preserving() {
        let options = |non_finite| {
            PowerSpectrumOptions::new(
                None,
                SpectrumLayout::Full,
                SpectrumNormalization::Raw,
                non_finite,
            )
        };
        let values = [1.0, f64::NAN, 2.0];
        assert!(matches!(
            power_spectrum(&values, options(NonFinitePolicy::Reject)),
            Err(Error::NonFinite { ref what, value })
                if what == "power spectrum sample 1" && value.is_nan()
        ));
        assert!(matches!(
            power_spectrum(&values, options(NonFinitePolicy::Skip)),
            Err(Error::InvalidParameter { ref name, .. })
                if name == "power spectrum non-finite policy"
        ));
        let propagated = power_spectrum(&values, options(NonFinitePolicy::Propagate)).unwrap();
        assert!(propagated.iter().all(|power| power.is_nan()));
    }

    #[test]
    fn band_plans_follow_afni() {
        // 100 samples at 2 s: nfft 100, df 0.005, band 0.01..0.1 is bins 2..20
        // (the same numbers 1dBandpass prints).
        let plan = band_plan(
            100,
            &BandSpec {
                dt: 2.0,
                fbot: 0.01,
                ftop: 0.1,
            },
        )
        .unwrap();
        assert_eq!(
            plan,
            BandPlan {
                nfft: 100,
                jbot: 2,
                jtop: 20
            }
        );
        assert!(plan.filters());
        // Odd lengths round up to even: 127 -> 128, bins 3..26.
        let plan = band_plan(
            127,
            &BandSpec {
                dt: 2.0,
                fbot: 0.01,
                ftop: 0.1,
            },
        )
        .unwrap();
        assert_eq!(
            plan,
            BandPlan {
                nfft: 128,
                jbot: 3,
                jtop: 26
            }
        );
        // A top above Nyquist is clipped, a bottom of 0 means low-pass: nothing cut
        // at the bottom and nothing at the top means no filtering at all.
        let all = band_plan(
            100,
            &BandSpec {
                dt: 1.0,
                fbot: 0.0,
                ftop: MAX_FTOP_HZ,
            },
        )
        .unwrap();
        assert!(!all.filters());
        // Bad input is an error.
        let ok = BandSpec {
            dt: 1.0,
            fbot: 0.01,
            ftop: 0.1,
        };
        assert!(band_plan(8, &ok).is_err());
        assert!(band_plan(100, &BandSpec { dt: 0.0, ..ok }).is_err());
        assert!(band_plan(100, &BandSpec { fbot: -1.0, ..ok }).is_err());
        assert!(band_plan(100, &BandSpec { ftop: 0.01, ..ok }).is_err());
        assert!(band_plan(
            100,
            &BandSpec {
                ftop: f64::NAN,
                ..ok
            }
        )
        .is_err());
    }

    #[test]
    fn bandpass_keeps_in_band_tones_and_removes_the_rest() {
        let n = 200;
        let dt = 1.0;
        // 0.05 Hz is inside 0.02..0.1; 0.3 Hz and a slow drift are outside.
        let tone = |hz: f64| -> Vec<f64> {
            (0..n)
                .map(|t| (2.0 * std::f64::consts::PI * hz * t as f64 * dt).sin())
                .collect()
        };
        let mixed: Vec<f64> = (0..n)
            .map(|t| tone(0.05)[t] + tone(0.3)[t] + 0.01 * t as f64 + 4.0)
            .collect();
        let mut v = vec![mixed];
        let band = BandSpec {
            dt,
            fbot: 0.02,
            ftop: 0.1,
        };
        let report = bandpass_vectors(&mut v, Some(&band), Detrend::Quadratic, &[]).unwrap();
        // Close to the in-band tone (edge effects of a 200-sample window remain).
        let want = tone(0.05);
        let err: f64 = (20..180)
            .map(|t| (v[0][t] - want[t]).abs())
            .fold(0.0, f64::max);
        assert!(err < 0.2, "max error {err}");
        // Dimensions removed: quadratic 2 + (0, Nyquist) 2 + low (2*4-1) + high (2*(100-20)-1).
        let plan = band_plan(n, &band).unwrap();
        let expected = 2 + 2 + (2 * plan.jbot - 1) + (2 * (n / 2 - plan.jtop) - 1);
        assert_eq!(report.removed_dof, expected);
        assert_eq!(report.nfft, n);
    }

    #[test]
    fn removed_dof_scales_when_the_fft_is_padded() {
        // 127 samples -> nfft 128: AFNI scales the count by 127/128 and rounds.
        let band = BandSpec {
            dt: 2.0,
            fbot: 0.01,
            ftop: 0.1,
        };
        let mut v = vec![(0..127)
            .map(|i| (i as f64 * 0.37).sin())
            .collect::<Vec<_>>()];
        let r = bandpass_vectors(&mut v, Some(&band), Detrend::Linear, &[]).unwrap();
        // 1 + 2 + (2*3-1) + (2*(64-26)-1) = 83; 83 * 127/128 = 82.35 -> 82.
        assert_eq!((r.removed_dof, r.nfft), (82, 128));
    }

    #[test]
    fn orts_are_filtered_then_projected_and_counted() {
        let n = 100;
        let band = BandSpec {
            dt: 1.0,
            fbot: 0.02,
            ftop: 0.12,
        };
        let ort: Vec<f64> = (0..n)
            .map(|t| (2.0 * std::f64::consts::PI * 0.06 * t as f64).sin())
            .collect();
        let signal: Vec<f64> = (0..n)
            .map(|t| 2.0 * ort[t] + (2.0 * std::f64::consts::PI * 0.09 * t as f64).cos())
            .collect();
        let mut with = vec![signal.clone()];
        let r = bandpass_vectors(
            &mut with,
            Some(&band),
            Detrend::Quadratic,
            std::slice::from_ref(&ort),
        )
        .unwrap();
        let mut without = vec![signal.clone()];
        let r0 = bandpass_vectors(&mut without, Some(&band), Detrend::Quadratic, &[]).unwrap();
        assert_eq!(r.removed_dof, r0.removed_dof + 1);
        // What remains is orthogonal to the FILTERED ort.
        let mut q = vec![ort];
        bandpass_vectors(&mut q, Some(&band), Detrend::Quadratic, &[]).unwrap();
        let dot: f64 = with[0].iter().zip(&q[0]).map(|(a, b)| a * b).sum();
        assert!(dot.abs() < 1e-8, "dot {dot}");
        // The ort's contribution really was removed from the series.
        let energy = |v: &[f64]| v.iter().map(|x| x * x).sum::<f64>();
        assert!(energy(&with[0]) < energy(&without[0]));
    }

    #[test]
    fn degenerate_calls() {
        // Nothing requested: nothing done.
        let mut v = vec![vec![1.0, 2.0]];
        let r = bandpass_vectors(&mut v, None, Detrend::None, &[]).unwrap();
        assert_eq!(r.removed_dof, 0);
        assert_eq!(v, vec![vec![1.0, 2.0]]);
        // Too short, ragged, or too many orts are errors.
        let mut short = vec![vec![0.0; 5]];
        assert!(bandpass_vectors(&mut short, None, Detrend::Linear, &[]).is_err());
        let mut ragged = vec![vec![0.0; 12], vec![0.0; 11]];
        assert!(bandpass_vectors(&mut ragged, None, Detrend::Linear, &[]).is_err());
        let mut ok = vec![vec![0.0; 10]];
        let orts = vec![vec![1.0; 10]; 10];
        assert!(bandpass_vectors(&mut ok, None, Detrend::None, &orts).is_err());
        // The remaining dimension: 2 * (kept bins), capped by the length.
        let band = BandSpec {
            dt: 2.0,
            fbot: 0.01,
            ftop: 0.1,
        };
        assert_eq!(
            bandpass_remaining_dimension(100, &band).unwrap(),
            2 * (20 - 2 + 1)
        );
    }
}
