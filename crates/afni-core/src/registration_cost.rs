// PUBLIC DOMAIN NOTICE: United States Government work; see LICENSE.
//! The eleven advertised `3dAllineate` matching costs, evaluated on paired samples.
//!
//! This ports `GA_scalar_costfun` / `GA_pearson_local` and the histogram routines
//! in `thd_correlate.c`, not the distinct `3dQwarp`/INCOR implementation. Inputs
//! are already resampled source and base intensities. Image interpolation,
//! smoothing, automasking, sampling and optimization belong to the caller.
//! Arithmetic intentionally uses AFNI's `f32` accumulators, returning `f64` costs
//! to minimize. Options replace C globals; calls are independent and thread safe.
//!
//! Compatibility details (including the surprising standalone MI formula and
//! long-name parser collisions in C) are in `docs/REGISTRATION_COSTS.md`.

mod histogram;
mod local;
use crate::{Error, Result};
pub use histogram::HistogramOptions;
pub use local::{BlockShape, LocalBlocks, LocalOptions};
use std::{fmt, str::FromStr};

fn invalid(name: &str, reason: &str) -> Error {
    Error::InvalidParameter {
        name: name.into(),
        reason: reason.into(),
    }
}

/// Advertised AFNI cost function. The default is Hellinger.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CostFunction {
    /// `ls`: 1 minus absolute global Pearson correlation.
    LeastSquares,
    /// `mi`: negative of AFNI's standalone THD_mutual_info_scl result.
    MutualInformation,
    /// `crM`: multiplicatively symmetrized conditional variance ratio.
    CorrelationRatioMultiplicative,
    /// `nmi`: joint entropy divided by the sum of marginal entropies.
    NormalizedMutualInformation,
    /// `hel`: negative Hellinger association measure.
    #[default]
    Hellinger,
    /// `crA`: additively symmetrized conditional variance ratio.
    CorrelationRatioAdditive,
    /// `crU`: source variance conditional on base, divided by source variance.
    CorrelationRatioUnsymmetric,
    /// `lpc`: signed, stretched local Pearson correlation.
    LocalPearsonSigned,
    /// `lpa`: 1 minus the absolute signed local score.
    LocalPearsonAbsolute,
    /// `lpc+`: signed local score plus histogram and overlap terms.
    LocalPearsonSignedPlus,
    /// `lpa+`: absolute local score plus histogram and overlap terms.
    LocalPearsonAbsolutePlus,
}
impl CostFunction {
    /// All eleven functions in AFNI help order.
    pub const ALL: [Self; 11] = [
        Self::LeastSquares,
        Self::MutualInformation,
        Self::CorrelationRatioMultiplicative,
        Self::NormalizedMutualInformation,
        Self::Hellinger,
        Self::CorrelationRatioAdditive,
        Self::CorrelationRatioUnsymmetric,
        Self::LocalPearsonSigned,
        Self::LocalPearsonAbsolute,
        Self::LocalPearsonSignedPlus,
        Self::LocalPearsonAbsolutePlus,
    ];
    /// Canonical short name and advertised long alias.
    pub fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::LeastSquares => ("ls", "leastsq"),
            Self::MutualInformation => ("mi", "mutualinfo"),
            Self::CorrelationRatioMultiplicative => ("crM", "corratio_mul"),
            Self::NormalizedMutualInformation => ("nmi", "norm_mutualinfo"),
            Self::Hellinger => ("hel", "hellinger"),
            Self::CorrelationRatioAdditive => ("crA", "corratio_add"),
            Self::CorrelationRatioUnsymmetric => ("crU", "corratio_uns"),
            Self::LocalPearsonSigned => ("lpc", "localPcorSigned"),
            Self::LocalPearsonAbsolute => ("lpa", "localPcorAbs"),
            Self::LocalPearsonSignedPlus => ("lpc+", "localPcor+Others"),
            Self::LocalPearsonAbsolutePlus => ("lpa+", "localPcorAbs+Others"),
        }
    }
    /// Whether spatial blocks are needed.
    pub fn is_local(self) -> bool {
        matches!(
            self,
            Self::LocalPearsonSigned
                | Self::LocalPearsonAbsolute
                | Self::LocalPearsonSignedPlus
                | Self::LocalPearsonAbsolutePlus
        )
    }
    fn is_plus(self) -> bool {
        matches!(
            self,
            Self::LocalPearsonSignedPlus | Self::LocalPearsonAbsolutePlus
        )
    }
    /// Whether 3dAllineate permits continuous weights (otherwise it uses masks).
    /// The numerical evaluator accepts weights for every metric, as the C kernel does.
    pub fn allows_continuous_weights(self) -> bool {
        !matches!(
            self,
            Self::MutualInformation | Self::NormalizedMutualInformation | Self::Hellinger
        )
    }
}
impl FromStr for CostFunction {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        let s = s.strip_prefix('-').unwrap_or(s);
        Self::ALL
            .into_iter()
            .find(|c| {
                let (a, b) = c.names();
                s.eq_ignore_ascii_case(a) || s.eq_ignore_ascii_case(b)
            })
            .ok_or_else(|| invalid("cost function", &format!("unknown AFNI cost {s:?}")))
    }
}
impl fmt::Display for CostFunction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.names().0)
    }
}

