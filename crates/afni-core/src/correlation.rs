// PUBLIC DOMAIN NOTICE
//
// This file is part of afni-core, a United States Government Work (17 U.S.C.
// 105). It is in the public domain in the United States; outside the US,
// rights are waived under CC0 1.0. See LICENSE.

//! File-neutral correlation and distance measures from AFNI's
//! `thd_correlate.c`.
//!
//! Unlike the C entry points, these functions do not modify their inputs.
//! Length mismatches and non-finite samples are errors. AFNI's convention of
//! returning zero for fewer than two samples or a constant input is retained.

use crate::error::{Error, Result};

fn validate_pair(x: &[f64], y: &[f64]) -> Result<()> {
    if x.len() != y.len() {
        return Err(Error::LengthMismatch {
            what: "correlation inputs".into(),
            expected: x.len(),
            found: y.len(),
        });
    }
    for (index, &value) in x.iter().chain(y).enumerate() {
        if !value.is_finite() {
            return Err(Error::NonFinite {
                what: format!("correlation sample {index}"),
                value,
            });
        }
    }
    Ok(())
}

fn centered_sums(x: &[f64], y: &[f64]) -> (f64, f64, f64) {
    let count = x.len() as f64;
    let x_mean = x.iter().sum::<f64>() / count;
    let y_mean = y.iter().sum::<f64>() / count;
    x.iter().zip(y).fold(
        (0.0, 0.0, 0.0),
        |(x_sum, y_sum, cross), (&x_value, &y_value)| {
            let x_centered = x_value - x_mean;
            let y_centered = y_value - y_mean;
            (
                x_sum + x_centered * x_centered,
                y_sum + y_centered * y_centered,
                cross + x_centered * y_centered,
            )
        },
    )
}

/// Pearson product-moment correlation (`THD_pearson_corrd`).
///
/// Returns zero for fewer than two samples or when either input is constant,
/// following AFNI.
#[doc(alias = "THD_pearson_corr")]
#[doc(alias = "THD_pearson_corrd")]
pub fn pearson(x: &[f64], y: &[f64]) -> Result<f64> {
    validate_pair(x, y)?;
    if x.len() < 2 {
        return Ok(0.0);
    }
    let (x_variation, y_variation, cross) = centered_sums(x, y);
    if x_variation <= 0.0 || y_variation <= 0.0 {
        Ok(0.0)
    } else {
        Ok(cross / (x_variation * y_variation).sqrt())
    }
}

/// Sample covariance with denominator `n - 1` (`THD_covariance`).
#[doc(alias = "THD_covariance")]
pub fn covariance(x: &[f64], y: &[f64]) -> Result<f64> {
    validate_pair(x, y)?;
    if x.len() < 2 {
        return Ok(0.0);
    }
    let (_, _, cross) = centered_sums(x, y);
    Ok(cross / (x.len() - 1) as f64)
}

/// Weighted Pearson correlation (`THD_pearson_corrd_wt`).
///
/// Weights must be finite and nonnegative and must have a positive sum. The
/// nonnegative check is an intentional safety improvement over the C routine,
/// which accepts weights that can make its square root invalid.
#[doc(alias = "THD_pearson_corr_wt")]
#[doc(alias = "THD_pearson_corrd_wt")]
pub fn weighted_pearson(x: &[f64], y: &[f64], weights: &[f64]) -> Result<f64> {
    validate_pair(x, y)?;
    if weights.len() != x.len() {
        return Err(Error::LengthMismatch {
            what: "correlation weights".into(),
            expected: x.len(),
            found: weights.len(),
        });
    }
    if x.len() < 2 {
        return Ok(0.0);
    }
    let mut weight_sum = 0.0;
    let (mut x_sum, mut y_sum) = (0.0, 0.0);
    for (index, ((&x_value, &y_value), &weight)) in x.iter().zip(y).zip(weights).enumerate() {
        if !weight.is_finite() || weight < 0.0 {
            return Err(Error::InvalidParameter {
                name: format!("weight {index}"),
                reason: format!("must be finite and nonnegative, got {weight}"),
            });
        }
        weight_sum += weight;
        x_sum += weight * x_value;
        y_sum += weight * y_value;
    }
    if weight_sum <= 0.0 {
        return Err(Error::InvalidParameter {
            name: "weights".into(),
            reason: "must have a positive sum".into(),
        });
    }
    let (x_mean, y_mean) = (x_sum / weight_sum, y_sum / weight_sum);
    let (mut x_variation, mut y_variation, mut cross) = (0.0, 0.0, 0.0);
    for ((&x_value, &y_value), &weight) in x.iter().zip(y).zip(weights) {
        let x_centered = x_value - x_mean;
        let y_centered = y_value - y_mean;
        x_variation += weight * x_centered * x_centered;
        y_variation += weight * y_centered * y_centered;
        cross += weight * x_centered * y_centered;
    }
    if x_variation <= 0.0 || y_variation <= 0.0 {
        Ok(0.0)
    } else {
        Ok(cross / (x_variation * y_variation).sqrt())
    }
}

