# Coverage of AFNI `thd_*.[ch]` libraries

This audit answers two different questions:

1. Which AFNI `thd_*` operations already have an equivalent in `afni-core` or
   `afni-io`?
2. Which absent operations are useful missing functionality, rather than C
   infrastructure that a Rust crate should not reproduce?

The function-level data is in
[`THD_FUNCTION_INVENTORY.tsv`](THD_FUNCTION_INVENTORY.tsv). Regenerate it with:

```sh
python3 tools/audit_thd_coverage.py /path/to/afni/src \
    docs/THD_FUNCTION_INVENTORY.tsv
```

## Source snapshot and method

The audit uses the clean official AFNI checkout at commit
`767f53dc75a976d3d267a37a95cb7bfae7bf0cbb` (2026-09-17), the source matching
the installed AFNI 26.2.08. It contains 156 top-level `thd_*.c`/`thd_*.h`
files. The system `ctags` finds 1,403 unique, non-`static` function definitions
in 141 of them; the remaining files are data/type/macro headers or have no
externally visible definition.

This intentionally does **not** use the nearby `somemvpa` AFNI working tree:
that checkout has uncommitted work in `thd_mvpa` and `thd_patterns`. Audit
released/library coverage first; add those files when their API stabilizes.

The TSV has two review levels:

| `basis` | Meaning |
|---|---|
| `symbol-reviewed` | The individual C function was matched to a Rust callable, or confirmed missing. |
| `source-family` | The function inherits a conservative status from its source file's responsibility. It is a triage result, not a one-to-one claim. |

Do not treat the raw totals as a completion percentage. One missing atlas file
can expose hundreds of small lifecycle/query functions, while one Rust call
can replace a sequence of many C dataset functions.

## Result at a glance

One hundred one high-value symbols were reviewed individually:

| Status | Count | Meaning |
|---|---:|---|
| Covered | 83 | A direct Rust callable or an intentionally equivalent safe operation exists. |
| Partial | 8 | The computation exists, but not the same dataset wrapper or standalone API. |
| Missing | 0 | No individually reviewed high-value symbol is currently absent. |
| Not needed | 10 | Rust deliberately avoids AFNI's mutable global control APIs. |

The complete source-family triage is:

| Status | Functions | Interpretation |
|---|---:|---|
| Covered | 132 | File responsibility is implemented in Rust; some private C controls are intentionally hidden. |
| Partial | 450 | Important behavior exists, but the C file also contains unported wrappers or algorithms. |
| Missing domain | 566 | A substantive algorithm/domain is absent. |
| Missing support | 11 | Optional support code, currently MD5 only. |
| Out of scope | 175 | Networking, sessions, browser/system integration, destructive file operations, or process-global state. |
| Not needed | 52 | C string/container/allocation machinery and global controls replaced by Rust values and ownership. |
| Legacy/unsupported | 17 | Analyze, CTF, MPEG/display-brick, or standalone legacy utility behavior. |
| Individually confirmed missing | 0 | No individually reviewed high-value gap remains. |

## Confirmed direct or close equivalents

The TSV preserves the release snapshot. The mappings below include subsequent
work, including the shared reader. Use these for individual symbols where
the TSV inherited a broader source-family status.

### Statistics and FDR (`afni-core`)

| AFNI C | Rust | Coverage |
|---|---|---|
| `THD_stat_to_pval` | `stats::p_value`, `PValueEvaluator::evaluate` | Covered; tail is explicit. |
| `THD_pval_to_stat` | `stats::critical_value`, `critical_value_ln` | Covered. |
| `THD_volume_pval_to_thresh` | `DataColumn::statistic_threshold` | Covered with an explicit tail. |
| `THD_volume_thresh_to_pval` | `DataColumn::statistic_p_value` | Covered with an explicit tail. |
| `THD_stat_is_2sided` | `fdr::afni_tail` | Covered for AFNI-compatible implicit-tail behavior. |
| `THD_stat_to_zscore` | `p_value` + normal quantile | Partial: composable, no one-call wrapper. |
| `THD_fdrcurve_zval` | `fdr::q_value_for_threshold` | Converts C z(q) to q. |
| `THD_fdrcurve_zqtot` | `fdr::threshold_for_q` | Accepts q in place of z(q). |
| `THD_mdfcurve_mval` | `fdr::missed_detection_fraction` | Covered. |
| `THD_create_one_fdrcurve` | `fdr::fdr_curves` | Covered. |
| `THD_create_all_fdrcurves` | call `fdr_curves` per column | Partial: no mutable dataset-wide wrapper. |

