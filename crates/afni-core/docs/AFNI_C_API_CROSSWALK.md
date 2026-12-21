# afni-core to AFNI/SUMA C API crosswalk

This is the reverse index for developers who remember an AFNI or SUMA C
symbol and want the corresponding `afni-core` API. It complements
[`DIFFERENCES_FROM_AFNI.md`](DIFFERENCES_FROM_AFNI.md), which records behavioral
differences, copied quirks, and features that have not been ported.

For a broader inventory of what is present and absent across the AFNI
`thd_*.[ch]` libraries, see
[`THD_LIBRARY_COVERAGE.md`](THD_LIBRARY_COVERAGE.md).

The Rust and C APIs do not always have the same shape. AFNI often combines
stateful dataset objects, macros, and program-specific loops; `afni-core`
separates file-neutral values from checked algorithms. The tables therefore
distinguish direct ports from broader workflow correspondences.

The tables include every public module and every public *callable family*.
Mechanical constructors, accessors, collection methods, and enum code/name
conversions are grouped with their owning type. Rustdoc remains the exhaustive
signature reference.

## How to read the C column

| Mark | Meaning |
|---|---|
| **Direct** | The Rust operation deliberately implements one named AFNI/SUMA C operation. |
| **Program** | The Rust operation reproduces a named AFNI/SUMA program or a well-defined part of it. |
| **Workflow** | It replaces a repeated C loop, macro sequence, or mutable-object operation. |
| **Core** | It is a file-neutral Rust model or safety layer with no useful one-to-one C analogue. |