/// Pearson correlation of `x` and `y` after adjusting each for `control`
/// (`THD_pearson_partial_corrd`).
#[doc(alias = "THD_pearson_partial_corr")]
#[doc(alias = "THD_pearson_partial_corrd")]
pub fn partial_pearson(x: &[f64], y: &[f64], control: &[f64]) -> Result<f64> {
    if control.len() != x.len() {
        return Err(Error::LengthMismatch {
            what: "partial-correlation control".into(),
            expected: x.len(),
            found: control.len(),
        });
    }
    let xy = pearson(x, y)?;
    let xc = pearson(x, control)?;
    let yc = pearson(y, control)?;
    let denominator_squared = (1.0 - xc * xc) * (1.0 - yc * yc);
    if denominator_squared <= 0.0 {
        return Err(Error::NoSolution(
            "partial correlation is undefined for a perfectly correlated control".into(),
        ));
    }
    Ok((xy - xc * yc) / denominator_squared.sqrt())
}

fn ranks(values: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|&a, &b| values[a].total_cmp(&values[b]));
    let mut result = vec![0.0; values.len()];
    let mut start = 0;
    while start < order.len() {
        let mut end = start + 1;
        while end < order.len() && values[order[end]] == values[order[start]] {
            end += 1;
        }
        let average_rank = 0.5 * (start + end - 1) as f64;
        for &index in &order[start..end] {
            result[index] = average_rank;
        }
        start = end;
    }
    result
}

fn normalized_dot(x: &[f64], y: &[f64]) -> f64 {
    let (mut x_norm, mut y_norm, mut dot) = (0.0, 0.0, 0.0);
    for (&x_value, &y_value) in x.iter().zip(y) {
        x_norm += x_value * x_value;
        y_norm += y_value * y_value;
        dot += x_value * y_value;
    }
    if x_norm <= 0.0 || y_norm <= 0.0 {
        0.0
    } else {
        dot / (x_norm * y_norm).sqrt()
    }
}

/// Spearman rank correlation with average ranks for ties
/// (`THD_spearman_corr_nd`).
#[doc(alias = "THD_spearman_corr")]
#[doc(alias = "THD_spearman_corr_nd")]
#[doc(alias = "THD_spearman_corr_dble")]
pub fn spearman(x: &[f64], y: &[f64]) -> Result<f64> {
    validate_pair(x, y)?;
    pearson(&ranks(x), &ranks(y))
}

