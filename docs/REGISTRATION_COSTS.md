# Registration matching costs

`registration_cost` implements the eleven costs advertised by `3dAllineate`:

| Short name | Long alias |
|---|---|
| `ls` | `leastsq` |
| `mi` | `mutualinfo` |
| `crM` | `corratio_mul` |
| `nmi` | `norm_mutualinfo` |
| `hel` | `hellinger` |
| `crA` | `corratio_add` |
| `crU` | `corratio_uns` |
| `lpc` | `localPcorSigned` |
| `lpa` | `localPcorAbs` |
| `lpc+` | `localPcor+Others` |
| `lpa+` | `localPcorAbs+Others` |

Names are case insensitive and accept an optional leading `-`. `hel` is the
default. `CostSpec` also parses composite multipliers with `*` or `:`, `+OLD`
for historical LPA composite weights, and `+ZZ`. For example:

```rust
use afni_core::registration_cost::{CostSpec, CostOptions, LocalBlocks, HistogramOptions};

// Source values have already been resampled onto the base sample positions.
let source: Vec<f32> = (0..1000).map(|i| (i % 71) as f32).collect();
let base: Vec<f32> = source.iter().map(|v| 80.0 - v).collect();
let cost: CostSpec = "lpc+hel:0.5+nmi:0.8+ZZ".parse()?;
let blocks = LocalBlocks::for_volume([10,10,10], [1.0;3], None, 0.0)?;
let histogram = HistogramOptions::clipped(&source, &base)?;
let options = CostOptions {
    blocks: Some(&blocks), histogram, ..Default::default()
};
let score = cost.evaluate(&source, &base, &options)?;
// Smaller scores are better. Set final_pass=true for the pure-LPC phase of ZZ.
# Ok::<(), afni_core::Error>(())
```

## Boundary of the API

This is the matching-cost layer, not a registration optimizer or a `3dAllineate`
CLI port. The caller supplies paired `f32` samples, optional weights/masks,
fixed histogram ranges, block geometry, and (when available) the warped mask
overlap fraction. Interpolation, source/base intensity preprocessing,
automasking, subsampling, smoothing and optimization are outside this module.
Consequently, evaluating raw images with default options is not equivalent to
running the entire `3dAllineate` command with its defaults.

`HistogramOptions::default()` corresponds to the low-level equal-width
histogram, using floor(n^0.33333333333) bins clamped to 3..255. To reproduce
3dAllineate's normally selected mostly-equal-width histogram, prepare
`HistogramOptions::clipped` once and supply the fixed source/base intensity
ranges from the registration setup. `equal_population` prepares boundaries
on the supplied reference sample arrays; the CLI's optional subsampling of
very large reference arrays remains the caller's responsibility. Custom
boundaries and explicit interior clip ranges are also supported.

`LocalBlocks::from_grid` ports `create_GA_BLOK_set`: ball, cube, rhombic
dodecahedron and truncated-octahedron lattices; x-fastest dense grids or
explicit sampled voxel coordinates; and the adaptive minimum block count.
`for_volume` selects the current default truncated octahedron with nominal
555-voxel volume, smoothing-radius adjustment, and minimum radius.
`from_indices` accepts already prepared neighborhoods. Geometry is reusable
across evaluations. `LocalOptions` explicitly supplies the LPC power and the
historical `UNWTBLOK` / `OLDWSUM` controls instead of reading environment variables.

The overlap fraction is the result of `GA_get_warped_overlap_fraction`: mask
hits divided by the smaller of the base-mask volume and the source-mask volume
in base-voxel units. No masks means `None` and no overlap term. The cost adds
`ov * max(0, 9.95 - 10*fraction)^2`, only when at least one histogram multiplier
is enabled, matching the nesting in C. The fraction can exceed one when voxel
sampling and physical mask volumes differ; finite nonnegative values are valid.

The C kernel accepts continuous weights for every metric. The 3dAllineate CLI
restricts `mi`, `nmi`, and `hel` to masks; `allows_continuous_weights` exposes
that policy for callers. Zero weights exclude histogram samples; block geometry
should normally be prepared from the intended matching mask.

## Numerical compatibility and intentional differences

The reference is AFNI checkout `f147ed2dd4a4d9a6032a28885f5af5968564da91`,
particularly `mri_genalign.c`, `mri_genalign_util.c` and `thd_correlate.c`.
This is **not** the distinct INCOR/3dQwarp cost family.