/// Multipliers for composite costs; MI here is the usual MI in natural units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompositeWeights {
    /// Hellinger multiplier (subtracted).
    pub hellinger: f64,
    /// Mutual information multiplier (subtracted).
    pub mutual_information: f64,
    /// Normalized MI multiplier (added).
    pub normalized_mutual_information: f64,
    /// Additive correlation-ratio cost multiplier (added).
    pub correlation_ratio: f64,
    /// Overlap penalty multiplier (added only when histogram terms are enabled).
    pub overlap: f64,
}
impl Default for CompositeWeights {
    /// The C CLI's bare `lpc+` AND bare `lpa+` defaults.
    fn default() -> Self {
        Self {
            hellinger: 0.4,
            mutual_information: 0.2,
            normalized_mutual_information: 0.2,
            correlation_ratio: 0.4,
            overlap: 0.4,
        }
    }
}
impl CompositeWeights {
    /// Defaults selected by C for an extended `lpa+...` specification.
    pub fn lpa_extended() -> Self {
        Self {
            mutual_information: 0.0,
            ..Self::default()
        }
    }
    fn has_histogram(self) -> bool {
        self.hellinger != 0.0
            || self.mutual_information != 0.0
            || self.normalized_mutual_information != 0.0
            || self.correlation_ratio != 0.0
    }
}

