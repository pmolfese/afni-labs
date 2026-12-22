# Registration measurements on Apple M4 Max

One local masked T1 (256³, 1 mm) and both native smoothwm surfaces.
Targets were AFNI's skull-stripped MNI152 2009 and Colin27 templates at
1 mm. The input volumes had different storage orientations. No test
anatomy is included here. These are engineering checks on one participant.

## Dense scoring and strain

See the [level-three replay and full 1 mm comparisons](QWARP_DIAGNOSTICS.md#dense-scoring-and-strain)
for candidate-level timing and the cost of enabling dense strain throughout
the local sweep. The earlier tables below used different system loads.

## Powell NEWUOA

The [optimizer experiment](QWARP_DIAGNOSTICS.md#powell-newuoa) compares
the full CPU and device-assisted NEWUOA fits with the default search,
two level cutoffs and a dense early fit.

## Ordered local refinement

See the [ordered 1 mm results](QWARP_DIAGNOSTICS.md#ordered-local-refinement)
for the full CPU and Metal runs, the timing cost of ordered updates and
the comparison with fixed AFNI displacement fields.

## Updated 1 mm global fit

See the [level-zero comparison](QWARP_DIAGNOSTICS.md#updated-global-fit)
for the previous CPU and Metal measurements. The remaining tables document
the earlier implementation with cubic global support and fixed weights.

## Original Hermite refinement

The test used the same subject and templates as the original measurements
below. See [reproduction commands and implementation limits](README.md).
AFNI 26.3.16 ran `3dQwarp -minpatch 17 -nopad`. The table below uses the original eight-thread C images.
See [the 1 mm field study](QWARP_DIAGNOSTICS.md) for the new four-thread
C runs with saved fields. In the matched test, both programs
received the **same affine-resampled T1**, with identity initialization
for the nonlinear fit. In the native test, Rust used the original T1 and
composed the saved affine with the nonlinear pull. All correlations here
use the fixed mask **base > 0**. The native and matched tests differ in
interpolation history and fit-time smoothing.

| Pearson correlation at 1 mm | MNI152 | N27 |
|---|---:|---:|
| Template vs C | 0.778824 | 0.776621 |
| Template vs Hermite, matched | 0.779075 | 0.784177 |
| C vs Hermite, matched | 0.915849 | 0.885259 |
| Template vs Hermite, native | 0.768778 | 0.778656 |
| Template vs seven-trial preview, native | 0.648967 | 0.682551 |
| C vs Hermite, native | 0.900755 | 0.878601 |
| C vs seven-trial preview, native | 0.772731 | 0.794268 |

The target correlations are close. Direct comparisons reveal substantial
local differences. During development a patch-local correlation with
frozen outside strain scored 0.8244 and 0.8368 against the templates.
It gave poorer agreement with C (0.8459 and 0.8127) and higher maximum
sampled Jacobians (4.65 and 6.43). The selected version uses phase-wide
statistics and the default 2.345 voxel fit blur. These are development
data from one participant, with no independent validation cohort.

### Timings on the matched input

Release build on Metal, seconds. GPU entries are medians of three fresh
runs after a warm-up. CPU entries are single runs of the same Rust
search. Several other workloads were active throughout this comparison.
Timing ratios are illustrative and sensitive to contention. They compare
the two Rust backends. No C speedup is inferred. The wall measurement
includes loading, device startup, interpolation, field export and file
I/O. The refinement measurement excludes those steps.

| 1 mm measurement | MNI152 | N27 |
|---|---:|---:|
| GPU seven-trial refinement | 0.2524 | 0.1307 |
| GPU Hermite refinement | 1.2894 | 1.3268 |
| GPU Hermite wall time | 2.0629 | 1.8481 |
| Serial CPU Hermite refinement | 96.7631 | 104.9666 |
| Observed CPU / GPU refinement time | 75.0× | 79.1× |

### Field agreement

The [full-resolution comparison](QWARP_DIAGNOSTICS.md) used four OpenMP
threads for C and the same aligned T1 source for both implementations.
Both programs also ran from identical 3 mm inputs. Each 1 mm base and aligned
T1 was Gaussian filtered (SciPy sigma 1 voxel), subsampled at indices
0, 3, 6, … along each axis, and set to zero where the corresponding
unfiltered sample was zero. The grid axes were scaled by three. AFNI
used two OpenMP threads with the same minimum patch width and no padding.
The physical minimum patch width is consequently three times larger.
The following distances are Euclidean differences of **residual DICOM
pull vectors** within the fixed positive base mask.

| Difference in mm, median / p95 / maximum | MNI152 | N27 |
|---|---:|---:|
| C vs Rust GPU, 1 mm | 1.02 / 4.51 / 15.75 | 1.37 / 6.94 / 15.55 |
| C vs Rust CPU, 1 mm | 1.07 / 5.47 / 16.38 | 1.35 / 6.59 / 15.65 |
| C vs Rust GPU, 3 mm | 1.45 / 3.24 / 6.90 | 2.16 / 5.69 / 15.52 |
| Rust CPU vs GPU, 3 mm | 0.34 / 0.92 / 6.50 | 0.42 / 1.25 / 5.25 |
| Rust CPU vs GPU, 1 mm | 0.42 / 2.00 / 10.26 | 0.46 / 1.52 / 10.41 |

The CPU and GPU use different floating-point reductions, and each fit
makes its own sequence of acceptance decisions. Their fitted pulls can
diverge locally. CPU/GPU image correlations at 1 mm were 0.974538 and
0.977266. Treat the search as experimental. The field differences are
between optimizers and give no ground truth on anatomical error.

### Independent replay on the native input

* The combined Rust fields replayed in `3dNwarpApply` with linear
  interpolation to within 0.00039 intensity units at every voxel.
* Finite-difference Jacobians were positive throughout both grids.
  Minima were 0.145 and 0.306, maxima 2.235 and 2.200. This samples
  the grid and cannot rule out every subvoxel fold.
* The 303,593 native smoothwm vertices remained in bounds and triangle
  arrays matched exactly. The 95th percentile round-trip error through
  the exported fields was below 0.032 mm per hemisphere. For the same
  fit, GPU and CPU inverse vertex positions differed by at most
  0.00017 mm. Two GPU inverse calls plus coordinate conversion took
  0.088 and 0.022 seconds in single runs excluding surface file I/O.

## Original affine and seven-trial preview measurements

### Speed

Release build, wgpu 30 on Metal. One warm-up followed by three fresh
processes per mode. Medians in seconds. Run
`python3 crates/afni-gpu/tools/bench.py BASE SOURCE` from the workspace root.
Wall times include startup, loading, device setup, fitting, resampling
and writing uncompressed NIfTI plus the affine. The nonlinear run also
writes the full combined field. Optional surface I/O and mapping are
excluded. First-use shader compilation can add time.

| Measurement | MNI152 | N27 |
|---|---:|---:|
| Affine trials, both backends | 531 | 666 |
| Serial Rust CPU affine fit | 1.1391 | 2.1601 |
| GPU affine fit | 0.0298 | 0.0377 |
| Fit speedup | 38.2× | 57.3× |
| CPU affine wall time | 1.2935 | 2.2555 |
| GPU affine wall time | 0.1428 | 0.1275 |
| GPU nonlinear refinement alone | 0.1309 | 0.0981 |
| GPU affine plus nonlinear wall time | 0.3297 | 0.2540 |

The CPU and GPU run the same Rust optimizer with different numerical
reductions. The CPU is single-threaded. The comparison does not measure
a speedup over AFNI's optimizer. The C reference used AFNI 26.3.16
with 8 OpenMP threads, `3dAllineate -cmass -twopass -warp affine_general
-cost ls -final linear` and `3dQwarp -minpatch 17 -nopad` on the Rust
affine image. Each C run used a different search and weighting schedule
from Rust. The C nonlinear run also interpolated an already aligned
source, while Rust sampled the original image with the composed pull.

### Image agreement

Full-resolution Pearson correlation within the fixed mask **base > 0**.
Values outside the moving brain still count inside this mask. The
optimizer uses a different objective. No common-background voxels
are included in these reported correlations.

| Result | MNI152 | N27 |
|---|---:|---:|
| Rust affine, CPU | 0.471406 | 0.525589 |
| Rust affine, GPU | 0.471407 | 0.525609 |
| AFNI 3dAllineate | 0.480085 | 0.528889 |
| Rust nonlinear, GPU | 0.648967 | 0.682551 |
| Rust nonlinear, CPU with GPU affine | 0.648963 | 0.682577 |
| AFNI 3dQwarp from Rust affine | 0.778824 | 0.776621 |

The simplified cubic model improves this measure but leaves a substantial
gap to 3dQwarp. Treat the nonlinear result as experimental. Higher
correlation alone cannot establish anatomically correct registration.

### Transform and surface checks

* AFNI application of the Rust affine with linear interpolation and float
  output differed from Rust by at most 0.0054 intensity units.
  `3dNwarpApply` with the combined Rust displacement differed by at most
  0.00041. This tests file layout, direction and interpolation separately
  from the choice of optimum.
* All 303,593 vertices were inside both base grids. Compared with the
  independent C affine, median per-hemisphere distances were 0.46–0.49 mm
  on MNI152 and 0.54–0.59 mm on N27. These are differences between fits.
* GIFTI triangle indices matched exactly. Pulling the transformed vertices
  back through the sampled nonlinear field gave 95th percentile errors
  below 0.020 mm for both hemispheres on each template.
* The minimum finite-difference Jacobian determinant of the complete
  DICOM pull was 0.329 for MNI152 and 0.302 for N27. No nonpositive
  determinants were observed at sampled grid points.
* With the same affine initialization, the 95th percentile of CPU/GPU
  displacement disagreement was below 0.000018 mm on both templates.
  Close scores can change discrete patch choices. Differences exceeded
  0.01 mm at 5,294 MNI152 and 40,950 N27 voxels, with maxima of 0.953
  and 2.003 mm. Independent affine initialization can further amplify
  differences. Use `--apply-affine` for controlled comparisons.
* Only Metal was exercised on hardware. Native Windows and Linux
  backends still need their own adapter and numerical checks.
