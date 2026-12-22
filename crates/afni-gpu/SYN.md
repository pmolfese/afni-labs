# Symmetric normalization on the GPU

The experimental `--syn` solver registers two prealigned, same-contrast
images. It estimates a pair of dense maps through a common midpoint.
The Rust implementation uses wgpu compute shaders and runs independently
of ANTs. ANTs SyNOnly is the CPU reference for this experiment.

## Run it

Start with two single-frame images in millimeters on the same orthogonal,
isotropic grid. Each axis must have at least 16 voxels. If needed, first
[fit the affine](README.md#run-from-the-workspace-root) and use its resampled
image as `aligned`. Choose a fresh private directory.

```bash
umask 077
out=$(mktemp -d)
cargo build --release --locked -p afni-gpu
bin=target/release/afni-register
"$bin" "$base" "$aligned" "$out/syn" --backend gpu --syn
```

* `syn.nii` contains the aligned source sampled on the base grid.
* `syn_WARP.nii` pulls **base → aligned source**. For every base voxel,
  add the three frame values to its DICOM coordinates to locate the sample.
* `syn_INVWARP.nii` pulls **aligned source → base**. Use this direction
  for points on a surface already in the aligned source space.
* Both fields contain DICOM (LPS) displacements in mm. The saved
  `syn.aff12.1D` is identity. Keep the earlier affine for native data.

From Rust, call `GpuRegistration::syn(SynOptions::default())`. The returned
`SynFit` uses the existing `Qwarp` dense field container for each direction.
`fit.forward.source_ijk(base_ijk)` samples the forward map in voxel units.
`fit.inverse.source_ijk(aligned_ijk)` samples the reverse map. The
[host code](src/syn.rs) uses `Registration::dense_warp` to validate the
x-fastest residuals before converting them to world displacements.

## Four-way comparison at 1 mm

One skull-stripped T1 was resampled once per template with a shared affine.
All four nonlinear methods started from that image and identity. The targets
were MNI152 2009 and MNI_caez_N27 (Colin27). Neither segmentation labels
nor surfaces entered the objective. Timings exclude the shared affine,
label transfer and evaluation.

| Target | Method | Seconds | GPU refinement, s | Mean Dice, AFNI FS | Mean Dice, SynthSeg |
|---|---|---:|---:|---:|---:|
| MNI152 | C 3dQwarp | 1,228.98 | — | 0.6065 | 0.6461 |
| | Rust GPU Qwarp | 16.01 | 15.60 | 0.6082 | 0.6460 |
| | ANTs CPU SyN | 755.50 | — | 0.6382 | 0.6776 |
| | Rust GPU SyN | 1.19 | 0.61 | 0.6340 | 0.6749 |
| Colin27 | C 3dQwarp | 1,142.52 | — | 0.5425 | 0.5870 |
| | Rust GPU Qwarp | 15.71 | 15.35 | 0.5416 | 0.5850 |
| | ANTs CPU SyN | 586.29 | — | 0.5581 | 0.6142 |
| | Rust GPU SyN | 0.98 | 0.33 | 0.5570 | 0.6132 |

Rust times are medians of three alternating release runs on an Apple M4 Max
using Metal. The command timer includes reading, setup, refinement, resampling
and writing. Refinement includes GPU synchronization and field readback.
SyN totals ranged from 1.108 to 1.210 s and 0.541 to 0.985 s respectively.
All 12 repeated forward fields matched the scored fields exactly.

The CPU entries reuse the [previous controls](QWARP_DIAGNOSTICS.md#restarting-after-level-2).
Each ran once with four threads, with other work on the machine.
AFNI 26.3.18 elapsed time includes output and an instrumented level-2
checkpoint reload of its own field. ANTsPyX 0.6.3 time covers the registration
call. Rust Qwarp fitted independently using dense strain and NEWUOA through
level 3, then batched updates. Different timer boundaries, search schedules
and machine load limit the interpretation of speed ratios.

### Anatomical agreement

The mean gives each of the 87 regions equal weight. The primary references
are AFNI's FreeSurfer atlases. The [label protocol](DICE.md#how-the-labels-were-compared)
explains the Talairach-to-Colin27 transfer and the independent SynthSeg
parcellations of the two target images. All three existing methods reproduced
their earlier regional scores with both references.

| AFNI reference | C 3dQwarp | Rust Qwarp | ANTs SyN | Rust SyN |
|---|---:|---:|---:|---:|
| MNI152, 68 cortical parcels | 0.5654 | 0.5664 | 0.5946 | 0.5891 |
| MNI152, 19 other structures | 0.7537 | 0.7579 | 0.7944 | 0.7945 |
| MNI152, left hippocampus | 0.8191 | 0.8240 | 0.8569 | 0.8562 |
| MNI152, right putamen | 0.7394 | 0.7367 | 0.8138 | 0.8187 |
| Colin27, 68 cortical parcels | 0.4844 | 0.4830 | 0.4992 | 0.4980 |
| Colin27, 19 other structures | 0.7503 | 0.7516 | 0.7689 | 0.7679 |
| Colin27, left hippocampus | 0.7839 | 0.7850 | 0.8109 | 0.8104 |
| Colin27, right putamen | 0.7621 | 0.7622 | 0.8053 | 0.8069 |

Rust SyN exceeded Rust Qwarp in 58 and 55 regions. On MNI152 it gained
0.2371 in the right frontal pole and lost 0.0838 in the right pars
opercularis. On Colin27 it gained 0.1562 in the left frontal pole and
lost 0.0935 in the right accumbens. The mean absolute regional difference
between Rust SyN and ANTs was 0.0062 and 0.0049. Their largest absolute
gaps favored ANTs in left pericalcarine cortex (0.0261) and left pars
triangularis (0.0242), respectively. These are automated labels on one
participant. Region counts cannot establish population-level accuracy.

### Deformation quality

Each row describes a residual base-to-aligned pull. The minimum corner
Jacobian covers the entire grid. The remaining columns use positive
template voxels. Displacement and round-trip error are in millimeters.

| Target | Method | Min corner J | J, p01–p99 | SD of log J | p95 displacement | p95 round trip |
|---|---|---:|---:|---:|---:|---:|
| MNI152 | C 3dQwarp | 0.405 | 0.465–2.031 | 0.372 | 7.907 | — |
| | Rust GPU Qwarp | 0.398 | 0.467–2.034 | 0.371 | 7.707 | — |
| | ANTs CPU SyN | 0.235 | 0.475–2.150 | 0.302 | 5.540 | 0.0387 |
| | Rust GPU SyN | 0.272 | 0.497–2.013 | 0.282 | 5.330 | 0.0373 |
| Colin27 | C 3dQwarp | 0.403 | 0.462–2.064 | 0.387 | 7.447 | — |
| | Rust GPU Qwarp | 0.410 | 0.465–2.043 | 0.382 | 7.594 | — |
| | ANTs CPU SyN | 0.209 | 0.513–1.834 | 0.262 | 4.642 | 0.0383 |
| | Rust GPU SyN | 0.251 | 0.522–1.814 | 0.261 | 5.046 | 0.0381 |

All eight pulls had positive Jacobians at voxel centers and at all eight
corners of every trilinear cell. The checks account for grid direction and
spacing. Positive samples cannot prove invertibility everywhere inside
a cell. Lower log-J spread indicates less variation in local volume change.
Anatomical accuracy needs a separate assessment.

The round trip composes each forward pull with its supplied inverse using
trilinear interpolation. No masked points fell outside the grid. Neither
Qwarp run supplied a paired inverse. Reversing the input order exchanged
both Rust SyN fields exactly on both templates. AFNI linear resampling
reproduced the Rust SyN aligned images within 0.000435 intensity units.
Rust and ANTs SyN forward fields differed by median / p95 / maximum
0.199 / 0.791 / 7.015 mm on MNI152 and 0.291 / 1.440 / 8.933 mm on Colin27.

## How the optimizer works

The [shaders](src/syn.wgsl) sample both smoothed inputs in a common
midpoint space. They accumulate centered covariance in separable radius-4
windows and compute both local squared correlation forces before changing
either map. Each force is smoothed with a discrete Gaussian of variance 3,
scaled to a peak step of 0.1 current-level voxel and composed with its
half-map. Each update inverts the map and then inverts it back, using
warm starts and up to 12 relaxed fixed-point iterations per inversion.
Edges remain fixed. There is no extra total-field smoothing.

Default shrink factors are 8, 4, 2 and 1, with image smoothing sigmas
3, 2, 1 and 0 in input voxels. Levels with fewer than five samples along
an axis are skipped. Intermediate maps stay on the GPU until the final
compositions through the midpoint. Rust runs a fixed 100/70/50/20 schedule.
The [ANTs control](tools/syn_control.py) uses those limits with convergence
testing. Pyramid sampling, numerical thresholds and inversion also differ.
The experiment measures agreement with ANTs, without assuming equivalence.

## Reproduce the evaluation

Start in the workspace root with a new output directory per template.
Use the same `base` and `aligned` paths as above. Set `affine` to the
original base-to-native DICOM pull. The commands require AFNI, Python,
ANTsPyX, NumPy, SciPy and NiBabel.

```bash
tools=crates/afni-gpu/tools
printf '1 0 0 0 0 1 0 0 0 0 1 0\n' > "$out/id.aff12.1D"
"$bin" "$base" "$aligned" "$out/rq" --backend gpu --qwarp --hermite \
    --apply-affine "$out/id.aff12.1D" --dense-strain --newuoa-through 3
OMP_NUM_THREADS=4 3dQwarp -base "$base" -source "$aligned" \
    -minpatch 17 -nopad -prefix "$out/c.nii"
ITK_GLOBAL_DEFAULT_NUMBER_OF_THREADS=4 python3 "$tools/syn_control.py" \
    "$base" "$aligned" "$out/ants"
python3 "$tools/compare_deformations.py" "$base" "$out/quality.csv" \
    --pull AFNI "$out/c_WARP.nii" - \
    --pull RustQwarp "$out/rq_WARP.nii" - \
    --pull ANTs "$out/ants/warp.nii" "$out/ants/syn1InverseWarp.nii.gz" \
    --pull RustSyN "$out/syn_WARP.nii" "$out/syn_INVWARP.nii"
```

For regional scores, sample the native labels once. The arguments below
use the AFNI reference. See the [SynthSeg option](DICE.md#reproduce)
for the second segmentation.

```bash
for method in c_WARP rq_WARP ants/warp syn_WARP; do
    3dNwarpApply -master "$base" -source "$SUMA/aparc+aseg.nii.gz" \
        -nwarp "$out/$method.nii $affine" -interp linear -ainterp NN \
        -prefix "$out/$method-labels.nii"
done
atlas="$HOME/abin/FS.afni.MNI2009c_asym.nii.gz"
extra=()
if [[ "$template" == Colin27 ]]; then
    atlas="$HOME/abin/FS.afni.TTN27.nii.gz"
    extra=(--tt-n27 "$HOME/abin/TT_N27+tlrc.HEAD")
fi
python3 "$tools/compare_dice.py" "$base" \
    "$HOME/abin/afni_fs_aparc+aseg_2000.txt" "$atlas" "$out/scores.csv" \
    "${extra[@]}" --labels AFNI "$out/c_WARP-labels.nii" \
    --labels RustQwarp "$out/rq_WARP-labels.nii" \
    --labels ANTs "$out/ants/warp-labels.nii" \
    --labels RustSyN "$out/syn_WARP-labels.nii"
```