/// A cost plus optional `+hel*...+mi:...+nmi:...+crA:...+ov:...+ZZ` modifiers.
#[derive(Debug, Clone, PartialEq)]
pub struct CostSpec {
    /// Selected cost function.
    pub function: CostFunction,
    /// Composite multipliers. Ignored for non-composite costs.
    pub composite: CompositeWeights,
    /// `ZZ`: use only the local term when `CostOptions::final_pass` is true.
    pub pure_local_final: bool,
}
impl Default for CostSpec {
    fn default() -> Self {
        CostFunction::default().into()
    }
}
impl From<CostFunction> for CostSpec {
    fn from(function: CostFunction) -> Self {
        Self {
            function,
            composite: CompositeWeights::default(),
            pure_local_final: false,
        }
    }
}
impl FromStr for CostSpec {
    type Err = Error;
    fn from_str(text: &str) -> Result<Self> {
        let text = text.strip_prefix('-').unwrap_or(text);
        if let Ok(c) = text.parse::<CostFunction>() {
            return Ok(c.into());
        }
        let lower = text.to_ascii_lowercase();
        let function = if lower.starts_with("lpc+") {
            CostFunction::LocalPearsonSignedPlus
        } else if lower.starts_with("lpa+") {
            CostFunction::LocalPearsonAbsolutePlus
        } else {
            return Err(invalid(
                "cost specification",
                "expected an AFNI name or lpc+/lpa+ modifiers",
            ));
        };
        let mut spec: Self = function.into();
        if function == CostFunction::LocalPearsonAbsolutePlus
            && !lower.split('+').any(|t| t == "old")
        {
            spec.composite = CompositeWeights::lpa_extended();
        }
        // A '+' inside a scientific exponent is not a modifier separator.
        let rest = &lower[4..];
        let mut start = 0;
        let mut tokens = Vec::new();
        for (i, b) in rest.bytes().enumerate() {
            if b == b'+' && (i == 0 || rest.as_bytes()[i - 1] != b'e') {
                tokens.push(&rest[start..i]);
                start = i + 1;
            }
        }
        tokens.push(&rest[start..]);
        for token in tokens {
            match token {
                "zz" => spec.pure_local_final = true,
                "old" if function == CostFunction::LocalPearsonAbsolutePlus => {}
                _ => {
                    let (key, value) = token
                        .split_once(['*', ':'])
                        .ok_or_else(|| invalid("cost modifier", token))?;
                    let value: f64 = value
                        .parse()
                        .map_err(|_| invalid("cost multiplier", token))?;
                    if !value.is_finite() {
                        return Err(invalid("cost multiplier", "must be finite"));
                    }
                    match key {
                        "hel" => spec.composite.hellinger = value,
                        "mi" => spec.composite.mutual_information = value,
                        "nmi" => spec.composite.normalized_mutual_information = value,
                        "cra" => spec.composite.correlation_ratio = value,
                        "ov" => spec.composite.overlap = value,
                        _ => return Err(invalid("cost modifier", token)),
                    }
                }
            }
        }
        Ok(spec)
    }
}

/// Evaluation settings for already paired samples. No environment variables are read.
#[derive(Debug, Default, Clone)]
pub struct CostOptions<'a> {
    /// Optional nonnegative weights, one per sample; zero masks a sample.
    pub weights: Option<&'a [f32]>,
    /// Histogram ranges and bin settings, source first, base second.
    pub histogram: HistogramOptions,
    /// Required for local costs; indexes refer to the supplied sample arrays.
    pub blocks: Option<&'a LocalBlocks>,
    /// Local power and historical weighting switches.
    pub local: LocalOptions,
    /// AFNI warped-mask overlap: hits / min(base mask volume, source mask volume
    /// in base-voxel units). None means masks absent.
    pub overlap_fraction: Option<f32>,
    /// Select the pure-local phase for a specification containing `ZZ`.
    pub final_pass: bool,
}

