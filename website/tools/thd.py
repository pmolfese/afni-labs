"""Join AFNI source locations with reviewed mappings and current Rustdoc paths."""
import json
import runpy
import subprocess
import sys
from pathlib import Path

site = Path(__file__).resolve().parents[1]
core = site.parent / "crates/afni-core"
source = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else site.parent.parent.parent / "afni/src"
revision = subprocess.check_output(["git", "rev-parse", "--short", "HEAD"], cwd=source, text=True).strip()
audit = runpy.run_path(str(core / "tools/audit_thd_coverage.py"))
symbols = json.loads((site / "symbols.js").read_text().split("const symbols=")[1].rstrip(";\n"))
paths = {row[0]: row[2] for row in symbols}
aliases = {alias: row[0] for row in symbols for alias in row[1]}
# Family-level inventory labels are deliberately excluded. Only publish
# explicit symbol reviews, Rustdoc aliases and the scoped workflows below.
overrides = {
    "THD_dicom_real_xform": ("afni_io::head::Header::ijk_to_dicom_real", "Read the oblique-aware IJK to DICOM matrix. Rust returns None if the AFNI attribute is missing or too short."),
    "THD_dicom_card_xform": ("afni_io::head::Header::ijk_to_dicom_cardinal", "Reconstruct the cardinal transform from ORIENT_SPECIFIC, ORIGIN and DELTA. The fourth column holds the translation."),
    "THD_open_dataset": ("afni_io::dset::DatasetReader::open", "Open HEAD/BRIK, NIfTI, NIML or GIfTI data with an optional selector. Use open_with_options for sparse nodes."),
    "THD_open_one_dataset": ("afni_io::dset::DatasetReader::open", "Pass a single local file name. This reader also understands ordered selectors."),
    "THD_write_3dim_dataset": ("afni_io::dset::LoadedDataset::write", "Supply a new output path. Rust rejects overwrites and preserves the input format for surface data."),
    "THD_load_datablock": ("afni_io::dset::DatasetReader::load", "Consumes the reader. Volumes load on demand and node data is already decoded at open."),
    "THD_extract_series": ("afni_core::timeseries::TimeSeriesView::copy_series", "Copy a stored row over time. For all sub-bricks of a volume, including buckets, use VolumeReader::voxel_series."),
    "THD_extract_array": ("afni_core::timeseries::TimeSeriesView::copy_series_into", "Supply a reusable f64 buffer for a temporal row. Volume::voxel_series_into takes f32 across all sub-bricks."),
    "THD_extract_to_float": ("afni_io::volume::VolumeReader::frame", "C allocates one brick or all with iv = -1. Rust returns one scaled frame at a time. Use frame_into for a reusable buffer."),
    "THD_makemask": ("afni_io::volume::VolumeMask::from_nonzero", "Select finite nonzero voxels from one frame. For an inclusive range on unscaled float data, build a VolumeMask from a predicate as in lesson 7. Integer scaling rules differ."),
    "THD_countmask": ("afni_io::volume::VolumeMask::count", "Count selected voxels. The file-neutral SampleMask also has count()."),
    "THD_instacorr_getseed": ("afni_core::instacorr::PreparedSeries::correlate_rows", "C obtains a seed. Rust averages the chosen stored rows and returns correlations with that seed."),
    "THD_instacorr": ("afni_core::instacorr::PreparedSeries::correlate_row", "Prepare the dataset once, then correlate a stored seed row with all rows. time_point_count() is the temporal length."),
    "THD_bandpass_vectim": ("afni_core::signal::bandpass_vectors", "Pass series as rows. The C MRI_vectim wrapper has no direct Rust equivalent."),
    "THD_despike9_dataset": ("afni_core::signal::despike9_rows", "Work on rows, then rebuild the output dataset with processing helpers."),
    "THD_quantile_corr_setup": ("afni_core::correlation::quantile", "Supply the quantile count on each call."),
    "THD_stat_to_zscore": ("afni_core::special::normal_upper_quantile_ln", "Compute p with stats::p_value first. Convert to log upper-tail probability and account for test sidedness and sign."),
    "THD_mean_dataset": ("afni_core::processing::combine_columns", "C averages corresponding bricks across input datasets. In Rust align the grids and gather matching columns before combining them. A temporal mean answers a different question."),
    "THD_fdrcurve_zval": ("afni_core::fdr::q_value_for_threshold", "C returns z(q). Rust includes conversion to q. Use an absolute threshold on the stored curve."),
    "THD_fdrcurve_zqtot": ("afni_core::fdr::threshold_for_q", "The C argument is z(q). Pass a q-value to Rust."),
    "THD_spearman_corr": ("afni_core::correlation::spearman", "The C function changes its input arrays. Rust borrows both slices. THD_spearman_corr_nd preserves the C inputs."),
}
lessons = {
    1: "open_dataset open_one_dataset load_datablock",
    2: "extract_float_brick extract_to_float",
    3: "fdrcurve_zval",
    4: "extract_series extract_array",
    5: "pearson_corr spearman_corr spearman_corr_nd",
    6: "stat_to_pval pval_to_stat",
    7: "makemask countmask",
    8: "automask automask_set_clipfrac automask_set_gradualize cliplevel cliplevel_gradual",
    14: "dicom_real_xform dicom_card_xform compute_oblique_angle",
    9: "const_detrend linear_detrend quadratic_detrend cubic_detrend",
}
lesson_for = {"THD_" + name: i for i, names in lessons.items() for name in names.split()}
entries = []
for name, file, line, status, rust, basis, note in audit["inventory"](source):
    if not name.startswith("THD_"):
        continue
    target = ""
    kind = "Source"
    if name in overrides:
        target, note = overrides[name]
        kind = "Workflow"
    elif basis == "symbol-reviewed" or name in aliases:
        target = aliases.get(name, rust.replace("-", "_"))
        kind = {"partial": "Partial", "not-needed": "Option"}.get(status, "Mapped")
        if target not in paths:
            parent, member = target.rsplit("::", 1)
            assert parent in paths and member in paths[parent], target
            target, kind = parent, "Option"
            note = f"Use {member} on {parent.split('::')[-1]}. " + note
    if not target:
        note = ""
    elif target not in paths:
        raise ValueError(f"Stale target for {name}: {target}")
    entries.append([name, file, line, target, kind, note, lesson_for.get(name)])
assert set(overrides) | set(lesson_for) <= {r[0] for r in entries}
entries.sort(key=lambda r: (r[-1] or 99, r[0]))
print(len(entries), "THD names,", sum(bool(r[3]) for r in entries), "with reviewed Rust paths")
(site / "thd.js").write_text("// Generated by tools/thd.py\nconst thdRevision=" + json.dumps(revision)
                             + ";\nconst thd=" + json.dumps(entries, ensure_ascii=False) + ";\n")
