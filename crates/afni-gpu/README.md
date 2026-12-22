# afni-gpu

Experimental same-contrast volume registration with an optional nonlinear
stage. The CPU solver in [afni-core](../afni-core/src/registration.rs) works
without any GPU dependencies. This package provides a reusable wgpu backend
and the `afni-register` command. Library users can disable the default `cli`
feature to drop the file readers and argument parser.

For prealigned images, [GPU SyN](SYN.md) estimates forward and inverse
fields. The guide includes timings, anatomical overlap and deformation
checks for both Qwarp and SyN on two templates. The `--syn` option
requires hardware compute, including when the backend is `auto`.

## Run from the workspace root

Choose a new output directory outside your checkout. Use two masked T1 images
with comparable coverage and correctly specified millimeter geometry.

```sh
cargo build --release --locked -p afni-gpu
bin=target/release/afni-register
base="$HOME/abin/MNI152_2009_template.nii.gz"
source="$SUMA/brain.nii.gz"
out=$(mktemp -d)
"$bin" "$base" "$source" "$out/affine" --backend gpu --model affine
"$bin" "$base" "$source" "$out/nonlinear" --backend gpu \
    --apply-affine "$out/affine.aff12.1D" --qwarp --hermite \
    --surface-ras "$SUMA/lh.smoothwm.gii" --surface-ras "$SUMA/rh.smoothwm.gii"
```

* Use `--backend cpu` for the affine and Qwarp serial reference. The default `auto` tries
  hardware and falls back to CPU on initialization failure. Explicit `gpu`
  rejects a software adapter. Errors after initialization are reported.
  The ordered Hermite field needs a 16-byte-per-voxel storage binding.
* Use `--qwarp --hermite` for the multiscale fit described below. The
  original `--qwarp` remains available for fast previews. Both options
  support CPU and GPU fitting and use the same output conventions.
* Choose `translation`, `rigid`, `srs`, or `affine` for 3, 6, 9, or 12
  degrees of freedom. The default is affine. Pass `--apply-affine` to
  skip fitting and reuse a single AFNI matrix. Both inputs must resolve
  to a single frame. AFNI HEAD/BRIK and NIfTI are supported through afni-io.
* `PREFIX.nii` contains float intensities on the base grid.
  `PREFIX.aff12.1D` maps base DICOM mm to source DICOM mm.
  For `--qwarp`, `PREFIX_WARP.nii` has three float sub-bricks in AFNI
  DICOM displacement order and **already includes the affine**. Apply the
  field alone to the original source. This is an AFNI convention, not an
  ITK vector image.
* Each `--surface-ras` writes `PREFIX.0.surf.gii`, `PREFIX.1.surf.gii`,
  etc. in argument order, retaining the triangle indices. Use anatomical
  point sets already expressed in the source scanner RAS coordinates.
  Check this explicitly. Identity GIFTI transforms alone do not establish
  correspondence. Inflated geometry, FreeSurfer tkReg coordinates, and
  spherical maps are inappropriate as anatomical locations here. The
  importer expects row-major point sets and int32 triangles. The output
  positions are in base RAS. The command discards the original transform
  records and most metadata.
* Surface vertices use the inverse mapping after fitting the two volumes.
  This moves an existing surface through a volumetric registration. It
  does not establish vertex correspondence between subjects.

## Implementation and limits

The solver starts with identity and absolute-intensity centroids. Each
search iteration scores opposite parameter steps together with damped
joint steps from the preceding iteration. The physical step decreases
from 8 to 0.125 mm. Model parameters are translations, rotations about
the base centroid, log-scales and upper-triangular shears. The score is
AFNI's `ls` definition, 1 minus absolute Pearson correlation. The
unweighted stride lattice includes zero background. The two reported
costs use the final stride. Parallel tree reductions and serial f64
moments need not select exactly the same candidate on close calls.

The source and base stay resident throughout the search. Two WGSL
reductions return 32 bytes per candidate. The final sampler reads the
original source once per output point using trilinear interpolation
and the afni-core edge convention. The core API also exposes
`Registration::allineate_with` and `Registration::qwarp_with` for
alternative batch scorers.

## Nonlinear refinement

For a quick preview, `--qwarp` tests identity and six translations
per patch using the even cubic term, signed local Pearson and a 0.001
gain threshold. The radii are 32, 24, 16, 12 and 8 base voxels where
they fit. A nonzero step peaks at 0.09 times the radius.

### Multiscale fit with `--qwarp --hermite`