- `ls` is `1-abs(r)`, not raw squared intensity error. Means, sums, histogram
  counts, and local transforms retain C's `f32` arithmetic.
- In this C revision, standalone `THD_mutual_info_scl` returns
  `1.4427 * sum(p_joint * ln(p_joint))`, without subtracting marginal terms.
  The `mi` cost negates that result. This differs from the help-text formula.
  Composite costs instead use `sum(p_joint ln p_joint) - sum(p_marginal ln
  p_marginal)` in natural units. Both behaviors are deliberately preserved.
- `crM` uses `1-xrat*yrat` before the outer `1-abs(...)`; `crA` uses
  `1-0.5*(xrat+yrat)`. `crU` conditions source on base. C reverses the arrays
  and explicit outer ranges for CR but does **not** swap global clips or
  unequal-bin boundaries; Rust preserves that detail as well.
- Local correlation clips r at +/-0.9999, computes `z=ln((1+r)/(1-r))`,
  then averages `0.25*z*abs(z)^power`. LPA applies `1-abs` **after** averaging
  signed block scores. It is not the mean of absolute correlations.
- Bare `lpc+` and bare `lpa+` use the C CLI's initialized multipliers:
  hel=0.4, mi=0.2, nmi=0.2, crA=0.4, ov=0.4. The extended `lpa+...` parser
  changes mi to zero unless `+OLD` is supplied. This distinction exists in C
  despite the documented newer LPA defaults. `+ZZ` needs the caller to mark
  the final pass; this module does not run an optimizer or schedule phases.
- Degenerate/non-finite computed costs receive C's `1e38` penalty. Invalid
  inputs (non-finite samples, negative weights, all-zero weights, inconsistent
  lengths, invalid geometry/options) are explicit errors. Individual all-zero
  weighted blocks are skipped rather than contaminating the full score with NaN.
- Calls do not share a mutable histogram. For fewer than ten samples the raw
  histogram statistics are zero, as for a fresh C histogram. The stale-histogram
  reuse possible in C is intentionally excluded. The C auto-range scan's
  `if/else-if` behavior on monotonically increasing arrays is preserved.
- The C name parser compares only the first seven characters of long names.
  Thus all `corratio_*` names collide, as do all `localPcor*` names. Rust maps
  **each full advertised alias to its advertised function**, accepts no ambiguous
  prefix abbreviations, and rejects unknown/malformed composite modifiers rather
  than silently ignoring them. This is an intentional parser correction.
- Calls are deterministic and thread safe. Experimental `USE_FENV` randomized
  rounding is not emulated. No unsafe code or AFNI runtime dependency is added.

## Conformance tests

`tests/data/registration_cost_harness.c` includes the actual
`mri_genalign.c` to access its private setup pointer. The regeneration script
compiles the actual `thd_correlate.c` and `mri_genalign_util.c`, linking libmri
for supporting routines. It does not reimplement cost formulas in the oracle.
Fixtures record source revision and hashes. Compile settings disable fused
multiply-add and randomized rounding for reproducibility.

The fixture contains 19 cases with 247 cost results and 13 exact block-membership
comparisons. It covers weights/masks, positive/negative correlation, mixed-sign
blocks, unrelated/nonlinear samples, constant blocks, 9/10-sample boundaries,
auto-range behavior, custom bin counts/powers/boundaries, clipped and
equal-population preparation, custom composites, overlap enabled/disabled,
local powers, historical block weights, four shapes, anisotropic spacing,
sparse grids, 2D grids, and default smoothed volume geometry. Alias/modifier
parsing, the ZZ final pass, and invalid inputs have additional Rust tests.

```sh
cargo test --test registration_cost_conformance
AFNI_SRC=/path/to/afni AFNI_LIB=/path/to/targets_built \
  AFNI_CORE_LIVE=1 cargo test --test registration_cost_conformance
# To intentionally update the committed oracle:
AFNI_SRC=/path/to/afni AFNI_LIB=/path/to/targets_built \
  bash tests/data/regenerate_registration_cost_refs.sh
```

Ordinary tests need no AFNI installation. Live mode recompiles C and compares
Rust directly to fresh results. Scalar comparisons use `3e-6 + 3e-6*abs(C)`;
block membership is compared exactly. Platform float accumulation and libm
rounding differences are expected within that tolerance.
