# Why the 1 mm 3dQwarp and Rust pulls differ

See the [regional Dice comparison](DICE.md) for anatomical overlap with
FreeSurfer and SynthSeg template labels on these same fields.

## Restarting after level 2

### Where the searches split

A private build of AFNI 26.3.18 saved the incoming field immediately
before the first optimized box of level 3. The C control reloaded the
same three arrays on entry to that level, before rebuilding strain.
The [checkpoint converter](tools/restart_qwarp.py) wrote them in DICOM
mm for Rust. Both 1 mm grids round-tripped with zero displacement error.
The GPU uploaded the residuals directly, avoiding loss of low bits from
adding and subtracting the voxel index. Both targets used the original
affine-resampled T1, identity affine, no padding and 17³ final patches.

NEWUOA uses 12 coefficients for each cubic patch. Both searches evaluate
the same 14 starting points and prefer evaluation 4. The first new
proposal, **evaluation 15**, improves the best score in both searches.
Its coefficients have already diverged. A proposal that improves the
running best is distinct from the patch update that changes the field.
The latter happens once, when NEWUOA returns.

| First box, one-based evaluations | MNI152 | Colin27 |
|---|---:|---:|
| Inclusive IJK bounds | 8–88, 8–102, 1–77 | 1–63, 1–79, 1–65 |
| Largest initial cost difference relative to trial 1 | 2.01e−8 | 2.16e−7 |
| Largest coefficient difference at trial 15, voxels | 0.0000137 | 0.0001604 |
| First different running-best decision by ordinal | 56 | 48 |
| C / GPU evaluations | 127 / 127 | 127 / 112 |
| C / GPU selected evaluation | 125 / 126 | 124 / 105 |
| Largest committed coefficient difference, voxels | 0.318 | 0.365 |
| Median / p95 / max field difference in the box, mm | 0.028 / 0.324 / 0.565 | 0.030 / 0.361 / 0.659 |

For the last row, C composed both winners onto the common incoming
field. The control using the C winner reproduced the field entering
patch 2 exactly. These distances isolate the selected coefficients.
After evaluation 14, comparing equal ordinals can compare different
proposals. After the first commit, overlapping patches can also see
different incoming displacements.

**Isolating the optimizer.** Feeding all 127 C scores per template to
the [Rust optimizer](../afni-core/src/qwarp/hermite/newuoa.rs) reproduced
every f32 proposal and both commits exactly. Replaying the GPU costs
also reproduced their own proposals and commits. This required a fix
to BIGLAG. On Colin27, the previous Rust implementation first disagreed
at evaluation 44 even with C costs. Evaluating the polynomial at angle
zero used `a + (b + u)`. AFNI seeds TAUBEG with `(a + b) + u`. Rounding
changed which of two nearly equidistant interpolation points was
replaced. Rust now explicitly seeds the angular search.

**Isolating the scorer.** Substituting just the GPU's first 14 relative
image scores into C's cost sequence reproduces the GPU coefficients at
evaluation 15 exactly. Substituting only relative strain penalties leaves
the C proposal unchanged. Two comparisons of intermediate voxel arrays
explain the largest initial errors.

* **MNI152, trial 4.** With identical input arrays, summing both sets of
  interpolated intensities with the same f64 moment calculation leaves
  a relative difference of 1.59e−10. The GPU result differed by 2.01e−8.
  No voxel switched sides of a clip limit. Most of this error arose in
  computing and reducing the weighted image moments.
* **Colin27, trial 14.** One weighted voxel at zero-based IJK (49, 63, 28)
  crosses the upper clip limit. The source coordinates round to the same
  f32 values. C interpolates 109.9919281 and Metal gives 109.9919434,
  exactly the upper limit. The inclusive test replaces the value and
  changes its weight. That voxel alone changes the score by 2.168e−7.
  Swapping just trial 14 moves the next proposal by 0.0001553 voxels.
  Changing the inclusion rule would change the AFNI objective.

**Scoring the same moves.** C rescored all 239 GPU proposals on the
original field. A control replay of the 254 C proposals matched their
recorded costs and penalties exactly. On each GPU path just one
running-best decision flipped under C, at trial 126 on MNI152 and 102
on Colin27. For MNI152, C would have selected GPU proposal 125 instead
of 126. For Colin27 both scorers ultimately chose GPU proposal 105.
The first two rows below are independently optimized winners. Lower
cost is better within a column.

| First committed update scored by C | MNI152 | Colin27 |
|---|---:|---:|
| AFNI Powell | **−0.842542970** | −0.608013082 |
| GPU Powell | −0.842533570 | **−0.608062082** |
| GPU batched diagonal | −0.842478879 | −0.608019755 |

### Full-resolution comparison

Both solvers visited 9,554 boxes on MNI152 and 7,804 on Colin27 after
level 2, with exactly matching origins, widths and sweep order. Neither
the hybrid nor the all-Powell GPU run reproduced a complete C coefficient
vector exactly. The final C displacements matched the earlier unmodified
AFNI 26.3.16 references voxel for voxel. The comparison below uses the
new 26.3.18 runs. Each entry gives median / p95 Euclidean pull distance
to C in mm over positive template voxels.

| Dense GPU fit | MNI152 | Colin27 |
|---|---:|---:|
| Independent, Powell through 2 | 0.564 / 1.680 | 0.556 / 1.597 |
| AFNI checkpoint, batched from level 3 | 0.537 / 1.514 | 0.519 / 1.354 |
| Independent, Powell through 3 | 0.542 / 1.745 | 0.556 / 1.697 |
| AFNI checkpoint, Powell through 3 | **0.487 / 1.217** | **0.515 / 1.370** |
| AFNI checkpoint, Powell through the last patch | 0.440 / 1.122 | 0.452 / 1.216 |

Comparing the two Powell-through-3 rows holds the local search strategy
constant. The common start reduced p95 disagreement by **30.2% on MNI152
and 19.2% on Colin27**. The additional benefit from running Powell on
all finer levels was 0.095 and 0.154 mm respectively. The batched
restart alone had a slightly smaller p95 than Powell through 3 on
Colin27. No change to the default optimizer is implied.

| Timing in seconds | MNI152 | Colin27 |
|---|---:|---:|
| AFNI elapsed at entry to level 3 | 143.8 | 119.3 |
| AFNI from there through final output | 1,085.2 | 1,023.2 |
| Full AFNI run including output | 1,229.0 | 1,142.5 |
| Independent GPU Powell through 3, refinement / whole command | 14.58 / 14.79 | 15.30 / 15.44 |
| Restart GPU Powell through 3, refinement / whole command | 11.71 / 12.03 | 11.31 / 11.52 |
| Restart GPU all Powell, refinement / whole command | 320.85 / 321.21 | 324.14 / 324.50 |

