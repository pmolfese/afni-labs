#!/usr/bin/env python3
"""Build the coarse thd_* function inventory used by THD_LIBRARY_COVERAGE.md.

This intentionally uses the system ctags rather than trying to parse C with a
regular expression.  Status is assigned conservatively: exact symbol overrides
win, then a source-file responsibility can mark a workflow as partially
covered or intentionally outside the Rust crates, and everything else is a
missing candidate requiring human review.
"""

from __future__ import annotations

import csv
import re
import subprocess
import sys
from pathlib import Path


FILE_AREAS: dict[str, tuple[str, str, str]] = {}


def area(files: str, status: str, rust: str, note: str) -> None:
    for filename in files.split():
        FILE_AREAS[filename] = (status, rust, note)


area(
    """thd_atr.c thd_auxdata.c thd_dsetatr.c thd_dsetdblk.c thd_initdblk.c
    thd_nimlatr.c thd_writeatr.c""",
    "partial",
    "afni-io::head, afni-io::stat, afni-io::labels",
    "HEAD attributes and common metadata are covered; session/UI and some mutation helpers are not.",
)
area(
    """thd_opendset.c thd_loaddblk.c thd_writedblk.c thd_writedset.c
    thd_dsetto3D.c thd_3Ddset.c thd_manydset.c thd_fetchdset.c
    thd_purgedblk.c""",
    "partial",
    "afni-io::volume, afni-io::brik, afni-io::adapt",
    "The safe read/write/frame workflow is covered; mutable cache/session/global-policy APIs are not mirrored.",
)
area(
    "thd_niftiread.c thd_niftiwrite.c",
    "covered",
    "afni-io::nifti, afni-io::volume",
    "NIfTI-1/2 read/write, scaling, affines, and AFNI extensions are implemented natively.",
)
area(
    "thd_niml.c thd_gifti.c thd_base64.c thd_serialate.c",
    "covered",
    "afni-io::niml, afni-io::dset, afni-io::gifti, afni-io::array",
    "The file/element workflow is covered; private C allocation and global-option helpers have no direct Rust API.",
)
area(
    "thd_compress.c thd_compress.h",
    "covered",
    "afni-io internal compression",
    "gzip/zlib behavior is implemented with flate2; AFNI's external compressor process selection is intentionally absent.",
)
area(
    "thd_1Ddset.c thd_1Dtodset.c thd_dsetto1D.c thd_get1D.c thd_read_vecmat.c thd_Xdataset.c",
    "partial",
    "afni-io::onedee, afni-io::aff12, afni-io::xmat, afni-io::adapt",
    "Plain .1D, aff12, and X-matrix semantics are covered; FD_brick and mutable dataset insertion APIs are not.",
)
area(
    "thd_coords.c thd_matdaxes.c thd_editdaxes.c thd_getorient.c thd_mismatch.c",
    "partial",
    "afni-io::geometry, afni-io::head, afni-io::volume; afni-core::domain",
    "Core affine/orientation/index conversion and grid comparison are covered; refit/reporting helpers are only partial.",
)
area(
    "thd_statpval.c thd_StatsPDL.c thd_StatsPDL.h",
    "partial",
    "afni-core::stat, afni-core::stats, afni-core::special",
    "All statistic distributions and forward/inverse probabilities are covered; dataset-volume threshold wrappers are not.",
)
area(
    "thd_fdrcurve.c",
    "covered",
    "afni-core::fdr, afni-core::curve",
    "Stored-curve lookup and AFNI-compatible curve construction are covered.",
)
area(
    "thd_bandpass.c thd_detrend.c thd_instacorr.c",
    "partial",
    "afni-core::signal, afni-core::instacorr",
    "Least-squares and robust L1 detrending, trig/poly bases, despike9, bandpass, and InstaCorr are covered; some dataset wrappers are not.",
)
area(
    "thd_correlate.c thd_incorrelate.c thd_Tcorr1D.c thd_bstrap_corr.c thd_ballcorr.c",
    "partial",
    "afni-core::correlation, afni-core::instacorr",
    "Standalone correlation/distance primitives and the eleven 3dAllineate costs (registration_cost) are covered; INCOR/3dQwarp, bootstrap, and ball-correlation families remain separate gaps. See REGISTRATION_COSTS.md for scope.",
)
area(
    "thd_bstats.c thd_mean_dset.c thd_countb.c thd_remove_allzero.c",
    "partial",
    "afni-core::reduction, afni-core::processing",
    "General summaries and means are covered; AFNI dataset mutation/cached-statistics helpers are not.",
)
area(
    "thd_dset_nbhd.c thd_zeropad.c thd_tmask.c",
    "partial",
    "afni-core::volume_cluster, afni-core::domain, afni-core::mask; afni-io::volume",
    "NN neighborhoods, grid pad descriptions, and masks exist; generic neighborhood extraction and data-moving pad/mask functions are incomplete.",
)
area(
    "thd_idcode.c thd_initprefix.c thd_newprefix.c",
    "partial",
    "afni-io::brik, afni-core::domain",
    "AFNI-style IDs and path resolution exist; C-compatible global generators/prefix mutation are not public APIs.",
)
area(
    "thd_checkidc.c thd_initdkptr.c thd_dumdset.c",
    "partial",
    "afni-io::brik, afni-io::adapt",
    "Dataset identity, data-pointer initialization, and empty-dataset construction are represented without AFNI's mutable pointer model.",
)
area(
    "thd_dset_to_vectim.c thd_dsetrow.c",
    "partial",
    "afni-core::timeseries, afni-core::processing; afni-io::volume",
    "Row/time-series access exists; AFNI's mutable MRI_vectim cache and dataset-row wrappers are not mirrored.",
)
area(
    "thd_info.c thd_floatscan.c",
    "partial",
    "afni-io::volume, afni-core::reduction, afni-core::numeric",
    "Shape, extrema, and explicit nonfinite handling exist; formatted dataset reports and AFNI's zero-substitution scan are not reproduced.",
)

