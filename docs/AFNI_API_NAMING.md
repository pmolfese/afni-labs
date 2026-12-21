# Would an AFNI C developer find the right Rust call?

**Implemented in this working tree.** [`DatasetReader`](../crates/afni-io/src/dset/reader.rs)
opens AFNI and NIfTI volumes and NIML and GIfTI node datasets. Both standalone
crates and AFNI Labs retain the specialized readers. Rustdoc search includes
54 C names across the two crates. The [selector regression](#a-correctness-issue-exposed-by-the-review)
is fixed and covered by [integration tests](../crates/afni-io/tests/dataset_reader.rs).
The baseline comparisons below describe the commits listed in Evidence.

[Naming decisions](#naming-decisions) ·
[Core algorithms](#where-the-core-algorithms-land) ·
[Crosswalk corrections](#repair-the-lookup-path-before-publishing-it) ·
[Evidence](#evidence-and-limits)

## One dataset API for volumes and surfaces

**What C does.** In `src/thd_mastery.c:169–247`, `THD_open_dataset` delegates
ordinary file input to `THD_open_one_dataset` and handles selectors. The
dispatcher in `src/thd_opendset.c:219–305` supports multiple formats including
NIfTI, NIML, GIfTI and native AFNI. Both NIML surface data and GIfTI data
pass through `THD_ni_surf_dset_to_afni` and return a `THD_3dim_dataset *`.
`DSET_load` delegates by storage mode in `src/thd_loaddblk.c:247–315`.
A program can use `DSET_NVALS` and `THD_extract_float_brick` without first
asking what kind of file it opened.

**What Rust does today.** [`VolumeReader`](../crates/afni-io/src/volume.rs#L78)
handles HEAD/BRIK and NIfTI and can work one frame at a time.
[`SurfaceDatasetReader`](../crates/afni-io/src/surface_dataset.rs#L67)
decodes NIML and GIfTI surface data eagerly. Both reach the same
[`afni_core::dataset::Dataset`](../crates/afni-core/src/dataset.rs#L72)
through the shared `afni_io::dset::DatasetReader`. Callers can still use
each reader independently.

```rust
use afni_io::prelude::*;

fn inspect(name: &str) -> Result<()> {
    let reader = DatasetReader::open(name)?;  // THD_open_dataset
    let ds = reader.load()?;                  // DSET_load
    for iv in 0..ds.nvals() {                 // DSET_NVALS
        let values = ds.extract_float_brick(iv)?;
        println!("{:?} has {} rows", ds.brick_label(iv), values.len());
    }
    Ok(())
}
```

* Use `nvals()` for the selected sub-brick or data-column count. Retain
  `brick_label(iv)` and `extract_float_brick(iv)` as recognizable AFNI
  operations where supported. Preserve typed columns until the caller
  explicitly asks for floats. Document differences for RGB and nonfinite data.
* `open` establishes a dataset and resolves its selection. `load` makes the
  selected data available, reusing data already decoded. A loaded result
  exposes `&Dataset` and retains format-specific metadata for output.
  Let specialized callers continue to stream directly with `VolumeReader`.
* Apply the same selection rules to both domains. [`DatasetSpec`](../crates/afni-io/src/selector.rs#L15)
  already parses selectors. [`Dataset::select_columns`](../crates/afni-core/src/dataset.rs#L331)
  preserves order and duplicates. Reorder attached metadata as well.
* Keep mesh geometry separate. A node dataset has values indexed by nodes.
  A mesh describes coordinates and triangles. A `.gii` suffix alone cannot
  distinguish the two. Allow an explicit full node count for sparse data.
  Scope the first implementation to the four formats tested here. Other
  C inputs such as `.1D`, concatenations and expressions require separate review.

### The sparse surface test

AFNI maps surface data to `[stored_rows, 1, 1]` and sets `nvals` to the
number of value columns (`src/thd_niml.c:1008–1022`). The node list preserves
the identity of each row. The following results came from the same C loop
and the Rust dataset loop.

| Input under `crates/afni-io/tests/data` | `DSET_NVALS` | `DSET_NVOX` / stored rows | First value of logical brick 0 |
|---|---:|---:|---:|
| `volume/timeseries+orig.HEAD` | 3 | 120 | −300 |
| `volume/stat.nii` | 2 | 120 | 0 |
| `surface/dense_asc` in NIML and GIfTI | 3 | 42 | 0 |
| `surface/sparse_asc` in NIML and GIfTI | 2 | 11 | 0 |
| Both dense surface files with `[2,0]` | 2 | 42 | 200 |

The original prototype matched the local `libmri.a` for these eight cases.
The paired C and Rust guide examples now match in 14 runs across seven
files, each opened with and without `[1,0,1]`. They print sub-brick counts,
stored rows, labels and the first scaled value of each brick.

For sparse data, `ds.nvox()` and `ds.dataset().row_count()` both return 11.
`ds.dataset().domain().sample_count()` returns 42. Supply the latter as
`DatasetReadOptions { node_count: Some(42) }` when opening the sparse files.

## Current volume workflow

In AFNI's `src/3dTstat.c:673–740`, an author opens a dataset, checks the
sub-brick count, compares voxel counts, makes a mask and counts selected
voxels. In `src/3dAutomask.c:292–500`, the author also creates an empty output,
supplies a brick and writes it. Those two programs provide a useful test of
the names a new contributor has to learn.

| What the C author has in mind | Start here today | What changes |
|---|---|---|
| `THD_open_dataset(name)` | [`afni_io::volume::VolumeReader::open`](../crates/afni-io/src/volume.rs#L78) | Opens metadata and resolves a terminal selector for AFNI or NIfTI. C also accepts expressions, lists and other sources. |
| `DSET_load` after open | `reader.into_volume()?` for format access or `reader.into_dataset()?` for processing | Both consume the reader. The latter returns [`adapt::VolumeDataset`](../crates/afni-io/src/adapt.rs#L773), which retains file metadata. |
| Open and load in one step | `VolumeDataset::open(path)?` for processing or `volume::read_any(path)?` for a `Volume` | `Volume` represents a whole dataset and may contain many frames. The processing path materializes scaled scalar columns. |
| `DSET_NX`, `DSET_NY`, `DSET_NZ`, `DSET_NVOX` | `reader.dimensions()`, `reader.voxels()` | Spatial shape and count per frame. |
| `DSET_NVALS`, `DSET_BRICK_LABEL` | `reader.nvols()`, `reader.labels()[iv]` | Logical order. `reader.selected_indices()[iv]` identifies the source brick. Reader headers still describe the source. |
| `DSET_NUM_TIMES`, `DSET_TR` | `TimeAxis::nt` field, `TimeAxis::tr_seconds()`, `Dataset::time_step_seconds()` | A bucket can have many bricks with no time axis. C defaults to one time when no axis exists. Rust can express absence. |
| `DSET_ARRAY` / `DSET_BRICK_ARRAY`, `DSET_BRICK_FACTOR` | [`BrikReader::read_sub_brick`](../crates/afni-io/src/brik.rs#L746), then `brick.data`, `brick.factor` | Stored data and stored factor. `brick.scale()` translates factor zero to multiplier one. |
| `THD_extract_float_brick(iv, ds)` | `reader.frame(iv)?` or `reader.frame_into(iv, &mut buf)?` | Already scaled. Never multiply by the factor again. C scans floats and converts RGB to luminance. Rust preserves nonfinite floats and rejects RGB scalar frames. |
| `THD_extract_series(i, ds, 0)`, `THD_extract_array(i, ds, 0, buf)` | `reader.voxel_series(i)?`, `volume.voxel_series_into(i, &mut buf)?` | Scaled samples across frames. The Rust vector does not carry an `MRI_IMAGE` time axis. Raw mode is separate. |
| `THD_makemask`, `THD_countmask` | `VolumeMask::from_reader(&mut reader, iv)?`, `mask.count()` | Finite nonzero selection. Bounded, datum-specific C mask rules need separate handling. Use `SampleMask` for a core domain. |
| `THD_automask` | [`afni_core::automask::automask_frames`](../crates/afni-core/src/automask.rs#L677) | Estimates a brain mask. Reading an existing mask is a different operation. |
| `EDIT_empty_copy`, `EDIT_dset_items`, `EDIT_substitute_brick` | `VolumeBuilder::like(&volume)?.values(frame)?`, then `build()?` | `values` appends one frame. For indexed replacement use `Brik::replace_sub_brick` or `Dataset::replace_column`. |
| `DSET_write`, `THD_write_3dim_dataset` | `VolumeDataset::write` or `VolumeFrameWriter::write_frame` followed by `finish` | Choose full or streaming output. A derived core result on the same grid can retain source metadata via `input.derive(result)?`. |
| `DSET_unload`, `DSET_delete` | Scope the owned buffer, reader or dataset to its last use | No cache purge call is required. Dropping data in memory leaves the files alone. |

### One brick, three views

Use **sub-brick** for an AFNI dataset value at index `iv`, **frame** for a
spatial volume array and **column** for values with semantic metadata in core.
One selected scalar sub-brick becomes one frame and then one `DataColumn`.
A time point is a role a column can have. Keep `iv` or `frame` for a
bucket index and reserve `t` for actual time.

Both programs print `#2 1700 -300` when run from
`crates/afni-io/tests/data/volume`. They extract voxel 0 across the
selected bricks. The first logical brick comes from source brick 2.

```c
#include "mrilib.h"

int main(void) {
    THD_3dim_dataset *ds = THD_open_dataset("timeseries+orig.HEAD[2,0]");
    if (!ISVALID_DSET(ds)) return 1;
    DSET_load(ds);
    float values[2];
    int ok = DSET_LOADED(ds) && DSET_NVALS(ds) == 2
          && THD_extract_array(0, ds, 0, values) == 0;
    if (ok) printf("%s %g %g\n", DSET_BRICK_LABEL(ds, 0), values[0], values[1]);
    DSET_delete(ds);
    return ok ? 0 : 1;
}
```

```rust
use afni_io::prelude::*;

fn main() -> Result<()> {
    let mut reader = VolumeReader::open("timeseries+orig.HEAD[2,0]")?;
    assert_eq!(reader.source_nvols(), 3);
    assert_eq!(reader.nvols(), 2);
    assert_eq!(reader.selected_indices(), &[2, 0]);
    let values = reader.voxel_series(0)?;
    println!("{} {} {}", reader.labels()[0], values[0], values[1]);
    assert_eq!(values, [1700.0, -300.0]);
    let input = reader.into_dataset()?;
    assert_eq!(input.dataset().column_at(0).unwrap().label(), "#2");
    assert_eq!(input.dataset().time_step_seconds(), Some(2.0));
    Ok(())
}
```

The core [`Dataset`](../crates/afni-core/src/dataset.rs#L72) works for both
volumes and surfaces. `column_at(iv)` looks up an index, `column(label)`
looks up a label. In a dense volume, row `i + nx * (j + ny * k)` is a
voxel. In a sparse surface, row 4 can mean node 52. Use `sample_for_row`
or `map().row_for_sample(...)` at that boundary.

## A correctness issue exposed by the review

**Fixed.** The table shows the original failure before the indexed attributes were remapped.
On the reviewed commits, AFNI and Rust agree on the values, labels and
unselected q-values tested here. With the selector below the labels move
but the indexed FDR and MDF attributes stay in their original slots.

| Logical index in `fdr+orig.HEAD[1,0,1]` | Label | AFNI `fdrval` at 2.5 | Rust before fix, `q_for_threshold(2.5)` |
|---:|---|---:|---:|
| 0 | Fnull_sig | 0.17759 | 0.019897 |
| 1 | Tnull_sig | 0.019897 | 0.17759 |
| 2 | Fnull_sig | 0.17759 | absent |

Reproduced on the bundled HEAD/BRIK fixture and a NIfTI copy written by
`VolumeDataset::write` with an AFNI extension. In `src/thd_mastery.c:363–382`,
C copies both curve arrays by source index. Rust's
[`select_header_metadata`](../crates/afni-io/src/volume.rs#L451)
previously reordered only ranges, labels and statistic descriptions. The
[adapter](../crates/afni-io/src/adapt.rs#L2525) then looks up
`FDRCURVE_%06d` and `MDFCURVE_%06d` by destination index.
The fault is in selection, upstream of the q-value computation.

To reproduce, run `fdrval 'fdr+orig.HEAD[1,0,1]' 0 2.5` in the same
fixture directory and repeat with indices 1 and 2. This Rust check expresses
the desired invariant and fails on the reviewed commits.

```rust
use afni_io::prelude::*;

fn main() -> Result<()> {
    let source = VolumeDataset::open("fdr+orig.HEAD")?;
    let selected = VolumeDataset::open("fdr+orig.HEAD[1,0,1]")?;
    for (logical, original) in [1, 0, 1].into_iter().enumerate() {
        let before = &source.dataset().columns()[original];
        let after = &selected.dataset().columns()[logical];
        assert_eq!(after.label(), before.label());
        assert_eq!(after.fdr_curve(), before.fdr_curve());
        assert_eq!(after.mdf_curve(), before.mdf_curve());
    }
    Ok(())
}
```

The fix remaps `FDRCURVE_`, `MDFCURVE_` and `UNIQUE_VALS_` from a snapshot.
It removes stale indices and preserves missing curves and duplicates. At
threshold 2.5 the Rust example now gives **0.17758911, 0.01989714, 0.17758911**.
The C example agrees within 0.00000002.

## Naming decisions

Use `DatasetReader::open` as the shared entry point. `LoadedDataset` makes
the state change explicit. Keep AFNI's stored-row meaning for `nvox`,
`extract_float_brick` for scaled conversion and `brick_stat_spec` for the
decoded statistic. `PreparedSeries::time_point_count` names the temporal
axis explicitly. The previous method forwards to it for compatibility.

| Priority | Current API and problem | Proposed |
|---|---|---|
| First | [`read_any_volumes(path, &[2, 0])`](../crates/afni-io/src/volume.rs#L806) keeps three slots on the AFNI example. Slot 0 starts at −300, slot 1 is unloaded and slot 2 starts at 1700. For NIfTI it reads everything. | Keep the current behavior. Document partial loading separately from ordered selection. Teach `[2,0]` for the latter. Keep `read_any` scoped to volumes. |
| First | [`SubBrick::stats()`](../crates/afni-io/src/brik.rs#L414) computes min/max (`BRICK_STATS`). [`Header::brick_stats()`](../crates/afni-io/src/head.rs#L597) reads test descriptions (`BRICK_STATSYM` or `BRICK_STATAUX`). | Keep the AFNI distinction visible. Offer `brick_statcode(iv)` and `brick_stataux(iv)` only if they return those exact quantities. Prefer `brick_stat_spec(iv)` for a decoded `StatSpec`. Document `stats()` as the scaled range. |
| Next | `nvals`, `nvols`, `frame_count` and `voxel_count` refer to several axes. `NiftiHeader::voxel_count()` is 240 on `stat.nii`, while `VolumeReader::voxels()` is 120. | Keep `nvals` at the dataset level. Preserve format-specific names and document the dimension product. A time count must remain separate from `nvals`. |
| Keep | `Brik`, `Header`, `BrikType`, `BrickData`, `SubBrick` | Keep the names. Use `brik::Brik` and `head::Header` or local import aliases in mixed-format code. The module supplies the context. |
| Adopted | `Domain::sample_count` counts spatial locations. [`PreparedSeries::time_point_count`](../crates/afni-core/src/instacorr.rs#L347) counts time points. | Follow `TimeSeriesView::time_point_count` in InstaCorr. Keep `row_count` for stored rows and `Domain::sample_count` for the full spatial domain. |

### Names to keep

* **Keep the AFNI vocabulary that carries meaning.** `automask`, `despike9`,
  `bandpass_vectors`, `instacorr`, `aff12`, `xmat`, `StatSpec` and
  `SubBrickSelector` are good search terms. `correlation::kendall_tau_b`
  and `signal::normalize_l2` usefully expand `THD_ktaub_corr` and `THD_normalize`.
* **Keep file and model types separate.** `afni_io::stat::StatSpec` re-exports
  the core type. The two `ThresholdCurve` types really differ. The file
  version holds raw samples and core validates them. Prefer
  `RawThresholdCurve` for the file version in shared imports. Qualify
  `LabelTable` and `ColumnRange` for the same reason.
* **Keep `OneD`, `NimlDataset`, `Surface` and qualified `from_element`.**
  `surface_io::read_surface` returns `Surface` for multiple formats, so
  `AsciiSurface` would mislead. Use `OneD` for the file table and
  `DesignMatrix` for the regression model. `from_bytes(&[u8])` can borrow
  input. Use `parse` for text and `read` for paths.
* **Keep `stat` and `stats` compatible.** Teach `spec.p_value(...)` and
  `spec.critical_value(...)` together so callers need not guess the module
  from the plural. A future shared import path could expose `StatSpec`,
  `Tail`, `Probability` and `PValueEvaluator` together.
* **Keep the coordinate system visible.** `ijk_to_dicom_real` reads an
  optional attribute. `ijk_to_dicom` falls back to the cardinal matrix.
  `ijk_to_ras` changes the signs of x and y. `GridSpec` uses RAS, while a
  manually constructed `VolumeDomain` uses the supplied affine. Avoid
  assuming that every `world` value is AFNI DICOM.

## Where the core algorithms land

Rust module paths already supply most of the context carried by a C prefix.
The following distinctions should survive any cleanup.

| C starting point | Rust today | What a port needs to preserve |
|---|---|---|
| `THD_stat_to_pval`, `THD_pval_to_stat` | [`stats::p_value`, `critical_value`](../crates/afni-core/src/stats.rs#L1028) or methods on `StatSpec` | Choose `Tail` explicitly. For a voxel loop build one `PValueEvaluator`. |
| `THD_volume_thresh_to_pval`, `THD_volume_pval_to_thresh` | [`DataColumn::statistic_p_value`, `statistic_threshold`](../crates/afni-core/src/column.rs#L420) | The column carries the stat code and parameters. Avoid rebuilding these from a label. |
| `THD_stat_is_2sided` | [`fdr::afni_tail`](../crates/afni-core/src/fdr.rs#L247) for FDR conventions | These answer different questions. C takes `thrsign` and flags F as two-sided while the volume wrappers exempt F from p doubling. Rust uses the upper F tail and inspects correlation parameters. |
| `THD_fdrcurve_zval`, `THD_fdrcurve_zqtot` | `curve.interpolate(abs_stat)` for z(q), [`fdr::q_value_for_threshold`, `threshold_for_q`](../crates/afni-core/src/fdr.rs#L128) for q | C returns or consumes **z(q)**. Rust's q helpers convert. For original column 0 of the fixture above, at 2.5 the stored curve gives z ≈ 2.32828 and q ≈ 0.019897. |
| `THD_create_one_fdrcurve`, `THD_mdfcurve_mval` | `fdr::fdr_curves`, `DataColumn::missed_detection_fraction` | Curve creation and stored lookup are separate. Missing curves are representable. |
| `THD_const_detrend`, `THD_linear_detrend`, `THD_generic_detrend_L1` | [`signal::Detrend`](../crates/afni-core/src/signal.rs#L161) variants `Mean` and `Linear` with `apply`, plus `signal::detrend_l1` | Select the fit explicitly. The enum is useful across processing pipelines. |
| `THD_build_polyref`, `THD_build_trigref`, `THD_bandpass_OK`, `THD_bandpass_vectors` | `signal::legendre_basis`, `trigonometric_basis`, `band_plan`, `bandpass_vectors` | A plan contains more information than a Boolean check. Keep planning and filtering distinct. |
| `THD_pearson_corr`, `THD_pearson_corrd`, `THD_pearson_corr_wt`, `THD_spearman_corr` | [`correlation::pearson`, `weighted_pearson`, `spearman`](../crates/afni-core/src/correlation.rs#L53) | Rust uses immutable `f64` slices. Document the C precision and mutation variants together. |
| `THD_instacorr_prepare`, `THD_instacorr_getseed` | `instacorr::prepare_dataset`, [`PreparedSeries::correlate_rows`](../crates/afni-core/src/instacorr.rs#L406) | `getseed` returns a seed. `correlate_rows` takes stored row indices, builds a mean seed and returns correlations. This is a workflow match. |
| `THD_dataset_tshift` | `slice_timing::slice_time_correct_dataset` or `VolumeDataset::slice_time_correct` | Choose the wrapper when file timing metadata must be updated. |
| `THD_dataset_mismatch`, `THD_zeropad` | [`GridSpec::compatibility`, `GridSpec::pad`](../crates/afni-io/src/volume.rs#L566) | The comparison uses dimensions and absolute affine tolerance. C returns several mismatch flags. Padding a grid moves no voxel data. |
| `GA_scalar_costfun`, `GA_pearson_local` in `thd_correlate.c` | [`registration_cost::CostSpec::evaluate`](../crates/afni-core/src/registration_cost.rs#L285) | Registration costs warrant their own module even though the C source also contains ordinary correlations. Keep the familiar 3dAllineate option spellings. |

**Two more ambiguous imports.** `stats::Tail` chooses a probability tail.
`cluster::Tails` and `volume_cluster::Tails` govern joining positive and
negative regions. Surface defaults to `Merged`, volume to `Separate`.
Use qualified names or `SurfaceClusterTails` and `VolumeClusterTails` in
examples and choose a variant explicitly. Likewise, `geometry::Orientation`
is an axis direction and `mesh::Orientation` is triangle winding.

## Repair the lookup path before publishing it

The [I/O crosswalk](../crates/afni-io/docs/AFNI_C_API_CROSSWALK.md) and
[core crosswalk](../crates/afni-core/docs/AFNI_C_API_CROSSWALK.md) are a good
starting point. These were the misleading references at baseline. The TSV
is a release snapshot and its family classifications remain unchanged.

| Baseline reference | Source-checked correction |
|---|---|
| `DSET_load_one` | `3ddata.h:3843–3856` defines `DSET_load` and `DSET_unload_one`. Describe one-frame access as a Rust workflow. The C float extractor can trigger a dataset load. |
| `DSET_IJK_TO_DICOM_REAL`, `DSET_RANK`, `DSET_ORIENT`, `DSET_VIEWCODE` | Use `DSET_CMAT(ds, 1)` for the effective real matrix (`3ddata.h:1472–1477`). For disk fields use `IJK_TO_DICOM_REAL`, `DATASET_RANK`, `ORIENT_SPECIFIC`, `SCENE_DATA`. Use `DSET_BRICK_STATPAR` for a statistic parameter. |
| `THD_nifti_dataset`, `THD_1Ddset_to_mri`, `THD_read_affine_1D`, `THD_dmat44_inverse` | Cite `THD_open_nifti` / `THD_load_nifti`, `THD_open_1D` / `THD_load_1D`, the `mri_read_1D` and `THD_read_dvecmat` paths in `cat_matvec.c`, and `MAT44_INV` respectively. |
| `THD_extract_to_float` as a caller-provided buffer operation | C returns allocated storage for one brick or all bricks with `iv == -1` (`thd_dsetto3D.c:332–369`). `frame_into` is a useful different allocation strategy. |
| `THD_stat_to_pval_nostat`, `StatEvaluator`, `normal_quantile` | Use `THD_stat_to_pval`, `stats::PValueEvaluator` and `special::normal_upper_quantile_ln`. The last takes a log upper-tail probability. |
| `VolumeClusterResult`, `NeighborhoodCache`, `DatasetOverlaySpec` | Use `volume_cluster::VolumeClusters`, `cluster::ClusterNeighborhoods`, and `overlay::OverlaySpec` with `OverlayColumns`. `gpu_params` belongs to `OverlaySpec`. |
| `THD_open_dataset`, `THD_makemask`, `THD_countmask` marked `missing-domain` in the [inventory](../crates/afni-core/docs/THD_FUNCTION_INVENTORY.tsv) | These inherited the source file's status. Give them individual mappings for supported formats, partial mask creation and mask counts. Map `THD_extract_series` and `THD_extract_array` to volume access. Update the [generator](../crates/afni-core/tools/audit_thd_coverage.py), preserving the release baseline. |

### Next review

Try locating a selected brick, distinguishing stored from scaled data and
retrieving a q-value by searching only the C names in the guide. Keep
`VolumeReader` for streaming, `SurfaceDatasetReader` for NIML and GIfTI
metadata and `VolumeDataset` for volume-specific transformations.
The workspace tests now report 648 passing tests across both crates.

## Evidence and limits

* Compared AFNI `petepls` at `67fbf5a0e` with `afni-core` `4584359`,
  `afni-io` `0317d74` and AFNI Labs `8a4473c`. Both standalone Rust source
  trees matched their workspace copies. Used local NIFTIrust `src/lib.rs`,
  `src/image.rs`, `src/geometry.rs` and its paired examples as references.
* Re-ran the existing inventory generator into a temporary file. The local
  206 top-level `thd_*.[ch]` files yielded 1,971 distinct names by that
  script's ctags rules, including 1,067 starting with `THD_`. The checked-in
  [release audit](../crates/afni-core/docs/THD_LIBRARY_COVERAGE.md) used 156
  files and 1,403 names. The 568 additions include branch-specific MVPA,
  similarity matrix and regression work. These counts measure the source
  inventory. They cannot establish port completeness.
* Counted distinct top-level `3d*.c` files containing each symbol after
  stripping comments and string and character literals. Of 215 files,
  190 mentioned `THD_open_dataset`, 172 `DSET_load`, 157 `DSET_NVALS`,
  128 `DSET_NVOX`, 126 `EDIT_empty_copy`, 120 `DSET_write`, 81
  `THD_countmask` and 77 `THD_makemask`. These are lexical counts,
  including conditional code. They prioritize common workflows.
* Among the 71 individually reviewed `THD_*` entries marked covered or
  partial, 42 exact spellings appeared in the two crosswalks, 39 in
  `src/**/*.rs` including comments and 47 in their union. Neither crate
  had Rustdoc search aliases. The separate TSV includes all 71. A source
  mention alone does not guarantee a Rustdoc search result.
* Ran `cargo test --offline --locked -p afni-io -p afni-core` in AFNI Labs
  with default features. All 643 reported tests passed on the reviewed
  revision. Compiled the example and a second curve probe against the
  local `src/libmri.a`. The latter returned z(q) values of 1.34822,
  2.32828 and 1.34822 in selector order. Separate probes used installed
  AFNI 26.3.16 `3dinfo`,
  `3dmaskdump`, `cdf` and `fdrval`. For example, two-sided `Ttest(23)`
  gave p ≈ 0.0199941 at 2.5 and a critical value ≈ 2.80734 at p = 0.01
  in both implementations. The installed binaries and local C branch
  are separate references. This is a source and workflow review, with
  selected behavior checks and no developer usability study.