The underlying distribution functions in `thd_StatsPDL.c` are covered by the
`stats`/`special` implementation, but the C helper names are not mirrored one
for one. The conformance suite is the stronger evidence here.

### Filtering and InstaCorr (`afni-core`)

| AFNI C | Rust | Coverage |
|---|---|---|
| `THD_build_polyref` | `signal::legendre_basis` | Covered. |
| `THD_build_trigref` | `signal::trigonometric_basis` | Covered. |
| `THD_const_detrend` | `signal::Detrend::Mean` | Covered. |
| `THD_linear_detrend` | `signal::Detrend::Linear` | Covered. |
| `THD_quadratic_detrend` | `signal::Detrend::Quadratic` | Covered. |
| `THD_cubic_detrend` | `signal::Detrend::Cubic` | Covered through equivalent least-squares projection. |
| `THD_generic_detrend_L1` | `signal::detrend_l1` | Covered with AFNI's `f32` simplex tolerance, pivot order, polynomial basis, and extra orts. |
| `THD_despike9` | `signal::despike9` | Covered in `f64`. |
| `THD_vectim_despike9` | `signal::despike9_rows` | Covered without the C container. |
| `THD_normalize` | `signal::normalize_l2` | Covered. |
| `THD_bandpass_OK` | `signal::band_plan` validation | Covered. |
| `THD_bandpass_remain_dim` | `signal::bandpass_remaining_dimension` | Covered. |
| `THD_bandpass_vectors` | `signal::bandpass_vectors` | Covered and parity-tested. |
| `THD_bandpass_vectim` | `signal` + `processing` | Partial: operation exists, `MRI_vectim` wrapper does not. |
| `THD_instacorr_prepare` | `instacorr::prepare_dataset` | Covered. |
| `THD_instacorr_getseed` | `PreparedSeries::correlate_rows` | Covered as part of ROI-seed correlation. |
| `THD_instacorr` | `PreparedSeries` correlation methods | Covered as a file-neutral workflow. |
| `THD_dataset_tshift` | `slice_timing::slice_time_correct_dataset` | Covered for AFNI's detrend/interpolate/clip/restore path and every public `3dTshift` interpolation mode; `afni-io::VolumeDataset::slice_time_correct` consumes and updates file timing metadata. |

Slice-time conformance covers Fourier, linear, cubic, quintic, heptic,
weighted-sinc 5, and weighted-sinc 9 against live `3dTshift`, plus an explicit
reference with ignored initial points for the Fourier path. The nearest-neighbor
and two-step kernels in `thd_shift2.c` are marked experimental in AFNI and are
not selectable through `3dTshift`.

### Correlation and distance (`afni-core`)

| AFNI C | Rust | Coverage |
|---|---|---|
| `THD_pearson_corr`, `THD_pearson_corrd` | `correlation::pearson` | Covered. |
| `THD_pearson_corr_wt`, `THD_pearson_corrd_wt` | `correlation::weighted_pearson` | Covered; Rust rejects negative weights. |
| `THD_pearson_partial_corr`, `THD_pearson_partial_corrd` | `correlation::partial_pearson` | Covered with explicit undefined-case errors. |
| `THD_covariance` | `correlation::covariance` | Covered. |
| `THD_spearman_corr*` | `correlation::spearman` | Covered, nondestructively. |
| `THD_ktaub_corr` | `correlation::kendall_tau_b` | Covered; direct `O(n²)` rather than AFNI's dataset-scale algorithm. |
| `THD_quadrant_corr` | `correlation::quadrant` | Covered, nondestructively. |
| `THD_quantile_corr` | `correlation::quantile` | Covered; bin count is explicit rather than global. |
| `THD_tictactoe_corr` | `correlation::tictactoe` | Covered, nondestructively. |
| `THD_distance` | `correlation::distance` | Covered for both L1 and L2 modes. |

