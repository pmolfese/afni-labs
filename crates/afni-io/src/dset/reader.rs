//! AFNI's common dataset operations for volume and surface data.

use std::path::Path;

use afni_core::column::ColumnData;
use afni_core::dataset::Dataset;
use afni_core::numeric::narrow_to_f32;

use crate::adapt::{VolumeDataset, VolumeWriteOptions};
use crate::error::{Error, Result};
use crate::selector::DatasetSpec;
use crate::stat::StatSpec;
use crate::surface_dataset::{SurfaceDatasetReadOptions, SurfaceDatasetReader};
use crate::volume::VolumeReader;

/// Settings for opening a dataset.
#[derive(Debug, Clone, Copy, Default)]
pub struct DatasetReadOptions {
    /// Full surface size, including nodes with no stored row. Required for sparse
    /// node lists. Ignored for volumes.
    pub node_count: Option<usize>,
}

/// One entry point for AFNI and NIfTI volumes and NIML and GIfTI node data.
///
/// Opening resolves a terminal AFNI selector. Volume values are loaded on
/// demand. Surface documents are decoded eagerly. For a surface mesh without
/// data, use [`read_surface`](crate::surface_io::read_surface).
///
/// ```
/// use afni_io::prelude::*;
/// # fn main() -> Result<()> {
/// let reader = DatasetReader::open("tests/data/surface/dense_asc.niml.dset[2,0]")?;
/// assert_eq!(reader.nvals(), 2);
/// let dset = reader.load()?;
/// assert_eq!(dset.nvox(), 42);
/// assert_eq!(dset.extract_float_brick(0)?[0], 200.0);
/// # Ok(()) }
/// ```
#[derive(Debug)]
pub struct DatasetReader(Source);

#[derive(Debug)]
enum Source {
    Volume(Box<VolumeReader>),
    Surface(Box<SurfaceDatasetReader>, Vec<usize>),
}

impl DatasetReader {
    /// Open a local dataset name, including an optional sub-brick selector.
    /// This covers the volume and node dataset subset of `THD_open_dataset`.
    #[doc(alias = "THD_open_dataset")]
    pub fn open(name: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_options(name, DatasetReadOptions::default())
    }

    /// Open with a known surface node count for sparse datasets.
    pub fn open_with_options(name: impl AsRef<Path>, options: DatasetReadOptions) -> Result<Self> {
        let spec = DatasetSpec::from_path(name)?;
        let path = spec.path();
        let name = path.to_string_lossy().to_ascii_lowercase();
        let suffix = name.strip_suffix(".gz").unwrap_or(&name);
        if [".niml", ".niml.dset", ".gii", ".gii.dset"]
            .iter()
            .any(|s| suffix.ends_with(s))
        {
            let mut surface = SurfaceDatasetReader::open_with_options(
                path,
                SurfaceDatasetReadOptions {
                    node_count: options.node_count,
                    ..Default::default()
                },
            )?;
            let columns = surface.dataset().columns();
            let indices = if let Some(selector) = spec.selector() {
                let labels: Vec<_> = columns.iter().map(|c| c.label().to_owned()).collect();
                let indices = selector.resolve(labels.len(), &labels)?;
                surface.select_columns(&indices)?;
                indices
            } else {
                (0..columns.len()).collect()
            };
            Ok(Self(Source::Surface(Box::new(surface), indices)))
        } else {
            Ok(Self(Source::Volume(Box::new(VolumeReader::open_spec(
                spec,
            )?))))
        }
    }

    /// Source sub-brick numbers in logical order, including duplicates.
    pub fn selected_indices(&self) -> &[usize] {
        match &self.0 {
            Source::Volume(v) => v.selected_indices(),
            Source::Surface(_, indices) => indices,
        }
    }

    /// Selected sub-bricks, including non-temporal bucket entries.
    #[doc(alias = "DSET_NVALS")]
    pub fn nvals(&self) -> usize {
        self.selected_indices().len()
    }

    /// Stored values per sub-brick. For a sparse surface this counts stored
    /// rows, not all nodes in the parent mesh.
    #[doc(alias = "DSET_NVOX")]
    pub fn nvox(&self) -> usize {
        match &self.0 {
            Source::Volume(v) => v.voxels(),
            Source::Surface(s, _) => s.dataset().row_count(),
        }
    }