Names refer to the [official AFNI source tree](https://github.com/afni/afni/tree/master/src).

## Start here: common computations

| AFNI/SUMA C or program | `afni-core` | Notes |
|---|---|---|
| `THD_stat_to_pval`, `THD_pval_to_stat`, `cdf`, `nifticdf` | `stats::{p_value, critical_value, critical_value_ln}`, `PValueEvaluator` | Tail choice is explicit in Rust; see the differences log for the cases where AFNI implies it. |
| `NI_stat_decode`, `NI_stat_encode`, `FUNC_*_TYPE` | `stat::{StatKind, StatSpec}` | File-neutral statistic identity and parameters. File parsing lives in `afni-io`. |
| `mri_fdrize`, `mri_fdr_curve` | `fdr::{fdrize, fdrize_p_values, fdr_curves}` | Direct single-precision parity port, including AFNI's tie behavior by default. |
| `THD_fdrcurve_zval`, `THD_fdrcurve_zqtot`, `THD_mdfcurve_mval` | `fdr::{q_value_for_threshold, threshold_for_q, missed_detection_fraction}` | C uses z(q) for the FDR operations. Rust accepts or returns q directly. |
| `DC_spectrum_AJJ`, `DC_spectrum_ZSS`, `NJ_bigmaps_init` | `afni_colors::{spectrum_ajj, spectrum_zss, AfniColorScale}` | AFNI's byte color tables and default scale. |
| `SUMA_MakeStandardMap`, `SUMA_MakeColorMap`, `SUMA_MakeColorMap_v2` | `suma_colormaps::SumaColorMap` | The nine standard SUMA maps. |
| `SUMA_ScaleToMap_Interactive`, `AFNI_newnewfunc_overlay` | `threshold::{Threshold, FadeModel}`, `overlay::{evaluate_rows, evaluate_dataset}` | Threshold semantics, pane lookup, fading, brightness, and opacity are split into explicit pieces. |
| `SUMA_SurfClust` / `SurfClust` | `cluster::{label_clusters, label_clusters_cached}` | Surface clustering; exact differences in millimetre neighborhoods are documented. |
| `GA_interp_NN` | `sampling::VolumeSampler::nearest_neighbor` | Nearest intensity from a float frame. `nearest_ijk` also exposes its index. |
| `GA_interp_linear` | `sampling::VolumeSampler::trilinear` | Blend along i, j and k in float precision. `trilinear_corners` exposes all eight values and weights. |
| `GA_set_outval` | `sampling::VolumeSampler::with_outside_value` | Per-sampler fill value, default zero. |
| `NIH_find_clusters` / `3dClusterize` | `volume_cluster::cluster_volume` | NN1/2/3 volume clustering and report/map results. |
| `THD_build_polyref`, `THD_build_trigref`, `THD_*_detrend`, `THD_despike9`, `THD_normalize`, `THD_bandpass_vectors` | `signal::{legendre_basis, trigonometric_basis, Detrend, detrend_l1, despike9, normalize_l2, bandpass_vectors}` | The bandpass and robust L1 paths are direct parity ports; other signal arithmetic is generally `f64`. |
| `THD_pearson_corr*`, `THD_covariance`, `THD_spearman_corr*`, `THD_ktaub_corr`, `THD_quadrant_corr`, `THD_quantile_corr`, `THD_tictactoe_corr`, `THD_distance` | `correlation::{pearson, weighted_pearson, partial_pearson, covariance, spearman, kendall_tau_b, quadrant, quantile, tictactoe, distance}` | Checked, nondestructive slice APIs replace C's pointer/length, destructive rank variants, and mutable quantile setting. |
| SUMA InstaCorr call sequence | `instacorr::{prepare_rows, prepare_dataset, PreparedSeries}` | Clean data, construct a seed, and correlate it with all series. |
| AFNI `parser.f`, `ccalc`, `1deval` | `calc::Expr::{parse, eval, eval_vars}` | AFNI-compatible scalar expression functions plus documented Rust extensions. |
| `ROI2dataset`, `SUMA_NodesInROI` | `roi::{Roi, rois_to_dataset, overlapping_nodes}` | Preserves the distinct ordered/drawn/unique node behaviors. |
| `SUMA_getoffsets2`, ROI grow/shrink/join/fill paths | `roi_ops` | True graph-distance operations deliberately differ from one SUMA approximation. |
| `Tract_Length` | `tract::Tract::length` | Polyline length; selection and bounds are file-neutral additions. |

## Statistics and multiple comparisons

| `afni-core` callable family | Purpose | AFNI/SUMA C equivalent |
|---|---|---|
| `StatKind::{from_code, code, name, num_params, is_afni_brick_stat}` | AFNI/NIfTI statistic code table. | **Direct:** `FUNC_*_TYPE`, `NI_STAT_*`, and NIfTI intent constants. |
| `StatSpec::{new, parse, to_statsym, from_intent, from_nifti_intent}` | Validated statistic parameters and `Ttest(23)`-style spelling. | **Direct/workflow:** `NI_stat_decode`, `NI_stat_encode`, `THD_store_datablock_stataux`. |
| `Probability` constructors/accessors and `Tail` | Accurate ordinary/log probabilities and explicit tail meaning. | **Core.** AFNI commonly passes `double` p/q values and implies the tail from context. |
| `p_value`, `PValueEvaluator::{new, evaluate}`, `StatSpec::p_value` | Statistic to probability. | **Direct:** `THD_stat_to_pval`, distribution code in `thd_statpval.c`, `mri_stats.c`, and `nifticdf.c`. |
| `critical_value`, `critical_value_ln`, `StatSpec::critical_value` | Probability to statistic. | **Direct:** `THD_pval_to_stat` and NIfTI CDF inverse routines. |
| `DataColumn::{statistic_threshold, statistic_p_value}` | Convert between a probability and threshold using the column's statistic metadata. | **Direct/workflow:** `THD_volume_pval_to_thresh`, `THD_volume_thresh_to_pval`; `Tail` replaces `as_1_sided`. |
| `special::{ln_gamma, ln_beta, inc_beta_ln, inc_gamma_ln, normal_ln_tails, normal_upper_quantile_ln, ...}` | Log-space numerical primitives used by statistics. | **Workflow/direct ancestry:** CDFLIB/NIfTI CDF routines; `normal_upper_quantile_ln` follows AFNI's `qginv` strategy. These are general math APIs. |
| `QValue::{new, get}`, `z_for_q`, `q_for_z` | AFNI's z(q) representation. | **Direct:** `QTOZ`, `ZTOQ`, `qginv`, `qg`. |
| `q_value_for_threshold`, `threshold_for_q`, `minimum_q`, `missed_detection_fraction` | Evaluate stored FDR/MDF curves. | **Workflow:** `THD_fdrcurve_zval` and `THD_fdrcurve_zqtot` with q conversion. **Direct:** `THD_mdfcurve_mval`. |
| `afni_tail`, `fdrize`, `fdrize_p_values`, `fdr_curves` | Build AFNI-compatible FDR results and curves. | **Workflow:** `THD_stat_is_2sided`, `mri_fdrize`, `mri_fdr_curve`. |
| `benjamini_hochberg` | Textbook BH/BY correction. | **Core addition.** It is intentionally separate from AFNI's FDR curve algorithm. |
| `curve::ThresholdCurve` constructors, lookup, validation, and inversion | Validated sampled curve table. | **Core model** for AFNI `FDRCURVE_*` and `MDFCURVE_*` arrays; interpolation follows AFNI's clamped four-point cubic. |

## Colors, thresholds, overlays, and compositing

| `afni-core` callable family | Purpose | AFNI/SUMA C equivalent |
|---|---|---|
| `afni_colors::{spectrum_ajj, spectrum_zss}` | Hue to AFNI RGB bytes. | **Direct:** `DC_spectrum_AJJ`, `DC_spectrum_ZSS` in `display.c`. |
| `AfniColorScale::{name, from_name, table, to_color_table, to_color_map}` | AFNI's big maps and default overlay map. | **Direct/workflow:** `NJ_bigmaps_init`, `BIGMAP_NAMES`, `pbardefs.h`, `AFNI_COLORSCALE_DEFAULT`. |
| `SumaColorMap::{name, from_name, colors, to_color_table}` | SUMA standard colormaps. | **Direct:** `SUMA_MakeStandardMap`, `SUMA_MakeColorMap`, `SUMA_MakeColorMap_v2`. |
| `Rgba`, `ColorStop`, `ContinuousColorMap`, `ColorTable` constructors and sampling methods | General color values, interpolation, and value-range lookup. | **Core** representation; encoded-RGB interpolation matches the usual AFNI/SUMA path when selected. |
| `labels::{LabelTable, LabelColorPolicy, LabelColorMap, stable_label_rgb}` | Validate labels and select colors for integer keys. | **Workflow/core:** SUMA label-dataset color lookup; the stable fallback palette is a Rust design. |
| `Threshold::{validate, passes}` | Exact display-threshold boundaries. | **Direct semantics:** SUMA threshold modes used by `SUMA_ScaleToMap_Interactive`. |
| `FadeModel::{validate, factor}` | AFNI or SUMA transparent-threshold alpha. | **Direct:** `AFNI_newnewfunc_overlay` for volumes; `alphaOpacitiesForOverlay` for SUMA. |
| `transfer_threshold` | Move a cutoff between statistics while preserving p. | **Workflow:** AFNI/SUMA matched-p threshold behavior, expressed through explicit statistic/tail inputs. |
| `ColorTable`, `PaneRule`, `OverlaySpec`, `OverlayInputs`, `OverlayColumns` methods | Define display mapping and validate its inputs. | **Workflow/core:** state spread across AFNI overlay and SUMA surface-controller structures. |
| `evaluate_rows`, `evaluate_dataset`, `OverlaySpec::gpu_params` | Produce colors, pass masks, diagnostics, or equivalent GPU parameters. | **Program/workflow:** `SUMA_ScaleToMap_Interactive` and `AFNI_newnewfunc_overlay`. |
| `composite::{to_premultiplied, from_premultiplied, over, composite_layers, gray_underlay}` | Straight-alpha overlay composition. | **Workflow/core:** AFNI/SUMA display compositing; explicit layer model is Rust-side. |

## Surfaces, volumes, clusters, and ROIs

| `afni-core` callable family | Purpose | AFNI/SUMA C equivalent |
|---|---|---|
| `SurfaceTopology` construction, neighbor/edge/ring/component/diagnostic methods | Validated triangle connectivity. | **Workflow:** SUMA surface topology structures and `SUMA_Make_Edge_List_eng`; deterministic diagnostics are **Core** additions. |
| `icosahedron::{linear_icosahedron, map_surface}` | Build the standard target and map it onto a registered RAS sphere. | **Workflow:** linear-depth `MapIcosahedron`, `SUMA_CreateIcosahedron`, `SUMA_MapSurface`. |
| `icosahedron::suma_sphere_center` | Default for `map_surface` and `map_from_std`. Fit up to 500 groups of four vertices in GIfTI RAS mm. | `SUMA_GetCenterOfSphereSurface`, as stored by `SUMA_SetSphereParams`. Equal random scores can sort differently across C libraries. |
| `icosahedron::extrema_sphere_center` | Pass the opposing-extrema estimate to either explicit-center function to retain the previous fit. | Alternative to the SUMA fit. |
| `map_surface_with_center`, `map_from_std_with_center` | Reuse one center in either direction. | To reuse `sphere->SphereCenter`, negate DICOM X and Y to get RAS. |
| `map_surface` → `Vec<MapRow>` | One triangle per target, ready to use. IDs and weights stay in face order. | `SUMA_MorphInfo2M2M` repacks SUMA's map with the largest weight first. Rust exposes that ID via `nearest_node()`. |
| `MapRows::nearest_dataset_to_std` | Copy every numeric column from the same winning vertex. Preserve integer keys, column types and label tables. Missing indexed winners yield zero. | `SUMA_morphDsetToStd(data, rows, 1)` with exact typed copies. |
| `MapRows::interpolate_dataset_to_std` | Return a dense surface dataset with all continuous columns in order. Indexed inputs use vertex IDs and zero for missing nodes. | `SUMA_morphDsetToStd(data, rows, 0)` with f64 output. Rust clears native IDs, recorded ranges and FDR/MDF curves. |
| `MapRows::{positions_to_std, interpolate_to_std}` | Import the trait to map all XYZ or a dense continuous column with the same rows. | **Workflow:** `SUMA_morphToStd`, `SUMA_morphDsetToStd` (weighted). |
| `MapRow::{position_to_std, interpolate_to_std}` | Apply one triangle’s weights to native XYZ or continuous values. | **Workflow:** `SUMA_morphToStd`, `SUMA_morphDsetToStd` (weighted). |
| `icosahedron::map_from_std` | Build reusable triangle IDs and weights per native vertex. | `SUMA_MapSurface(native_sphere, standard_sphere, ...)` |
| `icosahedron::interpolate_from_std` | Return continuous values from the standard mesh to native vertices. | Weight all three corners using `SUMA_MorphInfo2M2M` indices and weights. |
| `icosahedron::nearest_from_std` | Sample standard labels for each destination native vertex using its registered sphere. | **Workflow:** `SUMA_MapSurface(native_sphere, standard_sphere, ...)` then `SUMA_MorphInfo2M2M` and nearest selection. |
| `MapRow::{nearest_node, nearest_to_std}` | Copy the first maximum-weight corner’s value without numeric conversion. | **Direct semantics:** `SUMA_MorphInfo2M2M`, `SUMA_M2M_interpolate` with `useClosest` (`-NN_dset_map`). |
| `SurfaceMesh` construction and geometry methods | Normals, areas, volume, bounds, nearest nodes, and graph distances. | **Program/workflow:** SUMA `SurfaceMetrics`, `SurfMeasures`, and geometry helpers such as `SUMA_Surf_Curvature`/distance paths. |
| `cluster::{ClusterNeighborhoods, label_clusters, label_clusters_cached}` | Surface connectivity cache and cluster labeling. | **Program:** `SurfClust` / `SUMA_SurfClust`. |
| `VoxelConnectivity::{from_nn, nn, offsets}`, `VoxelThreshold`, `VolumeClusterParams` | NN1/2/3 and threshold/size rules. | **Direct/program:** `3dClusterize` option semantics and `NIH_find_clusters`. |
| `cluster_volume`, `VolumeClusters` query methods | Label, rank, summarize, and map volume clusters. | **Program:** `3dClusterize`, including peak, centroid, bounding box, and `-pref_map`. |
| `automask::{clip_level, automask_3d, automask_frames}` | AFNI clip estimation and 3D/3D+time brain-mask generation. | **Direct:** `THD_cliplevel`, `mri_automask_image`, and `THD_automask`. Process-global C controls are explicit `AutomaskOptions`; live tests compare complete masks with `3dAutomask`. |
| `automask::automask_2d` | The distinct AFNI 2D automask pipeline. | **Direct:** `mri_automask_image2D`; live-tested against `3dAutomask` on a one-slice dataset. |
| `automask::{keep_largest_component_6, peel_and_restore, fill_axis_gaps_once}` | Automask morphology primitives in domain order. | **Direct:** `THD_mask_clust`, `THD_mask_erodemany`, and `THD_mask_fillin_once`. |
| `NodeSet` constructors, set operations, masks, and validation | Canonical sorted surface-node set. | **Core** replacement for repeated `byte *` node-mask and integer-list operations in SUMA. |
| `Roi` / `RoiStroke` constructors, validation, and node-list methods | File-neutral drawn ROI with stroke semantics. | **Workflow:** SUMA drawn-ROI structures and `SUMA_NodesInROI`. |
| `Roi::{to_dataset}`, `rois_to_dataset`, `overlapping_nodes` | Convert one or more ROIs to label data. | **Program:** `ROI2dataset`, including node-list and overlap rules. |
| `roi_ops::{boundary_nodes, dilate, erode, dilate_by_distance, erode_by_distance}` | Ring- or distance-based ROI morphology. | **Program/workflow:** SUMA ROI grow/shrink operations and `ROIgrow`; distance variants use true Dijkstra distance. |
| `roi_ops::{connected_components, keep_largest_component, remove_small_components}` | Split or filter node regions. | **Workflow:** SUMA connected-region operations; the exact API is **Core**. |
| `roi_ops::{shortest_path, path_length, check_path, join_ends, fill_enclosed}` | ROI paths and fill. | **Workflow:** SUMA draw-ROI shortest path, “join ends,” and “fill area” actions. |
| `RoiCommand::{apply, append_path}`, `RoiEditor` edit/undo/redo methods | Reversible ROI editing. | **Workflow/core:** SUMA viewer action stack; command/inverse representation is Rust-side. |

## Signals, time series, and processing

| `afni-core` callable family | Purpose | AFNI/SUMA C equivalent |
|---|---|---|
| `legendre`, `legendre_basis`, `trigonometric_basis` | Polynomial and polynomial-plus-Fourier nuisance regressors. | **Direct:** `THD_build_polyref`, `THD_build_trigref`. |
| `Detrend::{apply, ...}` | Constant through cubic least-squares detrending. | **Direct:** `THD_const_detrend`, `THD_linear_detrend`, `THD_quadratic_detrend`, `THD_cubic_detrend`. |
| `detrend_l1`, `fit_l1_trend`, `L1DetrendReport` | Robust polynomial and nuisance-regressor detrending or fit-only operation, with coefficients and absolute residual error. | **Direct:** `THD_generic_detrend_L1` and its unconstrained `cl1_solve` path. |
| `despike9`, `despike9_rows`, `DespikeReport` | Nine-point local median/MAD despiking for a series or row collection. | **Direct:** `THD_despike9`, `THD_vectim_despike9`; dataset reconstruction is left to `processing`. |
| `correlation::{pearson, weighted_pearson, partial_pearson, covariance}` | Product-moment correlation and covariance. | **Direct:** `THD_pearson_corr[d][_wt]`, `THD_pearson_partial_corr[d]`, `THD_covariance`. |
| `correlation::{spearman, kendall_tau_b, quadrant, quantile, tictactoe}` | Rank and robust correlations with ties. | **Direct:** `THD_spearman_corr*`, `THD_ktaub_corr`, `THD_quadrant_corr`, `THD_quantile_corr`, `THD_tictactoe_corr`. The quantile count is explicit instead of process-global. |
| `correlation::{distance, DistanceMetric}` | L1 or L2 slice distance. | **Direct:** `THD_distance`. |
| `OrtProjector` constructors and projection methods | Remove arbitrary nuisance vectors. | **Workflow:** AFNI matrix pseudo-inverse/projection path used by bandpass and InstaCorr. Negligible directions are handled differently; see differences P-3. |
| `normalize_l2` | Normalize a vector and return its scale. | **Direct:** `THD_normalize`. |
| `power_spectrum` | Explicit-sided power spectrum. | **Workflow/core:** AFNI FFT utilities; the explicit normalization/sidedness API is Rust-side. |
| `BandSpec`, `band_plan`, `bandpass_remaining_dimension`, `bandpass_vectors` | Plan and apply AFNI-compatible FFT filtering with orts. | **Direct:** `THD_bandpass_OK`, `THD_bandpass_remain_dim`, `THD_bandpass_vectors`. |
| `slice_timing::{slice_time_correct_frames, slice_time_correct_dataset}` | Correct per-slice acquisition offsets with AFNI's detrend/interpolate/clip/restore workflow. | **Direct:** `THD_dataset_tshift` and all public `3dTshift` interpolation modes (`-Fourier`, `-linear`, `-cubic`, `-quintic`, `-heptic`, `-wsinc5`, and `-wsinc9`); reference time and ignored points are explicit. File timing metadata is handled by `afni_io::VolumeDataset::slice_time_correct`. |
| `instacorr::{prepare_rows, prepare_dataset}` | Detrend/filter/normalize every series. | **Direct workflow:** preprocessing portion of `thd_instacorr.c` and SUMA InstaCorr setup. |
| `PreparedSeries::{row_count, time_point_count}` | Stored series and time points per series after preparation. | **Workflow:** `THD_instacorr_prepare`. `Domain::sample_count` gives spatial extent. The old `PreparedSeries::sample_count` is deprecated. |
| `PreparedSeries` seed and correlation methods | Create voxel/ROI/external seeds and correlate all rows. | **Direct workflow:** SUMA InstaCorr seed averaging, normalization, `SUMA_Dot`, and statistic attachment. |
| `TimeSeriesView` / `TimeSeriesIter` iteration, lookup, copy, and work-buffer methods | Row-oriented view of column-major dataset data. | **Core.** Replaces repeated C loops over `DSET_BRICK_ARRAY` or SUMA columns. |
| `SampleMask` construction/query/composition/row mapping | Domain-checked sample masks. | **Core.** AFNI normally passes raw `byte *` masks and relies on caller-side grid checks. |
| `processing::{combine_columns, transform_time_series, summarize_time_series_with, summarize_time_series_dynamic_with, summarize_time_series, summarize_time_series_dynamic}` | Checked mask-aware voxel/node and time-series loops. | **Workflow/core:** common loops in AFNI command programs; no single C equivalent. |
| `reduction::{summarize_column, ColumnSummary}` and dataset convenience methods | Counts, extrema, means, and variances with row/sample locations. | **Workflow/core:** common AFNI brick-summary loops; explicit policies are Rust-side. |

## Expressions, affine transforms, graphs, and tracts

| `afni-core` callable family | Purpose | AFNI/SUMA C equivalent |
|---|---|---|
| `calc::Expr::{parse, variables, eval, eval_vars}` | Parse and evaluate AFNI scalar expressions. | **Direct/program:** `parser.f`, as exposed by `ccalc`, `1deval`, and `3dcalc`. Unsupported and added operations are listed in the differences log. |
| `AffineTransform::{new, from_aff12_row, apply_point, apply_vector, inverse, then, convert_coordinates}` | Validated affine math. | **Workflow:** `THD_read_dvecmat`, `MAT44_INV`, `MAT44_MUL`, and `cat_matvec`; file I/O is in `afni-io`. |
| `AffineTransformSeries` construction/application/composition methods | One spatial transform per volume. | **Workflow:** motion-transform arrays used by `3dvolreg`, `3dAllineate`, and `cat_matvec`. |
| `Graph` construction, edge-index/endpoints/value/matrix/range/threshold/strength methods | Validated full, triangular, or sparse network. | **Workflow/program:** FATCAT `Graph_Bucket` meaning used by `3dNetCorr`, `3dTrackID`, and `ConvertDset -graphize`. |
| `Tract`, `TractBundle`, `TractSet` construction and geometry/selection methods | Fiber length, tangents, bounds, flipping, and selection. | **Direct/workflow:** `TrackIO.c`, `Tract_Length`, and FATCAT/SUMA tract selection; several viewer conveniences are **Core** additions. |

## File-neutral data model and safety layer

These modules intentionally do not mirror AFNI C names. They are the stable
semantic substrate used by the parity ports above.

| `afni-core` callable family | Purpose | Closest C concept |
|---|---|---|
| `DomainId`, `SurfaceDomain`, `VolumeDomain`, `Domain` methods | Identify sample sets, perform checked indexing, affine conversion, crop/pad descriptions, and voxel volume. | `THD_3dim_dataset` geometry, SUMA surface node counts, `DSET_IDCODE_STR`; **Core** separates identity from storage. |
| `SampleMap` dense/indexed construction and row/sample lookup/expansion | Map stored rows to domain samples. | SUMA `INDEX_LIST` and dense dataset conventions. |
| `ColumnRange`, `ColumnData`, `DataColumn` construction, metadata, transforms, FDR helpers, and range reports | Typed column values plus semantic metadata. | SUMA dataset columns and AFNI sub-bricks; stale stored ranges are provenance only in Rust. |
| `Dataset` constructors, accessors, derivation, column transforms, densification, time-series and summary methods | Validated domain + row map + columns. | `THD_3dim_dataset` / `SUMA_DSET`, but deliberately file-neutral and immutable-by-transformation. |
| `DesignMatrix` and its regressor/censor/run/stimulus methods | Validated regression-design semantics. | `3dDeconvolve`/`3dREMLfit` design structures and `X.xmat.1D`; file syntax is in `afni-io::xmat`. |
| `numeric::{widen_to_f64, narrow_to_f32, checked_index, usize_to_u32, ensure_finite, NonFinitePolicy}` | Explicit numeric and nonfinite rules. | **Core.** Replaces unchecked casts, sentinels, and implicit NaN behavior in C. |
| `Error` constructors and `Result` | Structured failures. | AFNI C status/null/sentinel returns and `ERROR_exit`. |

## Maintenance rule

When a public callable is added or renamed, update its family here. When the
implementation deliberately follows a particular AFNI/SUMA symbol, name that
symbol in the callable's Rustdoc as well. Use **Program**, **Workflow**, or
**Core** when there is no honest one-to-one function mapping.

## Registration matching costs

`registration_cost::CostSpec::evaluate` ports `GA_scalar_costfun`,
`GA_pearson_local` and the histogram cost routines in `thd_correlate.c`.
`LocalBlocks::from_grid` ports `create_GA_BLOK_set`. All eleven advertised
3dAllineate costs and full aliases are supported. See
[REGISTRATION_COSTS.md](REGISTRATION_COSTS.md) for formulas, explicit setup
requirements, C conformance evidence, and intentional parser differences.