### Automasking and clip estimation (`afni-core`)

| AFNI C | Rust | Coverage |
|---|---|---|
| `THD_cliplevel` | `automask::clip_level` | Covered for floating-point images using AFNI's histogram algorithm. |
| `THD_automask`, `mri_automask_imarr` | `automask::automask_frames` | Covered; absolute-mean and positive-mean frame combination are explicit. |
| `mri_automask_image` | `automask::automask_3d` | Covered; complete masks match live AFNI for fixed/gradual clipping, peel settings, and exterior clipping. |
| `mri_automask_image2D` | `automask::automask_2d` | Covered by the distinct AFNI 2D algorithm and live comparison. |
| `THD_mask_clust` | `automask::keep_largest_component_6` | Covered. |
| `THD_mask_erodemany` | `automask::peel_and_restore` | Covered. |
| `THD_mask_fillin_once` | `automask::fill_axis_gaps_once` | Covered. |
| `THD_automask_set_*`, `THD_automask_extclip` | `AutomaskOptions`, `FrameCombination` | Not needed as setters: Rust uses explicit per-call values instead of process-global controls. |

The API is file-neutral and accepts voxel slices plus dimensions. The live
conformance test writes a temporary synthetic NIfTI only to compare the Rust
mask voxel-for-voxel with the installed `3dAutomask`; file handling remains in
`afni-io`.

### Volume and metadata I/O (`afni-io`)

| AFNI C | Rust | Coverage |
|---|---|---|
| `THD_open_nifti`, `THD_load_nifti` | `NiftiReader::open`, `Nifti::read` | Covered. |
| `THD_write_nifti` | `Nifti::write_with_options` | Covered. |
| `nifti_set_afni_extension` | `Nifti::set_afni_header` | Covered. |
| `THD_open_niml`, `THD_load_niml` | `NimlDataset::read` | Covered; Rust loading is eager. |
| `THD_write_niml` | `NimlDataset::{write, write_binary}` | Covered. |
| `NI_read_gifti`, `NI_write_gifti` | `Gifti::{read, write}` | Covered. |
| `THD_open_dataset`, `DSET_load` | `DatasetReader::open(name)?.load()?` | File-based HEAD/BRIK, NIfTI, NIML and GIfTI data with ordered selectors. |
| `THD_makemask` | `VolumeMask::from_nonzero` | Partial. Finite nonzero values only. |
| `THD_countmask` | `VolumeMask::count`, `SampleMask::count` | Number selected. |
| `THD_extract_series`, `THD_extract_array` | `VolumeReader::voxel_series`, `Volume::voxel_series_into` | Scaled values for one voxel. |
| `THD_extract_float_brick` | `LoadedDataset::extract_float_brick`, `SubBrick::to_f32`, `Volume::frame` | Covered, with documented RGB/nonfinite differences. |
| `THD_extract_to_float` | `VolumeReader::frame` | Partial. C allocates one or all bricks. Rust `frame_into` also supports caller-owned storage for one frame. |
| `THD_open_1D`, `THD_load_1D`, `THD_write_1D` | `OneD::{read, write}` | Covered. |

The following whole C workflows are present under a safer shape even though
many mutation/cache helper functions have no Rust names:

- `thd_atr.c`, `thd_auxdata.c`, `thd_dsetatr.c`, `thd_initdblk.c` →
  `Header`, statistic metadata, labels, history, and builders.