The [solver in afni-core](../afni-core/src/qwarp/hermite.rs) exposes
`Registration::qwarp_hermite` and a callback variant `qwarp_hermite_with`.
The callback sees one local patch at a time. Check `batch.grid.global` to
distinguish level zero. All levels share the same fit images and weights.
The [wgpu implementation](src/hermite.rs) runs the default local sweep
on the device.

`Qwarp::hermite_passes()` gives the grids and their voxel-unit coefficient
triples in order. After local refinement, `residual_field()` gives the
composed dense pull in base voxels before the affine. Use `source_ijk` to
apply the pull and `base_ijk` to invert it. The latter inverts the affine
then solves for the point in the interpolated field. For surface vertices,
`GpuRegistration::hermite_base_ijk` batches these inverse queries.

| AFNI source | Rust implementation |
|---|---|
| `HSCwarp_eval_basis`, `HCwarp_eval_basis`, `HQwarp_eval_basis` | Begin with compact sinc, lite and full cubic, then lite and full quintic (3, 12, 24, 30, 81 parameters). Each axis has its own half-width in `HermiteGrid::radii`. A half-integer center handles even patch lengths. |
| `mri_weightize`, `IW3D_warpomatic` | Compute the global weight volume, extend each nonzero span by one eighth on both sides and leave one voxel free at each image face. |
| `powell_int.c`, `calfun_` | Reflect global box overshoots for sinc and cubic lite. Apply the joint ball inversion for full cubic and both quintics. Tiny patches switch to ball bounds earlier. Scale normalized coefficients into voxel units along each axis. |
| `IW3D_warpomatic` local levels | Shrink each axis by a factor of 0.749999 per level, round to odd widths and finish at 17. Alternate ascending I-fastest and descending K-fastest sweeps. |
| `IW3D_improve_warp` | Fit a bounded diagonal quadratic with opposite probes, then measure joint steps at three scales. Each local cubic uses four rounds of 24 probes and three joint trials. |
| `IW3D_scalar_costfun` | Use weighted, clipped Pearson across the image for eligible nonnegative inputs. Estimate each trial's change in whole-image moments and minimize negative Fisher correlation plus strain. |
| `IW3D_load_energy`, `HPEN_penalty` | Sum fourth powers of excess bulk and shear on the nonlinear pull, then take a fourth root. Penalties start at level 3 with half weight and grow with the cube root of level. |

Use `--global-only` with `--qwarp --hermite` to stop at level zero.
Both backends expose `qwarp_hermite_scoped(pull, HermiteScope::Global)`.
The existing `qwarp_hermite(pull)` runs the full fit. Code using the
experimental scalar `HermiteGrid::radius` should now read `radii[axis]`.

[Level-zero preparation](../afni-core/src/qwarp/global.rs) runs once
on the host. The weight image uses masked median filtering, Gaussian
smoothing, clipping and connected-component cleanup. Fit images use
AFNI's mirrored, voxel-integrated FIR at 2.345 voxels FWHM. Clipping
limits come from the entire positive-weight mask with the initial
affine applied to the source. One clipped intensity halves the weight
and two reduce it to a third. Signed images or unavailable clip ranges
use weighted Pearson. At most 48 stratified positions per axis enter
each global trial. The GPU divides these sites across workgroups and
the host sums their seven statistics in f64.

The [local planner](../afni-core/src/qwarp/hermite/ordered.rs) expands
the weight bounding box by a quarter of the step plus one voxel. Patches
overlap by about half their width. It extends or shifts the last patch to
fit. A nonconstant box normally needs positive weights on at least 33.3%
of its voxels and a mean weight at least 16.6% of the positive-mask mean.
If no patch qualifies at a level, the centered fallback bypasses the
weight tests.

By default each trial samples a stratified grid with about one position per two
voxels on the longest axis, capped at 48 positions per axis and limited
by the shortest side. For a trial increment `d`, approximate the current
pull by `F(p) + J(p)d`. The [GPU kernels](src/ordered.wgsl) evaluate
candidate steps in parallel. For the chosen step, sample the previous
displacement trilinearly at every displaced voxel in the patch. Finish
the entire patch before updating the field and whole-image statistics.
The next patch sees the completed update, including every overlap.
The affine is excluded from strain. Only the original unblurred source
supplies output intensities.