    /// Label of a selected sub-brick, or None if the index is out of range.
    #[doc(alias = "DSET_BRICK_LABEL")]
    pub fn brick_label(&self, iv: usize) -> Option<&str> {
        match &self.0 {
            Source::Volume(v) => v.labels().get(iv).map(String::as_str),
            Source::Surface(s, _) => s.dataset().columns().get(iv).map(|c| c.label()),
        }
    }

    /// Extract a scaled scalar sub-brick without loading the other volume frames.
    pub fn extract_float_brick(&mut self, iv: usize) -> Result<Vec<f32>> {
        match &mut self.0 {
            Source::Volume(v) => v.frame(iv),
            Source::Surface(s, _) => float_brick(s.dataset(), iv),
        }
    }

    /// Make all selected values available and retain source metadata for output.
    #[doc(alias = "DSET_load")]
    #[doc(alias = "THD_load_datablock")]
    pub fn load(self) -> Result<LoadedDataset> {
        Ok(match self.0 {
            Source::Volume(v) => LoadedDataset::Volume(Box::new(v.into_dataset()?)),
            Source::Surface(s, _) => LoadedDataset::Surface(s),
        })
    }
}

/// Selected values with their format-specific metadata. Use [`Self::dataset`]
/// for common algorithms or match the variants for specialized operations.
#[derive(Debug)]
#[doc(alias = "THD_3dim_dataset")]
pub enum LoadedDataset {
    /// A fully loaded volume with AFNI or NIfTI metadata.
    Volume(Box<VolumeDataset>),
    /// A decoded node dataset with its NIML extras or GIfTI arrays.
    Surface(Box<SurfaceDatasetReader>),
}

impl LoadedDataset {
    /// Borrow the shared, file-neutral data model.
    pub fn dataset(&self) -> &Dataset {
        match self {
            Self::Volume(v) => v.dataset(),
            Self::Surface(s) => s.dataset(),
        }
    }

    /// Consume the loaded dataset, discarding file-specific metadata.
    pub fn into_dataset(self) -> Dataset {
        match self {
            Self::Volume(v) => v.dataset,
            Self::Surface(s) => s.into_dataset(),
        }
    }

    /// Number of selected columns.
    #[doc(alias = "DSET_NVALS")]
    pub fn nvals(&self) -> usize {
        self.dataset().columns().len()
    }

    /// Number of stored rows per brick, including only stored nodes on a sparse surface.
    #[doc(alias = "DSET_NVOX")]
    pub fn nvox(&self) -> usize {
        self.dataset().row_count()
    }

    /// Label of logical brick `iv`, or None for an out-of-range index.
    #[doc(alias = "DSET_BRICK_LABEL")]
    pub fn brick_label(&self, iv: usize) -> Option<&str> {
        self.dataset().columns().get(iv).map(|c| c.label())
    }

    /// Statistic type and parameters, or None for an untyped or absent brick.
    #[doc(alias = "DSET_BRICK_STATCODE")]
    #[doc(alias = "DSET_BRICK_STATAUX")]
    pub fn brick_stat_spec(&self, iv: usize) -> Option<&StatSpec> {
        self.dataset().columns().get(iv)?.stat()
    }

    /// Copy scaled numeric values in stored row order. Unlike AFNI's
    /// `THD_extract_float_brick`, this retains nonfinite values and requires
    /// scalar data. Integer and double columns may lose precision.
    #[doc(alias = "THD_extract_float_brick")]
    pub fn extract_float_brick(&self, iv: usize) -> Result<Vec<f32>> {
        float_brick(self.dataset(), iv)
    }

    /// Write to a new path. Volumes support HEAD/BRIK or NIfTI. Surface
    /// datasets retain their input format (.niml.dset or plain .gii/.gii.dset).
    #[doc(alias = "DSET_write")]
    pub fn write(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        match self {
            Self::Volume(v) => {
                v.write_with_options(
                    path,
                    &VolumeWriteOptions {
                        overwrite: false,
                        ..Default::default()
                    },
                )?;
                Ok(())
            }
            Self::Surface(s) => s.write_selected(path),
        }
    }
}

fn float_brick(ds: &Dataset, iv: usize) -> Result<Vec<f32>> {
    let values = ds
        .column_at(iv)
        .map_err(|e| Error::invalid(e.to_string()))?
        .values();
    match values {
        ColumnData::Float32(v) => Ok(v.clone()),
        _ => (0..values.len())
            .map(|row| {
                values
                    .get_f64(row)
                    .map(narrow_to_f32)
                    .ok_or_else(|| Error::unsupported("text column has no float brick"))
            })
            .collect(),
    }
}