area(
    """thd_analyzeread.c thd_ctfread.c thd_mpegread.c thd_openimage.c
    thd_fdbrick.c thd_fdto1D.c thd_fdto2D.c""",
    "legacy/unsupported",
    "none",
    "Legacy Analyze/CTF/MPEG or AFNI display-brick I/O is not a current afni-io target.",
)
area(
    """thd_http.c thd_iochan.c thd_iochan.h thd_logafni.c thd_selenium.c
    thd_trusthost.c thd_vcheck.c thd_getpathprogs.c thd_initalldir.c
    thd_forcemalloc.c thd_delete.c thd_filestuff.c thd_initsess.c
    thd_dsetinsess.c thd_dsetinslist.c thd_notes.c""",
    "out-of-scope",
    "none",
    "Networking, browser control, installation discovery, process/global state, sessions, and destructive filesystem operations are outside the low-level crates.",
)
area(
    "thd_table.c thd_intlist.c thd_sarr.c thd_strfunc.c thd_linecount.c thd_store_index.c",
    "not-needed",
    "Rust standard collections and strings",
    "C allocation/container/string support does not need a crate-level compatibility API.",
)
area(
    "thd_md5.c",
    "missing-support",
    "none",
    "MD5 support is absent; add only if an AFNI format or compatibility workflow requires it.",
)