This targets the default 3D sweep with `-nopad -minpatch 17`. Default differences
from C include the diagonal search in place of Powell NEWUOA, sampled
trial costs, approximate strain and final interpolation. The GPU stores
16 bytes per grid voxel for the residual and strain, 16 per voxel in the
largest pending box and 128 per cached trial site, in addition to images,
weights and scratch buffers. See the [ordered local comparison](QWARP_DIAGNOSTICS.md#ordered-local-refinement).
Both solvers are experimental. Check landmarks, local distortions and
Jacobians independently.

### Choosing a Hermite optimizer

Use the flags below with `--qwarp --hermite`. The default remains the
batched diagonal model. See [penalized candidate and field comparisons](QWARP_DIAGNOSTICS.md#dense-scoring-and-strain).

| Additional flag | What runs |
|---|---|
| None | Batched diagonal search throughout. Local updates stay on the GPU when available. |
| `--newuoa` | Powell NEWUOA at every stage. With a GPU, score large patches on the device, then switch once to the Rust CPU scorer on the first patch after level 1 with at most 18 samples per axis. |
| `--newuoa-through N` | Use sampled NEWUOA through level N. Level 0 covers the five global stages. Later levels use the diagonal search. On GPU this keeps all patch scoring on the device. |
| `--dense-start` | GPU only. NEWUOA on every weighted voxel through local level 2, then sampled diagonal search from level 3. |
| `--dense-strain` | GPU only. Keep dense scoring through the final 17³ patches. Use NEWUOA through level 2 and batched diagonal search thereafter. |
| `--dense-strain --newuoa-through N` | Extend dense NEWUOA through level N (at least 2), then use dense diagonal search. Use `--dense-strain --newuoa` for all levels. Dependent proposals require individual GPU readbacks. |

`--global-only` stops after level zero. In contrast, `--newuoa-through 0`
still runs the local sweep. Use only one row from the table.
For example, after preparing the affine-resampled source and identity
matrix as below, compare runs with fresh output prefixes.

```sh
"$bin" "$base" "$out/affine.nii" "$out/powell" --backend gpu \
    --apply-affine "$out/id.aff12.1D" --qwarp --hermite --newuoa
"$bin" "$base" "$out/affine.nii" "$out/dense" --backend gpu \
    --apply-affine "$out/id.aff12.1D" --qwarp --hermite --dense-start
"$bin" "$base" "$out/affine.nii" "$out/strain" --backend gpu \
    --apply-affine "$out/id.aff12.1D" --qwarp --hermite --dense-strain
```

Both backends expose `qwarp_hermite_optimized(pull, scope, method)`,
with `HermiteOptimizer::Diagonal`, `Newuoa` and `Hybrid(last_level)`.
GPU methods include `qwarp_hermite_dense_start(pull, scope)`,
`qwarp_hermite_dense(pull, scope)` and
`qwarp_hermite_dense_through(pull, scope, last_level)`.
For a custom objective, `HermiteGrid::newuoa` calls the scorer with
voxel-unit XYZ triples, one per basis term. Return one finite f64 cost
per candidate. The first batch has N+2 candidates. Each subsequent
candidate depends on the preceding cost.

The [Rust implementation](../afni-core/src/qwarp/hermite/newuoa.rs)
maintains the interpolation model in f64 on the host. The GPU returns
weighted moments. The CPU handoff reconstructs whole-image moments and
strain from the composed displacement field. This introduces a numerical
difference from continuing the incremental GPU totals. With dense starts,
global stages sample the analytic prior on the grid before scoring and
local stages use the committed dense pull. Only `--dense-start` reverts to
sampled trials after level 2.

With `--dense-strain`, [dense.wgsl](src/dense.wgsl) composes all patch
displacements, including zero-weight sites, before evaluating cell strain.
The eight corners enter in x-fastest order. Repeat the last displacement at
each upper patch face. The Rust equivalent is
`afni_core::qwarp::hexahedron_energy`. Each level starts with a whole-grid
calculation. During the sweep, replace only the accepted box and carry
forward the existing energy outside it. Tests of the GPU scorer use
fresh C dumps as described in the [replay instructions](QWARP_DIAGNOSTICS.md#replaying-penalized-patches).

### Restarting from AFNI level 2

To compare optimizers on the same input, supply an unpadded three-frame
**residual pull**, in AFNI DICOM millimeters on the base grid, captured
after level 2. The CLI requires the separate affine. Use identity for
an already aligned source. A combined affine and nonlinear warp would
apply the affine twice. See the [checkpoint experiment](QWARP_DIAGNOSTICS.md#restarting-after-level-2)
for the AFNI probe, conversion and matched scores.

```sh
"$bin" "$base" "$out/affine.nii" "$out/resumed" --backend gpu \
    --apply-affine "$out/id.aff12.1D" --qwarp --hermite --dense-strain \
    --level2-warp "$out/level2.nii" --newuoa-through 3 --trace-restart
```

The core method `Registration::qwarp_hermite_resume_with` takes the
completed level, x-fastest displacement triples in **base voxel units**
and a local solver. It reconstructs the original schedule before skipping
completed levels. `GpuRegistration::qwarp_hermite_resume_level2` accepts
a NEWUOA cutoff and optional `RestartTrace`. A cutoff of 2 starts batched
diagonal search immediately. A cutoff of 3 runs Powell for the first
penalized level. The CLI flag `--newuoa` runs Powell to the end.

`--trace-restart` writes `PREFIX.restart.tsv`. The first rows describe
the first patch's Powell proposals, if any. The remaining rows record
all commits, including zero updates. Indices start at one within each
row type. Box origins are zero-based. Coefficients are four XYZ triples
in base voxels. Only the new stages appear in the trace and in
`hermite_passes()`. Use `residual_field()` for the complete dense result.

## Reproduce checks

```sh
cargo test --release --locked -p afni-core -p afni-io -p afni-gpu
cargo test --release --locked -p afni-gpu --lib device_ -- --ignored
export OMP_NUM_THREADS=8
3dAllineate -base "$base" -source "$source" -cmass -twopass \
    -warp affine_general -cost ls -final linear \
    -1Dmatrix_save "$out/ref.aff12.1D" -prefix "$out/ref.nii"
3dAllineate -source "$source" -master "$base" -final linear -float \
    -1Dmatrix_apply "$out/affine.aff12.1D" -prefix "$out/replay.nii"
3dNwarpApply -master "$base" -source "$source" -interp linear -ainterp linear \
    -nwarp "$out/nonlinear_WARP.nii" -prefix "$out/replay-q.nii"
3dQwarp -base "$base" -source "$out/affine.nii" -minpatch 17 -nopad \
    -prefix "$out/ref-q.nii"
python3 crates/afni-gpu/tools/check_fit.py "$base" "$out/ref.aff12.1D" \
    "$out/affine" --replay "$out/replay.nii" --compare "$out/ref.nii" \
    --surface "$SUMA/lh.smoothwm.gii" "$SUMA/rh.smoothwm.gii"
python3 crates/afni-gpu/tools/check_fit.py "$base" "$out/ref.aff12.1D" \
    "$out/nonlinear" --replay "$out/replay-q.nii" --compare "$out/ref-q.nii"
python3 crates/afni-gpu/tools/check_warp.py "$out/nonlinear" \
    --surface "$SUMA/lh.smoothwm.gii" "$SUMA/rh.smoothwm.gii"
```

To isolate the nonlinear fit, give both programs the same already
aligned source. Then both fields contain only the residual warp.

```sh
printf '1 0 0 0 0 1 0 0 0 0 1 0\n' > "$out/id.aff12.1D"
"$bin" "$base" "$out/affine.nii" "$out/matched" --backend gpu \
    --apply-affine "$out/id.aff12.1D" --qwarp --hermite
python3 crates/afni-gpu/tools/compare_qwarp.py "$base" \
    "$out/ref-q.nii" "$out/matched.nii" \
    --fields "$out/ref-q_WARP.nii" "$out/matched_WARP.nii" \
    --distance-map "$out/C-vs-GPU-mm.nii.gz"
python3 crates/afni-gpu/tools/bench.py "$base" "$out/affine.nii" \
    --apply-affine "$out/id.aff12.1D"
```

For a level-zero comparison on the same grids, run

```sh
OMP_NUM_THREADS=1 3dQwarp -base "$base" -source "$out/affine.nii" \
    -nopad -maxlev 0 -wtprefix "$out/weights.nii" -prefix "$out/c-global.nii"
"$bin" "$base" "$out/affine.nii" "$out/rust-global" --backend gpu \
    --apply-affine "$out/id.aff12.1D" --qwarp --hermite --global-only
python3 crates/afni-gpu/tools/compare_qwarp.py "$base" \
    "$out/c-global.nii" "$out/rust-global.nii" \
    --fields "$out/c-global_WARP.nii" "$out/rust-global_WARP.nii"
```

The optional distance map is the Euclidean length of the difference
between the two DICOM vectors. It is zero outside `base > 0`. Inspect
it as an overlay on the base in AFNI. Match source space and affine
inclusion before comparing any fields. The tool checks the grid but
cannot infer the history of either transform. See the [1 mm field
comparison and precision experiments](QWARP_DIAGNOSTICS.md).

The optional QA scripts require NumPy, NiBabel and SciPy. Repeat with
the skull-stripped N27 template exported via
`3dAFNItoNIFTI -pure -prefix "$out/n27.nii.gz" "$HOME/abin/MNI_caez_N27+tlrc"`.
Use a fresh prefix for every measurement. Compare `fit` against the
same search on CPU and measure total time separately. Device and shader
initialization, loading, writing and optional surface mapping are timed
separately. See [local benchmark results](BENCHMARKS.md).