/// Quantized-rank correlation (`THD_quantile_corr`).
///
/// `quantiles` replaces AFNI's process-global `THD_quantile_corr_setup`
/// setting and must be in `2..=99`. For short inputs AFNI automatically falls
/// back to ordinary Spearman ranks; this function preserves that rule.
#[doc(alias = "THD_quantile_corr")]
pub fn quantile(x: &[f64], y: &[f64], quantiles: usize) -> Result<f64> {
    validate_pair(x, y)?;
    if !(2..=99).contains(&quantiles) {
        return Err(Error::InvalidParameter {
            name: "quantiles".into(),
            reason: format!("must be between 2 and 99, got {quantiles}"),
        });
    }
    if x.len() < 2 {
        return Ok(0.0);
    }
    let factor = 0.001 + 1.00001 * (x.len() as f64 - 0.5) / quantiles as f64;
    if factor <= 2.0 {
        return spearman(x, y);
    }
    let prepare = |values: &[f64]| {
        let mut quantized: Vec<f64> = ranks(values)
            .into_iter()
            .map(|rank| ((rank + 0.333) / factor).trunc())
            .collect();
        let mean = quantized.iter().sum::<f64>() / quantized.len() as f64;
        quantized.iter_mut().for_each(|value| *value -= mean);
        quantized
    };
    Ok(normalized_dot(&prepare(x), &prepare(y)))
}

/// Three-level rank correlation (`THD_tictactoe_corr`).
///
/// Ranks below the lower third become -1, ranks above the upper third become
/// +1, and the middle becomes zero before taking a normalized dot product.
pub fn tictactoe(x: &[f64], y: &[f64]) -> Result<f64> {
    validate_pair(x, y)?;
    if x.len() < 3 {
        return Ok(0.0);
    }
    let lower = (1.0 / 3.0) * (x.len() - 1) as f64;
    let upper = (2.0 / 3.0) * (x.len() - 1) as f64;
    let prepare = |values: &[f64]| {
        ranks(values)
            .into_iter()
            .map(|rank| {
                if rank > upper {
                    1.0
                } else if rank < lower {
                    -1.0
                } else {
                    0.0
                }
            })
            .collect::<Vec<_>>()
    };
    Ok(normalized_dot(&prepare(x), &prepare(y)))
}

/// Kendall's tau-b with tie correction (`THD_ktaub_corr`).
///
/// This direct pair-counting implementation uses `O(n²)` time and constant
/// auxiliary storage. That is a useful tradeoff for small slice APIs; a later
/// dataset-scale implementation can add AFNI's `O(n log n)` merge-count path.
#[doc(alias = "THD_ktaub_corr")]
pub fn kendall_tau_b(x: &[f64], y: &[f64]) -> Result<f64> {
    validate_pair(x, y)?;
    if x.len() < 2 {
        return Ok(0.0);
    }
    let (mut concordant, mut discordant, mut tied_x, mut tied_y) = (0_u64, 0_u64, 0_u64, 0_u64);
    for first in 0..x.len() - 1 {
        for second in first + 1..x.len() {
            // Inputs are finite, so partial comparison is total here and, unlike
            // `total_cmp`, treats -0.0 and +0.0 as the tie that C sees.
            let x_order = x[first].partial_cmp(&x[second]).expect("finite values");
            let y_order = y[first].partial_cmp(&y[second]).expect("finite values");
            if x_order.is_eq() {
                tied_x += 1;
            }
            if y_order.is_eq() {
                tied_y += 1;
            }
            if !x_order.is_eq() && !y_order.is_eq() {
                if x_order == y_order {
                    concordant += 1;
                } else {
                    discordant += 1;
                }
            }
        }
    }
    let pairs = (x.len() * (x.len() - 1) / 2) as f64;
    let denominator = ((pairs - tied_x as f64) * (pairs - tied_y as f64)).sqrt();
    if denominator == 0.0 {
        Ok(0.0)
    } else {
        Ok((concordant as f64 - discordant as f64) / denominator)
    }
}

/// Rank-based quadrant correlation (`THD_quadrant_corr`).
#[doc(alias = "THD_quadrant_corr")]
pub fn quadrant(x: &[f64], y: &[f64]) -> Result<f64> {
    validate_pair(x, y)?;
    if x.len() < 2 {
        return Ok(0.0);
    }
    let midpoint = 0.5 * (x.len() - 1) as f64;
    let signs = |values: &[f64]| {
        ranks(values)
            .into_iter()
            .map(|rank| {
                if rank > midpoint {
                    1.0
                } else if rank < midpoint {
                    -1.0
                } else {
                    0.0
                }
            })
            .collect::<Vec<_>>()
    };
    Ok(normalized_dot(&signs(x), &signs(y)))
}