area(
    """thd_atlas.c thd_atlas.h thd_ttatlas_query.c thd_ttatlas_query.h
    thd_ttatlas_CA_EZ.c thd_ttatlas_CA_EZ.h thd_ttatlas_CA_EZ-ref.h""",
    "missing-domain",
    "none",
    "Atlas discovery, lookup, querying, labels, and resource management have not been modelled.",
)
area(
    "thd_automask.c thd_cliplevel.c",
    "partial",
    "afni-core::automask",
    "Clip estimation and the complete 2D/3D automask paths are covered; unrelated bbox, depth, and general mask operations remain unported.",
)
area(
    """thd_brainormalize.c thd_brainormalize.h thd_makemask.c""",
    "missing-domain",
    "none",
    "Brain normalization and general dataset-to-mask expression workflows are not implemented.",
)
area(
    """thd_warps.c thd_warp_tables.c thd_vecwarp.c thd_rot3d.c
    thd_rot3d_2byte.c thd_rot3d_byte.c thd_rotangles.c thd_shear3d.c
    thd_shear3d.h thd_shearwarp.c
    thd_autonudge.c thd_reconpar.c""",
    "missing-domain",
    "afni-core::affine only covers transform math",
    "Resampling, interpolation, nonlinear/legacy warps, and spatial image shifting are not implemented.",
)
area(
    "thd_shift2.c",
    "partial",
    "afni-core::slice_timing",
    "Every interpolation mode exposed by 3dTshift is covered; only AFNI's experimental nearest-neighbor and two-step kernels lack public Rust equivalents.",
)
area(
    "thd_tshift.c",
    "covered",
    "afni-core::slice_timing; afni-io::adapt::VolumeDataset::slice_time_correct",
    "The default THD_dataset_tshift workflow and timing-metadata update are implemented and live-tested against 3dTshift.",
)
area(
    """thd_despike_L1.c thd_edge_dog.c thd_edge_dog.h thd_median.c
    thd_winsor.c thd_svdblur.c thd_zfillin.c thd_rowfillin.c
    thd_zblock.c thd_outlier_count.c thd_entropy16.c thd_ljungbox.c
    thd_phasefft.c thd_phasefft.h thd_dset_to_grayplot.c""",
    "missing-domain",
    "none",
    "Image/time-series cleanup, filtering, QC, and diagnostic algorithms are unported.",
)
area(
    """thd_fitter.c thd_lasso.c thd_ttest.c thd_makefim.c thd_makefith.c
    thd_makefbuc.c thd_avts.c""",
    "missing-domain",
    "afni-core::design is metadata only",
    "Model fitting, tests, lasso, and dataset-level statistical estimation are unported.",
)
area(
    """thd_center.c thd_conformist.c thd_depth.c thd_depth.h
    thd_depth_map_edt.c thd_depth_map_edt.h thd_mnicoords.c
    thd_mattor.c thd_mastery.c thd_satcheck.c thd_timeof.c""",
    "missing-domain",
    "none",
    "Spatial morphology, distance transforms, coordinate helpers, and assorted volume algorithms remain candidates for review.",
)
area(
    "thd_opentcat.c thd_get_tcsv.c",
    "missing-domain",
    "afni-core::timeseries and afni-io::volume are building blocks",
    "Virtual time concatenation and AFNI's timing-CSV ingestion are not implemented.",
)
area(
    "thd_orient.c",
    "legacy/unsupported",
    "afni-io::geometry covers orientation semantics",
    "Standalone legacy orientation utility, not a library responsibility.",
)