- `thd_opendset.c`, `thd_loaddblk.c`, `thd_writedblk.c`,
  `thd_writedset.c`, `thd_3Ddset.c` → `VolumeReader`, `BrikReader`, `Brik`,
  `VolumeDataset`, and streaming writers.
- `thd_nimlatr.c` → `Header::{from_niml,to_niml}` and AFNI NIfTI-extension
  handling.
- `thd_compress.c`, `thd_base64.c`, `thd_serialate.c` → internal pure-Rust
  compression/Base64/binary coding.

### Geometry and grids (both crates)

| AFNI C | Rust | Coverage |
|---|---|---|
| `THD_compute_oblique_angle` | `afni_io::geometry::oblique_angle` | Covered. |
| `THD_daxes_to_mat44` | `Header::ijk_to_dicom_cardinal` | Covered. |
| `THD_set_daxes_to_dicomm` | cardinal matrix construction | Covered without mutation. |
| `THD_dataset_mismatch` | `GridSpec::compatibility` | Partial: grid/affine compatibility, not every AFNI mismatch flag. |
| `THD_zeropad` | `VolumeDomain::pad`, `GridSpec::pad` | Partial: adjusted grid is covered; callers still move/build voxel data. |

`thd_coords.c` contains many cardinal, real-affine, orientation, and index
wrappers. Most can be composed from `Header`, `GridSpec`, and `VolumeDomain`,
but only the three symbols above were checked individually. This is a good
candidate for a second, focused audit because convenience gaps can masquerade
as missing math.

## Major missing domains

The following are real bodies of functionality, but should be prioritized by
consumer need rather than by C function count.

| AFNI sources | What is missing | Assessment |
|---|---|---|
| Remaining functions in `thd_automask.c`; `thd_brainormalize.c`, `thd_makemask.c` | General mask morphology/bounding boxes/depth, brain normalization, and mask-expression workflows. | Clip estimation and complete 2D/3D automasking are now covered. Add the remaining operations when consumers need them. |
| `thd_correlate.c`, `thd_incorrelate.c`, `thd_Tcorr1D.c`, `thd_bstrap_corr.c`, `thd_ballcorr.c` | INCOR/3dQwarp, bootstrap, distance correlation, and ball correlation. | Pearson/covariance, weighted and partial Pearson, Spearman, Kendall tau-b, quadrant, quantized/tic-tac-toe ranks, and L1/L2 distance now have small slice APIs. The eleven 3dAllineate costs, including histogram metrics and local/composite correlation, are now covered by `registration_cost`; see [REGISTRATION_COSTS.md](REGISTRATION_COSTS.md). The remaining methods are separate algorithms. |
| `thd_despike_L1.c` and general despike functions | General robust despiking. | Nine-point despiking is covered by `signal::despike9`; the broader L1 algorithm remains. |
| Experimental modes in `thd_shift2.c` | Nearest-neighbor and two-step experimental shift kernels. | Every interpolation mode exposed by `3dTshift` is covered. The remaining kernels are explicitly marked experimental and “DO NOT USE” in AFNI. |
| `thd_warps.c`, `thd_vecwarp.c`, `thd_rot3d*`, `thd_shear3d*`, `thd_shearwarp.c`, `thd_shift2.c` | Image resampling/interpolation, nonlinear/legacy warps, shifts and rotations. | Large domain. `afni-core::affine` currently represents transforms only; it does not resample images. |
| `thd_median.c`, `thd_winsor.c`, `thd_svdblur.c`, `thd_edge_dog*`, `thd_outlier_count.c`, `thd_ljungbox.c`, `thd_entropy16.c` | Volume/time-series filters and QC metrics. | Add piecemeal when a program needs them. |
| `thd_fitter.c`, `thd_lasso.c`, `thd_ttest.c`, `thd_makefi*.c` | Estimation, fitting, t-tests, and model output. | Separate from the current file-neutral design-metadata work; likely later-phase core functionality. |
| `thd_atlas*`, `thd_ttatlas_*` | Atlas discovery, query, labels, transforms, web/resource integration. | Substantial product/domain layer, not merely low-level I/O. Keep resource discovery out of `afni-core`. |
| `thd_depth*`, `thd_center.c`, `thd_conformist.c`, `thd_mnicoords.c` | Distance transforms, morphology, centering/conforming, assorted spatial operations. | Review alongside automask/resampling design. |
| `thd_opentcat.c`, `thd_get_tcsv.c` | Virtual time concatenation and timing CSV ingestion. | Core/IO building blocks exist, but the workflows do not. |