The two fast GPU rows are medians of three additional alternating runs
on an M4 Max using Metal, without concurrent GPU registrations. All 12
repeated fields matched the traced or independent originals exactly.
Other times are single runs. C used four OpenMP threads. CPU jobs
overlapped, and the all-Powell GPU runs shared resources with other
work. These are observed runtimes for different search schedules.
Dependent Powell trials require individual readbacks. A restart time
**excludes** creating and converting the AFNI checkpoint. For a new
registration starting with an affine-resampled input, the independent
GPU fit is faster than making a C checkpoint first.

### Does it improve agreement with SyN?

There is **no consistent move toward SyN**. For the hybrid solver, the
checkpoint changes p95 distance to the SyN pull from 6.204 to 6.727 mm
on MNI152 and from 5.910 to 5.840 mm on Colin27. Agreement with AFNI
and agreement with SyN are different targets.

Each entry below gives global Pearson r / mean local r². Every field
was applied to the same affine-aligned source with AFNI
`3dNwarpApply -interp linear -ainterp linear`. The mask is the positive
template. Local windows are 9³ voxels centered in that mask, with
zero padding outside the grid. Constant windows contribute zero.
These evaluation metrics are separate from the fitted objectives.

| Method | MNI152 | Colin27 |
|---|---:|---:|
| Independent GPU Powell through 3 | 0.7800 / 0.5644 | 0.7804 / 0.4772 |
| Restart GPU Powell through 3 | 0.7818 / 0.5675 | 0.7805 / 0.4775 |
| Restart GPU all Powell | 0.7831 / 0.5692 | 0.7830 / 0.4808 |
| AFNI 3dQwarp | 0.7830 / 0.5688 | 0.7846 / 0.4823 |
| ANTs SyNOnly | 0.7630 / 0.6553 | 0.7680 / 0.5538 |

The [SyN control](tools/syn_control.py) used ANTsPyX 0.6.3 in single
precision on four ITK threads. It starts at identity on the same
affine-aligned source, independently of the AFNI field. The only linear
transform written by ANTs was verified as identity. CC radius 4,
iteration limits 100/70/50/20, shrink factors 8/4/2/1, gradient step 0.1,
flow sigma 3 and total sigma 0 gave registration times of 755.5 and
586.3 seconds. On Colin27 the saved transforms were reapplied in ITK
to check the exported vector convention. MNI152 used ANTs' returned
warped image directly. The common AFNI sampler reproduced both within
0.000031 intensity units, and the GPU outputs within 0.0005. All
compared final fields had positive sampled Jacobians.

AFNI's objective uses clipped, weighted global correlation. This SyN
configuration optimizes local CC. Each family scores higher on its
related measure. These are two targets for **one participant**, with
no independent landmarks or anatomical labels. This experiment tests
numerical agreement and image fit. It cannot establish superiority in
anatomical alignment.

### Reproducing the checkpoint experiment