EXACT: dict[str, tuple[str, str, str]] = {
    "THD_stat_to_pval": ("covered", "afni-core::stats::p_value", "Explicit Tail replaces AFNI's implied-tail callers."),
    "THD_pval_to_stat": ("covered", "afni-core::stats::critical_value", "Also available in log-p form."),
    "THD_stat_is_2sided": ("covered", "afni-core::fdr::afni_tail", "Used only when AFNI-compatible implicit-tail behavior is requested."),
    "THD_stat_to_zscore": ("partial", "afni-core::stats + afni-core::special", "Composable from p_value and normal quantile; no single wrapper."),
    "THD_volume_pval_to_thresh": ("covered", "afni-core::column::DataColumn::statistic_threshold", "Column metadata replaces the dataset/index pair; tail is explicit."),
    "THD_volume_thresh_to_pval": ("covered", "afni-core::column::DataColumn::statistic_p_value", "Column metadata replaces the dataset/index pair; tail is explicit."),
    "THD_fdrcurve_zval": ("covered", "afni-core::fdr::q_value_for_threshold", "Direct stored-curve equivalent."),
    "THD_fdrcurve_zqtot": ("covered", "afni-core::fdr::threshold_for_q", "Direct stored-curve inverse."),
    "THD_mdfcurve_mval": ("covered", "afni-core::fdr::missed_detection_fraction", "Direct stored-curve equivalent."),
    "THD_create_one_fdrcurve": ("covered", "afni-core::fdr::fdr_curves", "Builds AFNI-compatible FDR/MDF curves."),
    "THD_create_all_fdrcurves": ("partial", "afni-core::fdr::fdr_curves", "Call once per column; no mutable dataset-wide wrapper."),
    "THD_bandpass_OK": ("covered", "afni-core::signal::band_plan", "Validation occurs while constructing the plan."),
    "THD_bandpass_remain_dim": ("covered", "afni-core::signal::bandpass_remaining_dimension", "Direct equivalent."),
    "THD_bandpass_vectors": ("covered", "afni-core::signal::bandpass_vectors", "Parity-tested direct port."),
    "THD_bandpass_vectim": ("partial", "afni-core::signal + processing", "Core operation exists; AFNI's vectim wrapper does not."),
    "THD_bandpass_set_nfft": ("not-needed", "afni-core::signal::band_plan", "Rust has no mutable global FFT-length override."),
    "THD_despike9": ("covered", "afni-core::signal::despike9", "Direct file-neutral equivalent; computes in f64."),
    "THD_despike9_dataset": ("partial", "afni-core::signal::despike9_rows + processing", "Row operation exists; callers construct a derived dataset through the generic processing API."),
    "THD_vectim_despike9": ("covered", "afni-core::signal::despike9_rows", "Direct row-oriented equivalent without MRI_vectim."),
    "THD_build_polyref": ("covered", "afni-core::signal::legendre_basis", "Direct polynomial-basis equivalent."),
    "THD_const_detrend": ("covered", "afni-core::signal::Detrend::Mean", "Direct behavior."),
    "THD_linear_detrend": ("covered", "afni-core::signal::Detrend::Linear", "Direct behavior."),
    "THD_quadratic_detrend": ("covered", "afni-core::signal::Detrend::Quadratic", "Direct behavior."),
    "THD_normalize": ("covered", "afni-core::signal::normalize_l2", "Direct threshold and scaling behavior."),
    "THD_build_trigref": ("covered", "afni-core::signal::trigonometric_basis", "Same polynomial-plus-sine/cosine row layout."),
    "THD_cubic_detrend": ("covered", "afni-core::signal::Detrend::Cubic", "Equivalent least-squares polynomial projection in f64."),
    "THD_generic_detrend_L1": ("covered", "afni-core::signal::detrend_l1", "Direct f32 Barrodale-Roberts simplex port with polynomial and extra-ort support."),
    "THD_instacorr_prepare": ("covered", "afni-core::instacorr::prepare_dataset", "File-neutral equivalent."),
    "THD_instacorr_getseed": ("covered", "afni-core::instacorr::PreparedSeries::correlate_rows", "ROI seed construction is part of correlation."),
    "THD_instacorr": ("covered", "afni-core::instacorr::PreparedSeries", "File-neutral InstaCorr workflow."),
    "THD_compute_oblique_angle": ("covered", "afni-io::geometry::oblique_angle", "Direct equivalent."),
    "THD_daxes_to_mat44": ("covered", "afni-io::head::Header::ijk_to_dicom_cardinal", "Direct cardinal-grid equivalent."),
    "THD_set_daxes_to_dicomm": ("covered", "afni-io::head::Header::ijk_to_dicom_cardinal", "Represented by construction rather than mutation."),
    "THD_open_nifti": ("covered", "afni-io::nifti::NiftiReader::open", "Native Rust reader."),
    "THD_load_nifti": ("covered", "afni-io::nifti::Nifti::read", "Native Rust eager reader."),
    "THD_write_nifti": ("covered", "afni-io::nifti::Nifti::write_with_options", "Native Rust writer."),
    "nifti_set_afni_extension": ("covered", "afni-io::nifti::Nifti::set_afni_header", "AFNI ecode-4 extension."),
    "THD_open_niml": ("covered", "afni-io::dset::NimlDataset::read", "High-level surface dataset path."),
    "THD_load_niml": ("covered", "afni-io::dset::NimlDataset::read", "Rust read is eager."),
    "THD_write_niml": ("covered", "afni-io::dset::NimlDataset::write", "ASCII path; binary writer also exists."),
    "NI_read_gifti": ("covered", "afni-io::gifti::Gifti::read", "Native Rust reader."),
    "NI_write_gifti": ("covered", "afni-io::gifti::Gifti::write", "Native Rust writer."),
    "THD_extract_float_brick": ("covered", "afni-io::brik::SubBrick::to_f32", "Scaled scalar values; documented RGB/nonfinite differences."),
    "THD_extract_to_float": ("covered", "afni-io::brik::SubBrick::copy_scaled_into", "Caller-owned output buffer."),
    "THD_open_1D": ("covered", "afni-io::onedee::OneD::read", "Plain .1D table."),
    "THD_load_1D": ("covered", "afni-io::onedee::OneD::read", "Rust read is eager."),
    "THD_write_1D": ("covered", "afni-io::onedee::OneD::write", "Plain .1D table."),
    "THD_pearson_corr": ("covered", "afni-core::correlation::pearson", "Standalone checked f64 slice API."),
    "THD_pearson_corrd": ("covered", "afni-core::correlation::pearson", "Standalone checked f64 slice API."),
    "THD_pearson_partial_corr": ("covered", "afni-core::correlation::partial_pearson", "Standalone checked slice API."),
    "THD_pearson_partial_corrd": ("covered", "afni-core::correlation::partial_pearson", "Standalone checked f64 slice API."),
    "THD_covariance": ("covered", "afni-core::correlation::covariance", "Sample covariance with n-1 denominator."),
    "THD_pearson_corr_wt": ("covered", "afni-core::correlation::weighted_pearson", "Requires finite nonnegative weights."),
    "THD_pearson_corrd_wt": ("covered", "afni-core::correlation::weighted_pearson", "Requires finite nonnegative weights."),
    "THD_spearman_corr": ("covered", "afni-core::correlation::spearman", "Nondestructive average-rank implementation."),
    "THD_spearman_corr_nd": ("covered", "afni-core::correlation::spearman", "Nondestructive average-rank implementation."),
    "THD_spearman_corr_dble": ("covered", "afni-core::correlation::spearman", "Native f64 rather than conversion through f32."),
    "THD_ktaub_corr": ("covered", "afni-core::correlation::kendall_tau_b", "Same tau-b statistic; direct O(n^2) pair counter."),
    "THD_quadrant_corr": ("covered", "afni-core::correlation::quadrant", "Nondestructive average-rank implementation."),
    "THD_quantile_corr_setup": ("not-needed", "afni-core::correlation::quantile parameter", "Explicit quantile count replaces mutable process-global setup."),
    "THD_quantile_corr": ("covered", "afni-core::correlation::quantile", "Quantile count is an explicit argument."),
    "THD_tictactoe_corr": ("covered", "afni-core::correlation::tictactoe", "Nondestructive three-level rank implementation."),
    "THD_distance": ("covered", "afni-core::correlation::distance", "L1 and L2 selectors are explicit enum variants."),
    "THD_mean_dataset": ("partial", "afni-core::processing/reduction", "Composable by column or time series; no identical dataset wrapper."),
    "THD_dataset_mismatch": ("partial", "afni-io::volume::GridSpec::compatibility", "Grid/affine checks are covered; broader AFNI mismatch flags are not."),
    "THD_zeropad": ("partial", "afni-core::domain::VolumeDomain::pad", "Grid description is covered; voxel movement/output construction is separate."),
    "SHIFT_set_method": ("not-needed", "afni-core::slice_timing::SliceTimeInterpolation", "An explicit per-call enum replaces AFNI's mutable process-global method selector."),
    "SHIFT_get_method": ("not-needed", "afni-core::slice_timing::SliceTimeInterpolation", "An explicit per-call enum replaces AFNI's mutable process-global method selector."),
    "SHIFT_two_rows": ("covered", "afni-core::slice_timing", "Equivalent per-series dispatch is internal to the slice-time workflow; Rust processes each row independently."),
    "fft_shift2": ("covered", "afni-core::signal::fourier_shift_zero_padded", "Zero-padded Fourier shift, exercised through slice-time correction."),
    "wsinc5_shift": ("covered", "afni-core::slice_timing::SliceTimeInterpolation::WeightedSinc5", "AFNI-compatible ten-point tapered-sinc kernel with zero-filled boundaries."),
    "wsinc5_shift2": ("covered", "afni-core::slice_timing::SliceTimeInterpolation::WeightedSinc5", "Two rows are represented by two independent Rust calls."),
    "wsinc9_shift": ("covered", "afni-core::slice_timing::SliceTimeInterpolation::WeightedSinc9", "AFNI-compatible eighteen-point tapered-sinc kernel with zero-filled boundaries."),
    "wsinc9_shift2": ("covered", "afni-core::slice_timing::SliceTimeInterpolation::WeightedSinc9", "Two rows are represented by two independent Rust calls."),
    "hept_shift": ("covered", "afni-core::slice_timing::SliceTimeInterpolation::Heptic", "Equivalent eight-point Lagrange interpolation."),
    "hept_shift2": ("covered", "afni-core::slice_timing::SliceTimeInterpolation::Heptic", "Two rows are represented by two independent Rust calls."),
    "quint_shift": ("covered", "afni-core::slice_timing::SliceTimeInterpolation::Quintic", "Equivalent six-point Lagrange interpolation."),
    "quint_shift2": ("covered", "afni-core::slice_timing::SliceTimeInterpolation::Quintic", "Two rows are represented by two independent Rust calls."),
    "cub_shift": ("covered", "afni-core::slice_timing::SliceTimeInterpolation::Cubic", "Equivalent four-point Lagrange interpolation."),
    "cub_shift2": ("covered", "afni-core::slice_timing::SliceTimeInterpolation::Cubic", "Two rows are represented by two independent Rust calls."),
    "lin_shift": ("covered", "afni-core::slice_timing::SliceTimeInterpolation::Linear", "Equivalent two-point linear interpolation."),
    "lin_shift2": ("covered", "afni-core::slice_timing::SliceTimeInterpolation::Linear", "Two rows are represented by two independent Rust calls."),
    "THD_dataset_tshift": ("covered", "afni-core::slice_timing::slice_time_correct_dataset", "All public 3dTshift interpolation modes, with an afni-io metadata adapter; live-tested against AFNI."),
    "THD_automask": ("covered", "afni-core::automask::automask_frames", "File-neutral equivalent with explicit frame-combination and option values."),
    "mri_automask_imarr": ("covered", "afni-core::automask::automask_frames", "Frame slices replace MRI_IMARR; both AFNI averaging modes are explicit."),
    "mri_automask_image": ("covered", "afni-core::automask::automask_3d", "Direct 3D pipeline, mask-conformance tested against live AFNI."),
    "mri_automask_image2D": ("covered", "afni-core::automask::automask_2d", "Direct 2D pipeline, mask-conformance tested against live AFNI."),
    "THD_cliplevel": ("covered", "afni-core::automask::clip_level", "Direct floating-point histogram algorithm."),
    "THD_cliplevel_abs": ("covered", "afni-core::automask::clip_level", "Call clip_level on absolute values, as automask frame combination does."),
    "THD_cliplevel_gradual": ("partial", "afni-core::automask::automask_3d", "The gradual octant threshold is implemented as part of automasking, not exposed separately."),
    "THD_mask_clust": ("covered", "afni-core::automask::keep_largest_component_6", "Retains the largest face-connected component."),
    "THD_mask_erodemany": ("covered", "afni-core::automask::peel_and_restore", "Peels weak boundary layers and conditionally restores them."),
    "THD_mask_fillin_once": ("covered", "afni-core::automask::fill_axis_gaps_once", "Fills one-voxel gaps bracketed along a cardinal axis."),
    "THD_mask_clust2D": ("covered", "afni-core::automask::automask_2d", "The 2D component filtering is implemented inside the exact 2D pipeline."),
    "THD_mask_erodemany2D": ("covered", "afni-core::automask::automask_2d", "The AFNI 2D peel operation is implemented inside the exact 2D pipeline."),
    "THD_automask_extclip": ("not-needed", "afni-core::automask::AutomaskOptions::exterior_clip", "An explicit option replaces mutable process-global state."),
    "THD_automask_set_clipfrac": ("not-needed", "afni-core::automask::AutomaskOptions::clip_fraction", "An explicit option replaces mutable process-global state."),
    "THD_automask_set_peelcounts": ("not-needed", "afni-core::automask::AutomaskOptions", "Explicit peel_count and peel_threshold fields replace mutable process-global state."),
    "THD_automask_set_gradualize": ("not-needed", "afni-core::automask::AutomaskOptions::gradual", "An explicit option replaces mutable process-global state."),
    "THD_automask_set_cheapo": ("not-needed", "afni-core::automask::AutomaskOptions::cheap", "An explicit option replaces mutable process-global state."),
    "THD_automask_set_onlypos": ("not-needed", "afni-core::automask::FrameCombination::MeanPositive", "An explicit enum replaces mutable process-global state."),
}