## Partial areas that should not be counted as missing wholesale

| AFNI sources | Existing Rust foundation | Remaining work |
|---|---|---|
| `thd_bstats.c`, `thd_mean_dset.c`, `thd_countb.c` | `reduction`, `processing`, `DataColumn` range reports. | AFNI cached brick-stat mutation, dataset scaling, and exact wrappers. |
| `thd_dset_nbhd.c` | `VolumeDomain` indexing and NN1/2/3 offsets/clustering. | General caller-shaped neighborhood extraction. |
| `thd_dset_to_vectim.c`, `thd_dsetrow.c` | `TimeSeriesView`, processing loops, volume voxel-series access. | Mutable `MRI_vectim`-style cache and C row wrappers are unnecessary; add only missing operations. |
| `thd_1Dtodset.c`, `thd_dsetto1D.c`, `thd_Xdataset.c` | `.1D`, `aff12.1D`, `X.xmat.1D`, core adapters. | Arbitrary dataset insertion/export and AFNI's mapped X-dataset lifecycle. |
| `thd_info.c` | Geometry, labels, stats, extrema summaries. | AFNI-formatted reporting and a few convenience summaries. |
| `thd_idcode.c`, `thd_checkidc.c`, prefix helpers | Domain IDs and AFNI-style write IDs. | Global registries and exact generator APIs are intentionally absent. |

## Intentionally outside `afni-core` / `afni-io`

These should not become “coverage goals” for the low-level crates:

- `thd_http.c`, `thd_iochan*`, `thd_trusthost.c`: sockets, HTTP, shared
  memory, host trust.
- `thd_selenium.c`: browser automation.
- `thd_vcheck.c`, `thd_getpathprogs.c`, `thd_initalldir.c`: installed-AFNI
  discovery and update/version machinery.
- `thd_logafni.c`, `thd_forcemalloc.c`, `thd_store_index.c`: process-global
  runtime/debug state.
- `thd_initsess.c`, `thd_dsetinsess.c`, `thd_dsetinslist.c`: AFNI GUI/session
  ownership.
- `thd_delete.c`, broad parts of `thd_filestuff.c`: destructive filesystem and
  platform glue.
- `thd_table.c`, `thd_intlist.c`, `thd_sarr.c`, `thd_strfunc.c`: C container
  and string machinery replaced by Rust types.

Legacy Analyze, CTF, MPEG, `FD_brick`, and standalone orientation/display
utilities are classified as unsupported unless a real consumer appears.

## Recommended next passes

1. Audit `thd_coords.c` symbol by symbol and add missing convenience methods
   only where they reduce coordinate-convention mistakes.
2. Reuse `correlation::pearson` from InstaCorr where doing so does not disturb
   its prepared-unit-vector fast path; add mutual information only with an
   explicit histogram/binning API.
3. Add dataset adapters for automasking in `afni-io` only when a consumer needs
   them; keep the algorithm and its explicit options file-neutral here.
4. Keep resampling/warps and atlas services as explicit later domains. Their
   function counts should not distort the low-level crates' 1.0 readiness.

## Maintenance

The TSV is a generated triage artifact; edit classifications in
`tools/audit_thd_coverage.py`, then regenerate it. Add exact symbol overrides
when a function is reviewed or ported. Re-run against a newer official AFNI
commit before a 1.0 release and record the new commit here.
