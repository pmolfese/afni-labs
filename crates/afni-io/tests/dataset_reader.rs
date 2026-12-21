//! Same loop for HEAD/BRIK, NIfTI, NIML and GIfTI, checked against libmri.
mod common;
use afni_io::prelude::*;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("afni_reader_{}_{test}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn open(path: &Path, selector: &str) -> DatasetReader {
    DatasetReader::open_with_options(
        format!("{}{selector}", path.display()),
        DatasetReadOptions {
            node_count: Some(42),
        },
    )
    .unwrap()
}

#[test]
fn same_loop_and_output_across_domains() {
    let dir = Temp::new("roundtrip");
    for (file, nvals, nvox, first) in [
        ("volume/timeseries+orig.HEAD", 3, 120, -300.0),
        ("volume/stat.nii", 2, 120, 0.0),
        ("surface/dense_asc.niml.dset", 3, 42, 0.0),
        ("surface/dense_asc.gii.dset", 3, 42, 0.0),
        ("surface/sparse_asc.niml.dset", 2, 11, 0.0),
        ("surface/sparse_asc.gii.dset", 2, 11, 0.0),
    ] {
        let path = common::data(file);
        let source = open(&path, "").load().unwrap();
        assert_eq!((source.nvals(), source.nvox()), (nvals, nvox));
        assert_eq!(source.extract_float_brick(0).unwrap()[0], first);
        let mut reader = open(&path, "[$,0,$]");
        assert_eq!(reader.selected_indices(), [nvals - 1, 0, nvals - 1]);
        assert_eq!((reader.nvals(), reader.nvox()), (3, nvox));
        assert_eq!(reader.brick_label(0), source.brick_label(nvals - 1));
        assert!(reader.brick_label(3).is_none());
        assert!(reader.extract_float_brick(3).is_err());
        let values = reader.extract_float_brick(0).unwrap();
        if nvox == 42 {
            assert_eq!(values[0], 200.0);
        }
        let loaded = reader.load().unwrap();
        assert_eq!(loaded.extract_float_brick(0).unwrap(), values);
        assert!(loaded.extract_float_brick(3).is_err());
        let output = dir.0.join(path.file_name().unwrap());
        loaded.write(&output).unwrap();
        assert!(loaded.write(&output).is_err());
        let copy = open(&output, "").load().unwrap();
        for ds in [&loaded, &copy] {
            assert_eq!((ds.nvals(), ds.nvox()), (3, nvox));
            assert_eq!(ds.dataset().map(), source.dataset().map());
            for (iv, index) in [nvals - 1, 0, nvals - 1].into_iter().enumerate() {
                assert_eq!(ds.brick_label(iv), source.brick_label(index), "{file}");
                assert_eq!(ds.brick_stat_spec(iv), source.brick_stat_spec(index));
                assert_eq!(
                    ds.extract_float_brick(iv).unwrap(),
                    source.extract_float_brick(index).unwrap()
                );
            }
        }
    }
}

#[test]
fn curves_follow_selected_bricks_in_both_volume_formats() {
    let dir = Temp::new("curves");
    let afni = common::data("volume/fdr+orig.HEAD");
    let nii = dir.0.join("stats.nii");
    open(&afni, "").load().unwrap().write(&nii).unwrap();
    for path in [&afni, &nii] {
        let source = open(path, "").load().unwrap();
        let selected = open(path, "[1,0,1]").load().unwrap();
        for (iv, i) in [1, 0, 1].into_iter().enumerate() {
            let original = source.dataset().column_at(i).unwrap();
            let col = selected.dataset().column_at(iv).unwrap();
            assert!(original.fdr_curve().is_some() && original.mdf_curve().is_some());
            assert_eq!(col.fdr_curve(), original.fdr_curve());
            assert_eq!(col.mdf_curve(), original.mdf_curve());
            let q = col.q_for_threshold(2.5).unwrap().unwrap().get();
            assert!((q - [0.019897, 0.17759][i]).abs() < 1e-5);
        }
        let single = read_any(format!("{}[1]", path.display())).unwrap();
        let header = single.afni_header().unwrap().unwrap();
        assert!(header.fdr_curve(1).is_none() && header.mdf_curve(1).is_none());
    }
}

#[test]
fn surface_rules_and_errors() {
    let mesh = common::data("surface/ico_ascii.gii");
    assert!(DatasetReader::open(mesh)
        .unwrap_err()
        .to_string()
        .contains("geometry"));
    for ext in ["niml.dset", "gii.dset"] {
        let sparse = common::data(&format!("surface/sparse_asc.{ext}"));
        assert!(DatasetReader::open(&sparse)
            .unwrap_err()
            .to_string()
            .contains("node_count"));
        let dset = open(&sparse, "").load().unwrap();
        assert_eq!(dset.dataset().domain().sample_count(), 42);
        assert_eq!(dset.nvox(), 11);
        let file = common::data(&format!("surface/dense_asc.{ext}"));
        assert!(DatasetReader::open(format!("{}[3]", file.display())).is_err());
        assert_eq!(open(&file, "[numeric]").selected_indices(), [0]);
        assert!(dset.write(sparse.with_extension("nii")).is_err());
    }
}

#[test]
fn missing_curves_stay_missing_and_niml_keeps_column_identity() {
    let dir = Temp::new("incomplete");
    let mut source = Brik::read(common::data("volume/fdr+orig.HEAD")).unwrap();
    source.header.remove("FDRCURVE_000000");
    source.header.remove("MDFCURVE_000001");
    let path = dir.0.join("partial+orig.HEAD");
    source.write(&path).unwrap();
    let selected = open(&path, "[1,0,1]").load().unwrap();
    for (iv, col) in selected.dataset().columns().iter().enumerate() {
        assert_eq!(col.fdr_curve().is_some(), iv != 1);
        assert_eq!(col.mdf_curve().is_some(), iv == 1);
    }
    let niml = common::data("surface/fdr.niml.dset");
    let dset = DatasetReader::open(format!("{}[1,0,1]", niml.display()))
        .unwrap()
        .load()
        .unwrap();
    let out = dir.0.join("stats.niml.dset");
    dset.write(&out).unwrap();
    let copy = DatasetReader::open(out).unwrap().load().unwrap();
    for (iv, label) in ["F#1", "T#0", "F#1"].into_iter().enumerate() {
        assert_eq!(copy.brick_label(iv), Some(label));
        assert_eq!(
            copy.dataset().column_at(iv).unwrap().fdr_curve(),
            dset.dataset().column_at(iv).unwrap().fdr_curve()
        );
    }
}