def inventory(source: Path) -> list[tuple[str, str, int, str, str, str, str]]:
    files = sorted(source.glob("thd_*.c")) + sorted(source.glob("thd_*.h"))
    command = ["ctags", "-x", *[path.name for path in files]]
    result = subprocess.run(command, cwd=source, text=True, capture_output=True, check=False)
    if result.returncode:
        raise SystemExit(result.stderr or f"ctags failed with {result.returncode}")

    row_re = re.compile(r"^(\S+)\s+(\d+)\s+(\S+)\s+(.*)$")
    rows = []
    seen = set()
    for raw in result.stdout.splitlines():
        match = row_re.match(raw)
        if not match:
            continue
        symbol, line_text, filename, declaration = match.groups()
        if "(" not in declaration or "#" in declaration or re.search(r"\bstatic\b", declaration):
            continue
        if symbol in seen:
            continue
        seen.add(symbol)
        if symbol in EXACT:
            status, rust, note = EXACT[symbol]
            basis = "symbol-reviewed"
        else:
            status, rust, note = FILE_AREAS.get(
                filename,
                ("missing-candidate", "none", "No Rust counterpart identified in the first-pass source-file audit."),
            )
            basis = "source-family"
        rows.append((symbol, filename, int(line_text), status, rust, basis, note))
    return sorted(rows, key=lambda row: (row[1], row[2], row[0]))


def main() -> None:
    if len(sys.argv) not in (2, 3):
        raise SystemExit("usage: audit_thd_coverage.py AFNI_SOURCE_DIR [OUTPUT.tsv]")
    source = Path(sys.argv[1]).resolve()
    output = Path(sys.argv[2]) if len(sys.argv) == 3 else Path("docs/THD_FUNCTION_INVENTORY.tsv")
    rows = inventory(source)
    output.parent.mkdir(parents=True, exist_ok=True)
    with output.open("w", newline="", encoding="utf-8") as stream:
        writer = csv.writer(stream, delimiter="\t", lineterminator="\n")
        writer.writerow(("symbol", "source", "line", "status", "rust_area", "basis", "note"))
        writer.writerows(rows)
    print(f"wrote {len(rows)} functions to {output}")


if __name__ == "__main__":
    main()