Run the [level-three trace](#replaying-penalized-patches) on the original
full schedule. Stopping with a smaller maximum level can change the
terminal sweep. Use private directories outside the repository. Generate
two more copies of the C probe with `--resume` and `--rescore`, and compile
each as in [the build instructions](#replaying-a-fresh-pair-of-patches).
These commands assume absolute paths, a saved `--strain` prefix `$first`
ending in `patch1`, and fresh directories.

```sh
umask 077
tools=crates/afni-gpu/tools
python3 "$tools/trace_qwarp.py" "$afni_src" "$work/resume" --resume
python3 "$tools/trace_qwarp.py" "$afni_src" "$work/rescore" --rescore
# Build each generated 3dQwarp.c as trace in its own folder.
python3 "$tools/restart_qwarp.py" checkpoint "$first" "$base" "$work/level2.nii"
printf '1 0 0 0 0 1 0 0 0 0 1 0\n' > "$work/id.aff12.1D"
"$bin" "$base" "$aligned" "$work/gpu" --backend gpu --qwarp --hermite \
    --apply-affine "$work/id.aff12.1D" --dense-strain --newuoa-through 3 \
    --level2-warp "$work/level2.nii" --trace-restart
tsv="$work/gpu.restart.tsv"
QWARP_C_FIRST="$first.txt" QWARP_RESTART="$tsv" \
    cargo test --release --locked -p afni-core --lib replay_restart_model -- --ignored --nocapture
python3 "$tools/restart_qwarp.py" rows "$first" "$tsv" "$work/rescore/rows.txt"
for mode in resume rescore; do
    (cd "$work/$mode" && ln -s "$first.bin" in.bin &&
        OMP_NUM_THREADS=4 ./trace -base "$base" -source "$aligned" \
            -prefix fit.nii -minpatch 17 -nopad -verb -verb)
done
python3 "$tools/restart_qwarp.py" compare "$first" "$tsv" \
    "$work/rescore/costs.txt" "$work/trials.csv"
python3 "$tools/restart_qwarp.py" updates "$work/resume/accepted.txt" "$tsv" "$work/commits.csv"
```

`--resume` writes the level, inclusive low/high IJK corners and normalized
axis-major coefficients to `accepted.txt`.
The commit comparison checks the entire box sequence and reports
GPU minus C coefficients in base voxels. `--rescore` evaluates the C and
Rust sequences on patch 1 and saves the interpolated image and composed
XYZ displacements at input rows 1, 4 and 14. To inspect other points,
place those vectors at those rows in a fresh replay. The per-voxel
Metal diagnosis used a separate debug copy of `dense_patch` that saved
the corresponding pre-clip values and displacements. Production
registration does not read those arrays back for each candidate.

For the independent SyN comparison install `antspyx`, `numpy`, `nibabel`
and `scipy` in a separate Python environment. Repeat the following
comparison for each GPU or C warp, with a fresh output prefix.

```sh
ITK_GLOBAL_DEFAULT_NUMBER_OF_THREADS=4 python3 "$tools/syn_control.py" \
    "$base" "$aligned" "$work/syn"
3dNwarpApply -master "$base" -source "$aligned" -interp linear -ainterp linear \
    -nwarp "$work/syn/warp.nii" -prefix "$work/syn-linear.nii"
3dNwarpApply -master "$base" -source "$aligned" -interp linear -ainterp linear \
    -nwarp "$work/gpu_WARP.nii" -prefix "$work/gpu-linear.nii"
python3 "$tools/compare_qwarp.py" "$base" "$work/syn-linear.nii" \
    "$work/gpu-linear.nii" --local-cc --fields "$work/syn/warp.nii" "$work/gpu_WARP.nii"
```

## Dense scoring and strain

The optional [dense GPU path](src/dense.wgsl) reproduces the C winner
in eight fixed level-three candidate sets. The previous sampled GPU
path agrees in one. Independent full fits still differ. I kept the
faster sampled default and exposed the new path as `--dense-strain`.

### Individual scores with a common incoming field

A private AFNI 26.3.18 build recorded the first two optimized patches
and patches 27 and 28 of level 3 on both templates. Each replay starts
from the field that C actually committed before that patch, with the same
blurred images, automatic weights, incoming warped intensities, coefficients
and outside energy. The host reconstructs the fixed outside image moments.
This isolates the patch calculation. It does not test cumulative error in
the GPU's running whole-image totals.

The [Rust CPU scorer](../afni-core/src/qwarp/hermite/ordered/trace.rs)
is an independent dense control. The [Metal replay](src/hermite/trace.rs)
runs the production WGSL kernels, scoring the C vectors in groups of 14.
It checks both the absolute cost computed from the GPU moments and the
GPU's own change in cost relative to the zero trial. The old sampled
GPU scorer estimates the change from the same dense baseline, using
its own sampled zero. A lower cost is better.

| Template | Patch | Trials | C / dense best | Sampled best | Max dense cost error | Max sampled cost error |
|---|---:|---:|---:|---:|---:|---:|
| MNI152 | 1 | 127 | 125 | 125 | 2.92e−7 | 1.63e−4 |
| MNI152 | 2 | 127 | 120 | 103 | 5.65e−7 | 9.15e−5 |
| MNI152 | 27 | 127 | 124 | 120 | 1.02e−6 | 1.87e−4 |
| MNI152 | 28 | 127 | 127 | 113 | 6.41e−7 | 1.58e−3 |
| Colin27 | 1 | 127 | 124 | 126 | 4.12e−7 | 3.76e−5 |
| Colin27 | 2 | 127 | 127 | 111 | 2.16e−7 | 2.76e−4 |
| Colin27 | 27 | 104 | 100 | 101 | 8.78e−7 | 8.09e−5 |
| Colin27 | 28 | 84 | 83 | 71 | 7.20e−7 | 1.01e−4 |

The table uses one-based evaluation indices. Across **950 proposals** the
median absolute cost error fell from 4.28e−5 to 1.66e−8. The dense GPU
penalty differed from C by at most 1.75e−8. The CPU, GPU and incremental
GPU costs all ranked the same trial first as C in each set. Two additional
bounded probes per box (compression and twist) run after the optimizer
returns, before the regular final evaluation reloads the actual winner.
Including these and eight final evaluations gives 974 comparisons.
Maximum absolute penalty error was 9.64e−8 and maximum error in cost
change was 1.20e−6 or less. The remaining largest objective discrepancy
was in the image term. C and GPU have different interpolation rounding
and reduction orders. The replay alone cannot apportion these effects.

The same 974 rows took **24.608 s on serial Rust CPU and 0.742 s on
Metal**, about **33×** for dense scoring. These are sums of per-patch
scoring timers from one sequential control pass on an M4 Max. Timers
exclude reading the traces, building the CPU basis cache, creating
pipelines and uploading the field. They include CSV row writes and GPU
readbacks. The replay can batch recorded proposals which would be
dependent during NEWUOA. This ratio applies only to fixed-candidate replay.

### What changed in the penalty

* Compose each increment by trilinearly sampling the incoming displacement
  at the displaced point. Use every positive weight for the image term
  and every voxel for strain, including sites outside the weight mask.
* Follow `IW3D_load_energy` and `hexahedron_energy`. Average parallel
  edges at opposite corners, add identity, clamp the determinant to
  0.1–10 and include vorticity in shear. Sum fourth powers of bulk and
  shear excesses above one. Apply the fourth root after adding the
  fixed outside energy. Level 3 uses half the usual factor.
* An 8 × 8 × 4 workgroup tile shares 9 × 9 × 5 composed displacements.
  Repeat the final corner at a patch face. A zero increment can therefore
  have a different energy from the previously stored box. Remove the
  stored contribution before adding each candidate. Rebuild whole-grid
  strain on entry to each penalized level and commit boxes in sweep order.
  GPU totals use f32. AFNI sums outside energy in double precision.

### Independent full-resolution fits

One masked T1, two separately affine-resampled inputs, identity initial
pull and the same saved four-thread AFNI 26.3.16 `-nopad -minpatch 17`
references as before. C was not retimed. Each distance pair gives median
and 95th percentile Euclidean disagreement in DICOM mm over positive
template voxels. Both new modes run dense NEWUOA through level 2.
The last row extends it through the first penalized level. All fits
continue to the final 17³ patches.

| GPU mode | MNI152 mm | Colin27 mm | MNI152 s | Colin27 s |
|---|---:|---:|---:|---:|
| Default | 0.548 / 1.445 | 0.671 / 2.368 | 3.347 | 2.490 |
| `--dense-start` | 0.562 / 1.624 | 0.654 / 1.836 | 9.106 | 7.245 |
| `--dense-strain` | 0.551 / 1.731 | 0.570 / 1.678 | 21.452 | 15.640 |
| `--dense-strain --newuoa-through 3` | 0.532 / 1.757 | 0.571 / 1.706 | 18.806 | 19.737 |

Refinement times are medians of three alternating repetitions after
the first fit, except for the single level-3 NEWUOA runs. System load
varied substantially. Some validation jobs overlapped these timings.
The single-run times should not be used to rank optimizers. All 18
repeated fields matched their corresponding initial runs voxel for voxel.
See the [restart timings](#full-resolution-comparison) for all-level dense NEWUOA.

Compared with `--dense-start`, dense strain reduced Colin27 p95 by 8.6%
and increased MNI152 p95 by 6.6%. Matching individual scores on a fixed
incoming field does not force two optimizers to reach the same fields.
The main comparison changes sampling, composition and strain together.
Extending Powell one more level did not improve either p95. The [checkpoint experiment](#restarting-after-level-2) isolates the early fit.

All four new dense fits had positive sampled Jacobians (minimum 0.4365
or higher). AFNI `3dNwarpApply -interp linear -ainterp linear` reproduced
the Rust images within 0.00047 intensity units. Applying the same linear
sampler to both C and dense-strain fields gave image correlations of
0.97683 and 0.97383. These checks measure numerical agreement on one
subject and cannot establish anatomical accuracy.

### Replaying penalized patches

Follow the [probe build instructions](#replaying-a-fresh-pair-of-patches)
in a fresh private directory. Add `--strain` when generating the sources.
Run the compiled probe with the same four-thread command. It exits before
the 29th optimized level-three box. For each template, run the CPU control
first to write clipping limits and outside statistics, then replay on GPU.

```sh
QWARP_TRACE="$work/data" cargo test --release --locked -p afni-core \
    --lib replay_strain_cpu -- --ignored --nocapture
QWARP_TRACE="$work/data" cargo test --release --locked -p afni-gpu \
    --lib replay_strain_gpu -- --ignored --nocapture
```

Use fresh output paths. Each `patchN.txt` holds the box geometry, strain
factor and outside sum followed by cost, penalty and 12 normalized C
coefficients per row. The CPU and GPU CSVs share the one-based row number.
The GPU CSV distinguishes optimizer trials, stress probes and the final
commit. The raw binary dumps contain anatomy and must stay private.

## Powell NEWUOA

The [new solver](../afni-core/src/qwarp/hermite/newuoa.rs) implements
the N+2 variant of M. J. D. Powell's NEWUOA used by AFNI. The existing
batched model remains the default. [Optimizer flags and library calls](README.md#choosing-a-hermite-optimizer)
let you reproduce the alternatives.

### Does the optimizer propose the same coefficients?

Yes on the recorded local traces when both optimizers receive the same
costs. I instrumented a private copy of the local AFNI 26.3.18 source
and ran through the first two overlapping level-one boxes on each 1 mm
template. Immediately before each box, I saved the incoming displacement,
blurred images, automatic weights and current warped source. The second
box starts from C's committed first box, even for an independent Rust search.

* With C's cost sequence as input, Rust reproduced **316 proposals** across
  four anatomical boxes. The maximum difference in an axis-grouped f64
  coefficient before voxel scaling was below 4 × 10⁻¹⁵. The regular
  voxel-unit f32 callback test tolerates 10⁻⁵ voxels. Both also matched
  all 90 proposals in two synthetic boxes. Regrouping the additions in
  Powell's BMAT update had changed a distance tie at evaluation 34 in
  the synthetic case. Preserving the C addition order resolved it.
* With independent scoring, the initial 14 probes still match. The first
  adaptive proposal is evaluation 15. All four sampled searches diverged
  there. On Colin27 patch 1, for instance, the Y coefficient for basis
  000 was −0.46620 voxels in C and −0.52557 in Rust. The selected Y
  coefficient for basis 010 eventually differed by 0.36582 voxels.
* Dense Rust replay uses trilinear composition and every positive weight.
  It ranked the same proposal first as C in each recorded set. Taking
  the current stratified sample changed the winner in every box even
  with exact composition. Linearizing the sampled pull preserved those
  four sampled winners. This isolates sampling as the larger effect
  **on these four boxes**, before strain activates. It cannot explain
  every later difference or guarantee identical trajectories under
  independently recomputed dense scores.

The following evaluation indices start at 1. The final C re-evaluation
of the winner is excluded. Errors are absolute objective differences
against C at the same candidate. The last column is the largest component
difference between the two independently chosen coefficient vectors.

| Template and box | C calls | C / dense best | Sampled best | Max dense error | Max sampled linear error | Final Δ, voxels |
|---|---:|---:|---:|---:|---:|---:|
| MNI152 1 | 81 | 76 | 69 | 2.64e−9 | 6.20e−4 | 0.165 |
| MNI152 2 | 88 | 87 | 85 | 2.11e−7 | 6.13e−4 | 0.091 |
| Colin27 1 | 78 | 69 | 38 | 6.41e−9 | 4.38e−4 | 0.366 |
| Colin27 2 | 69 | 56 | 44 | 9.16e−8 | 2.84e−4 | 0.166 |

### Full fits on the two 1 mm grids

I reran the release executables on the same masked T1 and affine-resampled
input for each target. The four-thread AFNI 26.3.16 `-minpatch 17 -nopad`
fields remain fixed. Each pair gives the median and p95 Euclidean distance
in mm between DICOM pull vectors on the positive template mask. The last
two columns give nonlinear refinement seconds on the M4 Max. CPU and
device-assisted NEWUOA are separate fits. They can follow different paths.

| Search | MNI152 median / p95 | Colin27 median / p95 | MNI152 s | Colin27 s |
|---|---:|---:|---:|---:|
| GPU default | **0.548 / 1.445** | 0.671 / 2.368 | **2.512** | **1.969** |
| GPU sampled NEWUOA through level 0 | 0.593 / 2.272 | 0.710 / 2.662 | 2.838 | 2.281 |
| GPU sampled NEWUOA through level 2 | 0.599 / 3.337 | 0.780 / 4.652 | 3.194 | 3.534 |
| GPU dense NEWUOA through level 2 | 0.562 / 1.624 | **0.654 / 1.836** | 4.517 | 4.904 |
| Full NEWUOA, GPU then CPU | 0.604 / 3.663 | 0.755 / 4.337 | 78.066 | 64.737 |
| Full NEWUOA, Rust CPU | 0.542 / 1.473 | 0.652 / 2.272 | 130.803 | 101.855 |

The default and dense-start times are medians of three alternating
measured pairs after one warm-up each. Repeated fields matched exactly.
The other results are single runs. Some CPU and GPU jobs overlapped, so
the observed full NEWUOA speedups of 1.68× and 1.57× over Rust CPU are
approximate. C was not retimed. A preliminary implementation that read
back every fine trial took 272 and 227 seconds before the BMAT arithmetic
fix. This is why the full GPU-assisted mode switches to the CPU on small
boxes. A separate preliminary test retaining the old global fit with
dense NEWUOA only on local levels 1 and 2 failed to improve p95 on
either target.

The final dense start reduced Colin27 p95 by 22.5% and raised MNI152
p95 by 12.4% versus the default. Full sampled NEWUOA on the CPU tracked
C more closely than its device-assisted counterpart. The two full Rust
fits differed by 0.558 / 3.181 mm on MNI152 and 0.725 / 3.336 mm on
Colin27. The GPU uses f32 moment reductions and the handoff rebuilds
image statistics and strain. These runs do not isolate those effects.
The sharp change in several full fits after the BMAT fix, despite tiny
changes on fixed traces, shows why optimizer replay and end-to-end field
agreement need separate tests.

The final default fields matched the previous ordered GPU fields
voxel for voxel. AFNI linear replay of the dense-start and full
device-assisted fields differed from the Rust output by less than
0.00043 intensity units. The four sampled minimum Jacobians exceeded
0.41. With both fields replayed by AFNI using linear interpolation,
dense-start image correlations against C were 0.97872 and 0.96833.
For full device-assisted NEWUOA they were 0.95998 and 0.94491.

For the subsequent level-three tests, see [dense scoring and strain](#dense-scoring-and-strain).

### What was ported

* `IW3D_improve_warp` sets `powell_set_mfac(1.001f, 2.001f)`. For these
  dimensions the interpolation set has N+2 points. Start at 0.5 in each
  scaled coordinate, take N positive steps and one negative step on
  the first coordinate. Use radius 0.333, terminal radius 0.009 times
  the initial radius and at most 8N+31 evaluations per attempt.
  Retry a failed model at 0.09 times the initial radius.
* Rust keeps the interpolation model in f64, with one ZMAT column,
  an explicit and implicit Hessian, conjugate-gradient trust steps,
  circular refinement, Lagrange geometry repair, recentering and model
  resets. The rare BIGDEN fallback evaluates the determinant directly
  on the circle. AFNI expands a trigonometric polynomial. This and
  floating-point details can lead to further branch differences.
* The host converts C's axis-major parameters to voxel-unit XYZ triples
  for the kernels. The standard CPU and GPU trial paths retain sampled
  scoring and the existing strain approximation. The dense-start path
  samples the global analytic prior onto the voxel grid for each stage,
  then uses the current dense pull for local patches. The subsequent
  fine sweeps remain approximate. All comparisons are on one subject.
  Smaller field differences measure agreement with AFNI, without proving
  better anatomical registration.

### Replaying a fresh pair of patches

Use a private directory and a source tree with AFNI build dependencies.
The [probe helper](tools/trace_qwarp.py) writes copies of the two source
files in a new folder. Compile that copy of `3dQwarp.c` using the include
paths, definitions and libraries from your AFNI build. Add the original
AFNI source directory to the include path and set the output executable
to `$probe/trace`. The probe exits before fitting local patch 3. Its
binary dumps contain anatomy. Use a separate working directory for each
target and keep the dumps and CSVs outside the repository.

```sh
umask 077
work=$(mktemp -d)
probe="$work/probe"
python3 crates/afni-gpu/tools/trace_qwarp.py "$afni_src" "$probe"
# Compile the probe as above. Use absolute image paths on the same grid.
mkdir "$work/data"
(cd "$work/data" && OMP_NUM_THREADS=4 "$probe/trace" -base "$base" \
    -source "$aligned" -prefix trace.nii -minpatch 17 -nopad -verb -verb)
QWARP_TRACE="$work/data" cargo test --release --locked -p afni-core \
    --lib replay_newuoa -- --ignored --nocapture
```

The optional replay test targets masked, nonnegative, same-grid T1 pairs
and the standard cubic12 level-one sweep. Each CSV reports C's proposed
vector, the independent Rust proposal at that ordinal if available, and
four costs for **C's** vector. The last row compares the final choices.
The CSV evaluation column is zero-based. Costs within a column are
comparable only for a single patch with a fixed incoming field.

---

## Ordered local refinement

The [local planner](../afni-core/src/qwarp/hermite/ordered.rs) and
[Metal-tested wgpu kernels](src/ordered.wgsl) now apply overlapping
patches in the order used by `IW3D_warpomatic`. See the [implementation
and reproduction commands](README.md#multiscale-fit-with---qwarp---hermite).

### Matched full-resolution fields

I reran the Rust CPU and GPU fits on one masked T1, separately affine-resampled
to each 1 mm template. The C references are the same saved four-thread
AFNI 26.3.16 `3dQwarp -minpatch 17 -nopad` runs as in the global study.
The previous GPU build already included the global changes. Each pair below
is the median and 95th percentile of the Euclidean difference between residual
DICOM pull vectors, in mm, where the template is positive.

| Comparison | MNI152 2009 | Colin27 |
|---|---:|---:|
| C vs previous GPU | 0.966 / 3.156 | 1.265 / 5.320 |
| C vs ordered GPU | **0.548 / 1.445** | **0.671 / 2.368** |
| C vs ordered Rust CPU | 0.549 / 1.445 | 0.679 / 2.328 |
| Ordered Rust CPU vs GPU | 0.404 / 1.013 | 0.443 / 1.038 |

The GPU p95 dropped 54% on MNI152 and 55% on Colin27. Differences fell at
77.5% and 75.8% of voxels, respectively. On MNI152 the fraction above
2 mm fell from 13.83% to 1.82%, and the fraction above 5 mm fell from
1.88% to 0.10%. On Colin27 those fractions fell from 28.06% to 6.95% and
from 5.73% to 1.24%. The largest remaining differences were 7.12 mm at
DICOM (59, 48, −22) and 10.54 mm at (−18, −39, 45).

### What matched

* A fresh one-thread C run on the synthetic volume in `afni_local_sweep_trace`
  gave 270 local boxes. The test checks the six inclusive endpoints and
  order of every box. On the two anatomical fits, the nominal widths and
  optimized and skipped counts agreed with C at every level. MNI152 had
  9 levels, 9,574 optimized and 7,216 skipped. Colin27 had 8 levels, 7,839
  optimized and 3,659 skipped.
* Local eligibility scans the full weight volume. Trials reuse the global
  fit images, automatic weights and clipping constants. Each accepted step
  updates the complete patch and whole-image statistics before the next
  box starts. The GPU keeps state on the device and evaluates alternative
  steps within each box in parallel.
* AFNI `3dNwarpApply -interp linear -ainterp linear` replayed the exported GPU
  fields within 0.00044 and 0.00038 intensity units of the Rust images.
  Replaying both fields with that same interpolation gave C vs GPU image
  correlations of 0.97983 and 0.96638. Minimum sampled Jacobian determinants
  were 0.418 and 0.429. These measure implementation agreement on one
  subject. Anatomical accuracy and between-voxel folding require separate checks.

### Trial sampling

The first ordered run at the previous sparse density improved the medians
but worsened the MNI152 p95. Keeping the new geometry, weights and order
fixed, I varied only the local sampling density. The spacing target applies
to the longest side, subject to a minimum of 9 or 10 samples, a maximum of
48 and a limit of the shortest side. The grid and accepted updates stay
at 1 mm throughout.

| Local trial sampling | MNI152 p95, mm | Colin27 p95, mm |
|---|---:|---:|
| Previous sparse sampling | 3.662 | 3.435 |
| 3 voxel target | 1.455 | 2.715 |
| **2 voxel target, selected** | **1.445** | **2.368** |
| 1 voxel target | 1.508 | 2.339 |

The two-voxel setting gave the best medians on both grids. The densest
setting improved Colin27 p95 by only 0.029 mm and increased MNI152 p95.
The before-and-after results include this sampling change.

### Timing and remaining differences

I used release builds on an Apple M4 Max with wgpu 30 and Metal. Each
GPU build ran once to warm up, followed by four measured pairs with
alternating order. The table reports GPU medians and a single CPU run
per target. Refinement includes preparation, upload, optimization and
readback. Whole-process time includes startup, I/O, device setup,
resampling and export. The affine was already applied.

| Time in seconds | MNI152 | Colin27 |
|---|---:|---:|
| Previous GPU refinement | 1.243 | 1.132 |
| Ordered GPU refinement | 2.626 | 2.123 |
| Previous GPU whole process | 1.485 | 1.277 |
| Ordered GPU whole process | 2.859 | 2.289 |
| Ordered Rust CPU refinement | 172.361 | 120.896 |
| Ordered Rust CPU whole process | 173.01 | 121.13 |

The ordered GPU fit cost an extra 1.38 s and 0.99 s in refinement.
The observed Rust CPU to GPU refinement ratios were 66× and 57×.
Load varied during the runs, so these ratios are approximate. The C
fields served as fixed references for agreement. C was not retimed.

The planner targets the standard 3D sweep without padding, extra sweeps or
a user grid list. The current solver runs through the planned levels without
AFNI's early exit for near-perfect fits. It uses a diagonal quadratic search,
sampled and linearized trial pulls, and a strain estimate from central
differences of the prior and analytic derivatives of the increment.
AFNI uses Powell NEWUOA, dense trial interpolation and finite-cell strain.
A useful next control is to score the same candidate coefficients on the
same incoming field at the first overlapping boxes before either optimizer
selects its next step.

---

The following sections preserve earlier experiments. “Updated” in the
global study refers to the previous GPU build in the table above.

## Updated global fit

The Rust CPU and Metal solvers now use the same AFNI-style global geometry, automatic weights, clipped Pearson score and normalized constraints. The local solver and host trust-region strategy are unchanged. [Commands for both stages](README.md#reproduce-checks) include the new `--global-only` option.

### Matched 1 mm fields

I reran Rust on the same affine-resampled masked T1 for each template. I reused the saved AFNI 26.3.16 fields to hold the reference fixed. The one-thread `-maxlev 0` and four-thread `-minpatch 17` C fits were independent runs with `-nopad`. All distances below are Euclidean differences between residual DICOM pull vectors on `base > 0`. Each cell gives the median and 95th percentile in mm.

| Comparison | MNI152 2009 | Colin27 |
|---|---:|---:|
| C vs original GPU, global | 1.636 / 3.350 | 1.284 / 4.939 |
| C vs updated GPU, global | **0.623 / 1.210** | **0.537 / 1.783** |
| C vs original GPU, full | 1.024 / 4.506 | 1.373 / 6.944 |
| C vs updated GPU, full | **0.966 / 3.156** | **1.265 / 5.320** |
| Rust CPU vs GPU, global | 0.021 / 0.047 | 0.002 / 0.005 |
| C vs updated CPU, full | 0.975 / 3.265 | 1.249 / 5.337 |
| Rust CPU vs GPU, full | 0.419 / 1.280 | 0.393 / 1.031 |

Global p95 fell by 64% on both grids. Final p95 fell by 30% on MNI152 and 23% on Colin27. The fraction of final differences above 5 mm fell from 4.22% to 1.88% and from 9.44% to 5.73%, respectively. Final maxima remain 14.13 and 15.43 mm. The change brought 94% and 87% of global vectors closer to C but only 54% and 56% after local refinement.

### Controls

* The new weight volumes matched all saved `-wtprefix` values exactly, including zeros. The positive masks contained 2,315,997 and 2,215,974 voxels. In IJK order the global patches covered 1..191 × 1..227 × 1..184 and 1..149 × 1..186 × 1..152, inclusive. The half-widths in voxel units were (95.5, 113.5, 92) and (74.5, 93, 76).
* Using every weighted voxel at identity, the starting costs were −0.72753897 and −0.72977008. Both match the digits printed by C. The synthetic `afni_global_fixture` test checks an independent one-thread C run on a shifted phantom with intensity spikes. Matching the order of the short FIR sums mattered for ties at a clipping limit.
* The first two global stages use reflected box limits of 0.1666 and 0.0421. The last three use joint ball limits of 0.0790, 0.1111 and 0.0611 in normalized coordinates. Outside the ball the C scaling factor is the squared radius divided by the squared norm. The GPU receives the resulting voxel coefficients. Tests check the constraints and the per-axis Jacobian scaling.
* AFNI `3dNwarpApply -interp linear -ainterp linear` replayed the new GPU fields with maximum image errors below 0.00043 intensity units. With identical AFNI interpolation the C vs Rust image correlations were 0.93344 and 0.91159. Minimum sampled Jacobian determinants were 0.204 and 0.343. These checks cover the voxel grid on one subject. They cannot establish anatomical accuracy or exclude folding between samples.

### Global sampling and speed

The fit and outputs use the original 1 mm grids. Each global trial uses a subset of weighted voxels. With the same new weights, geometry and constraints, changing the number of stratified positions per axis yielded the following p95 differences from C in mm.

| Positions per axis | MNI global | Colin global | MNI full | Colin full |
|---|---:|---:|---:|---:|
| 22 | 2.934 | 2.343 | 3.065 | 6.568 |
| 32 | 2.187 | 2.803 | 3.378 | 5.225 |
| 48 | 1.210 | 1.783 | 3.156 | 5.320 |

The default of 48 gave the closest global fields on both grids with 31,941 and 58,037 active sites. The old solver used 22 positions in a cube. The headline changes therefore include denser global sampling. Small differences after local fitting are sensitive to optimization order.

Release builds on Apple M4 Max, wgpu 30 and Metal. For each template I warmed each executable once and alternated their order for six measured pairs, timing complete processes. Refinement includes host preparation, upload, optimization and readback. Wall time also includes device setup, input, resampling, export and process startup. The CPU comparison uses one fit per template with the same parallel preparation and serial trial scoring. Timing ratios are specific to this machine and workload.

| Timing in seconds | MNI152 | Colin27 |
|---|---:|---:|
| Original GPU refinement, median | 0.857 | 0.887 |
| Updated GPU refinement, median | 0.948 | 0.880 |
| Original GPU wall time, median | 1.067 | 1.008 |
| Updated GPU wall time, median | 1.158 | 1.006 |
| Updated CPU refinement, single run | 92.184 | 165.810 |

The GPU refinement cost rose by 0.092 s on MNI152 and was within 0.007 s of the previous median on Colin27. Competing CPU load rose sharply during the subsequent CPU fits. A ratio computed from these measurements would overstate the hardware speedup. The fixed-reference comparison and the alternating GPU timings are the more useful measures of this change.

### Remaining differences

The global search still uses a batched diagonal quadratic approximation, sparse scoring and linearized prior pulls. AFNI uses Powell NEWUOA and densely interpolates the prior. The full-fit p95 is now close to the earlier experiment that seeded the local solver with C's global warp (2.958 and 5.306 mm). The next useful comparison is the first overlapping local patches, using common input fields, weights, clip limits and update order. That would isolate the differences introduced just after level zero.

---

## Original study before the global update

The remaining measurements and descriptions of the Rust implementation refer to the previous solver.

**The search is sensitive to roundoff. There is also a much larger difference early in the C and Rust algorithms.** Applying one fitted Rust warp on CPU and Metal agrees to within 0.00018 mm across both grids. Reoptimizing after a small change in arithmetic can lead to a different local solution. Changing to double precision alone would leave the C and Rust search methods different.

## Matched full-resolution comparison

One masked T1, two 1 mm templates, one saved affine-resampled source per template. AFNI 26.3.16 ran `3dQwarp -minpatch 17 -nopad` with four OpenMP threads. Rust used `--qwarp --hermite`, an identity affine and the same resampled source. The C and Rust fields therefore both pull from the base to the aligned source and both exclude the initial affine. The GPU was an Apple M4 Max running wgpu 30 on Metal. All experiments stayed local.

For every positive base voxel, subtract the two DICOM displacement vectors and take the Euclidean length. There are 1,830,843 such voxels on MNI152 2009 and 1,820,254 on Colin27. Values below are median / 95th percentile / maximum across this mask, in mm. The comparisons measure disagreement, with neither field serving as anatomical ground truth.

| Comparison | MNI152 | N27 |
|---|---:|---:|
| AFNI C vs Rust GPU | 1.024 / 4.506 / 15.749 | 1.373 / 6.944 / 15.548 |
| AFNI C vs Rust CPU | 1.071 / 5.474 / 16.378 | 1.350 / 6.589 / 15.646 |
| Rust CPU vs GPU | 0.423 / 1.996 / 10.263 | 0.462 / 1.523 / 10.406 |
| C vs GPU, fraction above 2 mm | 19.20% | 32.99% |
| C vs GPU, fraction above 5 mm | 4.22% | 9.44% |

The C discrepancy persists in voxels where the two Rust fits agree to within 0.5 mm. Even on this subset (1,085,288 and 1,002,590 voxels), median C–GPU distances were 0.890 and 1.175 mm. Switching the Rust scorer to CPU therefore does little to explain the gap to C.

* **Boundaries.** Within 3 mm of the mask boundary, 24.36% and 45.72% of voxels differed by more than 2 mm. After eroding the fixed mask with a 3 mm ball, the corresponding figures were still 17.87% and 30.19%. The MNI152 maximum was at DICOM (−40, −29, 51) mm. The N27 maximum was at (−36, 44, 59) mm.
* **Coordinate and interpolation controls.** AFNI reported matching grids. Applying the Rust fields through `3dNwarpApply -interp linear -ainterp linear` reproduced the Rust images within 0.00043 intensity units across both full volumes. Negating the displacement direction increased the median disagreement to 6.95 and 7.74 mm.
* **Image agreement.** Template correlations for the fresh C and Rust GPU images were 0.777678 and 0.779075 on MNI152, and 0.776932 and 0.784177 on N27. When both fields were applied using the same AFNI linear sampler, C and Rust scored 0.783049 and 0.779075 on MNI152, and 0.784588 and 0.784177 on N27. The corresponding direct correlations of those replayed images were 0.922918 and 0.891057. Similar scores against a template can mask different local solutions.
* **Reference runs.** The C runs finished through the 17³ patch level in 27 min 34 s and 25 min 36 s wall time. Both ran concurrently under heavy CPU contention. The fresh C output images correlated 0.98343 and 0.98100 with the earlier eight-thread C images. Only the fresh four-thread runs retained fields. Those times and correlations cannot isolate a thread-count effect.

## Separating numerical precision from optimization

These are controlled reruns of the same Rust fit. All rows use the original GPU solution as the comparison, except the fixed-coefficient row, which compares CPU and GPU evaluation of exactly the same accepted coefficients. The unmodified diagnostic build reproduced the saved GPU displacements exactly in the mask.

| Single change | MNI152 | N27 |
|---|---:|---:|
| Evaluate fixed GPU coefficients on CPU | 0.000008 / 0.000031 / 0.000171 | 0.000008 / 0.000023 / 0.000131 |
| Refit with CPU scoring | 0.423 / 1.996 / 10.263 | 0.462 / 1.523 / 10.406 |
| Regroup GPU sums | 0.406 / 1.601 / 10.518 | 0.462 / 1.458 / 12.331 |
| Increase one early cross-product by one f32 unit in the last place | 0.406 / 1.398 / 10.279 | 0.431 / 1.222 / 9.046 |
| Reverse the eight phase updates at each local level | 0.911 / 6.181 / 14.427 | 0.906 / 5.207 / 14.590 |
| Substitute AFNI's weights | 0.734 / 3.721 / 14.512 | 0.941 / 4.082 / 12.586 |
| Recompose the analytic prior for each candidate | 0.447 / 1.783 / 9.809 | 0.492 / 1.532 / 9.503 |

The perturbations are separate fits. Their effects interact and cannot be added to allocate a percentage of error to each cause. In particular, matching the CPU/GPU scale with a precision perturbation demonstrates sensitivity. It does not prove every CPU/GPU difference has the same origin.

### Where the searches first split

Both Rust backends use the [same host optimizer](../afni-core/src/qwarp/hermite.rs). CPU image moments accumulate in f64 before being returned as f32. The [Metal shader](src/registration.wgsl) uses an f32 reduction tree. The host combines the seven returned statistics in f64. Both implementations evaluate f32 coordinates, interpolated intensities and nonlinear strain.

The first different **discrete choice** occurred after the five whole-volume stages, before strain was active. Continuous coefficients had already drifted slightly. In both cases, the same candidate scored best on both backends. The code accepts a candidate only if its scaled cost beats the current best by more than `1e-6`. Since the best changes while scanning candidates, the outcome also depends on scan order.

| First split | MNI152 | N27 |
|---|---:|---:|
| Local phase, eligible patch, iteration (one-based) | 1, 1, 4 | 2, 6, 2 |
| Preferred step on both backends | 0.2 × joint | 0.5 × joint |
| Gain over earlier candidate, GPU | 1.292e-6 | 4.507e-6 |
| Gain over earlier candidate, CPU | 0.938e-6 | 0.586e-6 |
| Earlier step retained by CPU | 0.5 × joint | Single-coordinate probe |
| Largest coefficient difference just after this decision, voxels | 0.0341 | 0.9369 |

A separate experiment selected the lowest cost in the entire batch and applied the same threshold against the starting cost once. Regrouping sums then gave median / p95 distances of 0.394 / 1.349 mm and 0.422 / 1.303 mm. This removed the scan-order dependence and helped modestly. In the single-ULP test the N27 p95 actually rose from 1.222 to 1.357 mm. Changing the acceptance rule alone does not resolve the instability. The production optimizer remains unchanged.

### How early does C diverge?

A separate one-thread `3dQwarp -maxlev 0` run saved the C global warp and `-wtprefix` weights. Rust stopped after compact sinc, lite and full cubic, then lite and full quintic. These are independent global fits, not snapshots from the four-thread C run. Their costs can differ slightly with reduction order.

| Global stage only, median / p95 mm | MNI152 | N27 |
|---|---:|---:|
| C vs Rust GPU | 1.636 / 3.350 | 1.284 / 4.939 |
| C vs Rust GPU using the C weights | 1.181 / 2.919 | 1.249 / 4.718 |
| Rust GPU vs regrouped GPU sums | 0.000629 / 0.001189 | 0.001494 / 0.002702 |

On MNI152 the C search region was 191 × 227 × 184 and the Rust support was a 229-voxel cube. The corresponding N27 dimensions were 149 × 186 × 151 and 189 cubed. The support controls both the basis shape and allowed displacement. AFNI uses ball constraints on several global stages and Powell NEWUOA. Rust uses box constraints, a diagonal quadratic model, stratified samples and three joint step lengths. The C default cost uses clipped Pearson with automatic spatial weights. Rust uses signed Pearson with fixed weights of 1 and 0.02. The weight substitution kept Rust's patch eligibility and cost definition unchanged.

AFNI's `IW3D_warpomatic` walks overlapping patches and `IW3D_improve_warp` updates the global field after each accepted patch. Rust freezes the rest of the sampled field during each nonoverlapping phase. In `Hwarp_apply`, AFNI interpolates the previous dense field at each displaced trial position. Rust normally linearizes the analytic pull for trials, then composes accepted increments exactly. AFNI's `IW3D_load_energy` uses voxel-cell differences while Rust uses sampled analytic Jacobians. These choices differ even with exact arithmetic.

### Which changes brought the Rust solution closer to C?

Each comparison below is against the final 1 mm C field. The entries are median / p95 distances in mm. Each row changes one aspect of the original Rust GPU fit unless the row explicitly combines two changes.

| Rust GPU variant | MNI152 | N27 |
|---|---:|---:|
| Original Hermite fit | 1.024 / 4.506 | 1.373 / 6.944 |
| Apply the gain threshold once per batch | 1.025 / 4.537 | 1.371 / 6.916 |
| Reverse phase order | 1.041 / 4.487 | 1.425 / 6.934 |
| Recompose every trial instead of linearizing | 1.067 / 4.799 | 1.355 / 6.842 |
| Use AFNI's spatial weights | 1.000 / 3.309 | 1.526 / 6.972 |
| Start local refinement with the Rust global field sampled on the grid | 1.028 / 4.768 | 1.321 / 6.329 |
| Start local refinement with the AFNI global field sampled on the grid | **0.949 / 2.958** | **1.254 / 5.306** |
| Start with the AFNI global field and use AFNI's weights | 0.989 / 2.995 | 1.340 / 6.003 |

**The most promising change was starting local refinement from the AFNI global field.** That lowered p95 disagreement by 34% on MNI152 and 24% on N27 relative to the original GPU result. This also helped relative to the sampled Rust initialization control. Weight substitution helped on one template and hurt on the other.

For both sampled initializations the test skipped the five Rust global stages, converted the saved global DICOM displacements to base IJK, interpolated the field trilinearly and computed its Jacobian with central differences. The input T1 was unchanged. Returning the imported AFNI field before local updates recovered its masked vectors within 0.000013 mm. The remaining differences after refinement show that matching the initial field alone is insufficient. There is no independent ground truth here to establish which optimizer is more accurate.

## Original priorities before the follow-up experiments

1. Reproduce the C global region, basis constraints, weights, clipped objective and optimizer on a single common patch. Compare costs for a fixed list of trial coefficients before comparing optimized fields.
2. Start both local solvers from the same dense global field and match AFNI's first few overlapping patch updates in order. Then measure what changes when batching resumes.
3. For numerical reproducibility, test pairwise or compensated moment sums and re-evaluate close finalists with a common high-precision scorer. Keep a fixed-coefficient replay test separate from independent fits.

## Reproducing the comparisons

Use the [matched-input commands](README.md#reproduce-checks) with a fresh output directory. Add `--distance-map "$out/C-vs-GPU-mm.nii.gz"` to the `compare_qwarp.py` invocation to write the scalar disagreement in base space. Outside the fixed mask, this overlay contains zero. Select the corresponding template as underlay in AFNI. Repeat with `--backend cpu` on the same affine-aligned input to compare independent Rust fits.

The diagnostic builds were private copies. To reproduce the rounding experiment, change only the lane destination at the start of `reduce` in `registration.wgsl` from `scratch[id]` to `scratch[(id >> 1u) | ((id & 1u) << 6u)]`. This permutation leaves the summands and tree size intact. For the single-ULP experiment, increment the positive f32 bit pattern of the first positive-i sinc probe's weighted xy sum once, before scoring. For the phase experiment, reverse the phase sequence at every level and preserve alternating sweeps. Each experiment starts from the original implementation and the same source image.