impl CostSpec {
    /// Evaluate a cost to minimize, matching `GA_scalar_costfun` on prepared samples.
    ///
    /// Non-finite samples, negative weights, zero total weight, and invalid settings
    /// return errors. Degenerate/non-finite numerical costs return C's 1e38 penalty.
    /// Fewer than ten samples produce AFNI's fresh-histogram fallback (zero raw
    /// histogram statistics); no stale C histogram state is retained.
    pub fn evaluate(&self, source: &[f32], base: &[f32], options: &CostOptions<'_>) -> Result<f64> {
        validate_samples(source, base, options.weights)?;
        let c = self.function;
        let mut value = if c.is_local() {
            let blocks = options
                .blocks
                .ok_or_else(|| invalid("local cost", "requires spatial blocks"))?;
            let r = blocks.evaluate(source, base, options.weights, &options.local)? as f64;
            if matches!(
                c,
                CostFunction::LocalPearsonAbsolute | CostFunction::LocalPearsonAbsolutePlus
            ) {
                1.0 - r.abs()
            } else {
                r
            }
        } else if c == CostFunction::LeastSquares {
            return Ok(finite_cost(
                1.0 - (pearson(source, base, options.weights) as f64).abs(),
            ));
        } else {
            0.0
        };
        if c.is_local() && (!c.is_plus() || (self.pure_local_final && options.final_pass)) {
            return Ok(finite_cost(value));
        }
        if c.is_plus() {
            let w = self.composite;
            if [
                w.hellinger,
                w.mutual_information,
                w.normalized_mutual_information,
                w.correlation_ratio,
                w.overlap,
            ]
            .iter()
            .any(|v| !v.is_finite())
            {
                return Err(invalid("composite weights", "must be finite"));
            }
            if w.has_histogram() {
                let h = histogram::statistics(source, base, options.weights, &options.histogram)?;
                value += -w.hellinger * h.hel as f64 - w.mutual_information * h.mi as f64
                    + w.normalized_mutual_information * h.nmi as f64
                    + w.correlation_ratio * (1.0 - (h.cra as f64).abs());
                if let Some(overlap) = options.overlap_fraction {
                    if !overlap.is_finite() || overlap < 0.0 {
                        return Err(invalid(
                            "overlap fraction",
                            "must be finite and nonnegative",
                        ));
                    }
                    let penalty = (9.95_f32 - 10.0 * overlap).max(0.0);
                    value += w.overlap * penalty as f64 * penalty as f64;
                }
            }
        } else {
            // CR reverses arguments in GA_scalar_costfun (essential for crU).
            let h = if matches!(
                c,
                CostFunction::CorrelationRatioMultiplicative
                    | CostFunction::CorrelationRatioAdditive
                    | CostFunction::CorrelationRatioUnsymmetric
            ) {
                histogram::statistics(base, source, options.weights, &options.histogram.reversed())?
            } else {
                histogram::statistics(source, base, options.weights, &options.histogram)?
            };
            value = match c {
                CostFunction::MutualInformation => -(h.standalone_mi as f64),
                CostFunction::NormalizedMutualInformation => h.nmi as f64,
                CostFunction::Hellinger => -(h.hel as f64),
                CostFunction::CorrelationRatioMultiplicative => 1.0 - (h.crm as f64).abs(),
                CostFunction::CorrelationRatioAdditive => 1.0 - (h.cra as f64).abs(),
                CostFunction::CorrelationRatioUnsymmetric => 1.0 - (h.cru as f64).abs(),
                _ => unreachable!(),
            };
        }
        Ok(finite_cost(value))
    }
}

fn validate_samples(x: &[f32], y: &[f32], weights: Option<&[f32]>) -> Result<()> {
    if x.len() != y.len() {
        return Err(invalid("cost samples", "source and base lengths differ"));
    }
    if x.iter().chain(y).any(|v| !v.is_finite()) {
        return Err(invalid("cost samples", "must be finite"));
    }
    if let Some(w) = weights {
        if w.len() != x.len() {
            return Err(invalid("cost weights", "length differs from samples"));
        }
        if w.iter().any(|v| !v.is_finite() || *v < 0.0)
            || w.iter().map(|v| *v as f64).sum::<f64>() <= 0.0
        {
            return Err(invalid(
                "cost weights",
                "must be finite, nonnegative, and have positive sum",
            ));
        }
    }
    Ok(())
}

// Deliberately independent of correlation::pearson: AFNI's GA path uses float
// means and two-pass float sums, not the existing double-precision API.
fn pearson(x: &[f32], y: &[f32], weights: Option<&[f32]>) -> f32 {
    if x.len() < 2 {
        return 0.0;
    }
    let (mut xm, mut ym, mut ws) = (0.0_f32, 0.0_f32, 0.0_f32);
    for i in 0..x.len() {
        let w = weights.map_or(1.0, |w| w[i]);
        xm += w * x[i];
        ym += w * y[i];
        ws += w;
    }
    xm /= ws;
    ym /= ws;
    let (mut xv, mut yv, mut xy) = (0.0_f32, 0.0_f32, 0.0_f32);
    for i in 0..x.len() {
        let w = weights.map_or(1.0, |w| w[i]);
        let a = x[i] - xm;
        let b = y[i] - ym;
        xv += w * a * a;
        yv += w * b * b;
        xy += w * a * b;
    }
    if xv <= 0.0 || yv <= 0.0 {
        0.0
    } else {
        xy / (xv * yv).sqrt()
    }
}

// GA_scalar_costfun replaces any non-finite numerical result with BIGVAL.
fn finite_cost(value: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        1e38
    }
}