/// Distance measures supported by AFNI's `THD_distance` selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DistanceMetric {
    /// Euclidean (L2) distance.
    Euclidean,
    /// Manhattan (L1) distance.
    Manhattan,
}

/// Distance between equal-length slices (`THD_distance`).
#[doc(alias = "THD_distance")]
pub fn distance(x: &[f64], y: &[f64], metric: DistanceMetric) -> Result<f64> {
    validate_pair(x, y)?;
    let sum = x
        .iter()
        .zip(y)
        .map(|(&left, &right)| match metric {
            DistanceMetric::Euclidean => (left - right) * (left - right),
            DistanceMetric::Manhattan => (left - right).abs(),
        })
        .sum::<f64>();
    Ok(match metric {
        DistanceMetric::Euclidean => sum.sqrt(),
        DistanceMetric::Manhattan => sum,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pearson_covariance_and_weights() {
        let x = [1.0, 2.0, 3.0, 4.0];
        let y = [7.0, 5.0, 3.0, 1.0];
        assert!((pearson(&x, &y).unwrap() + 1.0).abs() < 1e-15);
        assert!((covariance(&x, &y).unwrap() + 10.0 / 3.0).abs() < 1e-15);
        assert!((weighted_pearson(&x, &y, &[1.0, 2.0, 3.0, 4.0]).unwrap() + 1.0).abs() < 1e-15);
        assert_eq!(pearson(&[1.0; 3], &[2.0, 3.0, 4.0]).unwrap(), 0.0);
        assert!(pearson(&x, &y[..3]).is_err());
        assert!(pearson(&[1.0, f64::NAN], &[1.0, 2.0]).is_err());
        assert!(weighted_pearson(&x, &y, &[0.0; 4]).is_err());
    }

    #[test]
    fn rank_correlations_handle_ties() {
        let x = [1.0, 2.0, 2.0, 4.0, 5.0];
        assert!((spearman(&x, &x).unwrap() - 1.0).abs() < 1e-15);
        assert!((kendall_tau_b(&x, &x).unwrap() - 1.0).abs() < 1e-15);
        let reverse = [5.0, 4.0, 3.0, 2.0, 1.0];
        assert!((spearman(&reverse, &[1.0, 2.0, 3.0, 4.0, 5.0]).unwrap() + 1.0).abs() < 1e-15);
        assert!((kendall_tau_b(&reverse, &[1.0, 2.0, 3.0, 4.0, 5.0]).unwrap() + 1.0).abs() < 1e-15);

        let ascending: Vec<f64> = (0..40).map(|value| value as f64).collect();
        let descending: Vec<f64> = ascending.iter().rev().copied().collect();
        assert!((quantile(&ascending, &ascending, 9).unwrap() - 1.0).abs() < 1e-15);
        assert!((quantile(&ascending, &descending, 9).unwrap() + 1.0).abs() < 1e-15);
        assert!((tictactoe(&ascending, &ascending).unwrap() - 1.0).abs() < 1e-15);
        assert!((tictactoe(&ascending, &descending).unwrap() + 1.0).abs() < 1e-15);
        assert!(quantile(&ascending, &descending, 1).is_err());
    }

    #[test]
    fn partial_quadrant_and_distance() {
        let control = [0.0, 1.0, 0.0, 1.0, 0.0, 1.0];
        let x = [0.0, 2.0, 2.0, 4.0, 4.0, 6.0];
        let y = [0.0, 0.0, 2.0, 2.0, 4.0, 4.0];
        assert!(partial_pearson(&x, &y, &control).unwrap().is_finite());
        assert!((quadrant(&x, &x).unwrap() - 1.0).abs() < 1e-15);
        assert_eq!(
            distance(&[0.0, 3.0], &[4.0, 0.0], DistanceMetric::Euclidean).unwrap(),
            5.0
        );
        assert_eq!(
            distance(&[0.0, 3.0], &[4.0, 0.0], DistanceMetric::Manhattan).unwrap(),
            7.0
        );
    }
}
