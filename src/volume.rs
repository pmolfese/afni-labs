// Developed by P. Molfese, National Institutes of Health (NIH).
//
// This software is a "work of the United States Government" prepared by a federal
// employee as part of official duties. As such, it is not subject to copyright
// protection within the United States (17 U.S.C. § 105). International copyrights
// may apply.
//
// See LICENSE for the full public-domain notice and disclaimer.

//! Volume loading for the `--volume` viewer mode: read a NIfTI or AFNI
//! HEAD/BRIK dataset into a
//! dense scalar grid plus the voxel<->world transform, ready for orthogonal
//! slice-plane rendering. The coordinate math lives in
//! [`crate::surface::VolumeSpace`]; this module owns the voxel data itself.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use flate2::read::GzDecoder;
use nifti::{IntoNdArray, NiftiObject, NiftiVolume, ReaderOptions};

use crate::surface::{SurfaceTransform, VolumeSpace};

/// A loaded scalar volume: the voxel samples, their grid<->world placement, and
/// the intensity range used for window/level display.
///
/// `data` is stored in i-fastest order (`index = i + nx * (j + ny * k)`), which
/// matches the row-major layout a `wgpu` 3D texture expects (x along the row, y
/// down the image, z through the stack), so the render path can upload it
/// without reshuffling.
#[derive(Debug, Clone)]
pub struct Volume {
    /// Grid dimensions `[nx, ny, nz]` in voxels.
    pub dimensions: [usize; 3],
    /// Per-voxel scalar values, i-fastest.
    pub data: Vec<f32>,
    /// Voxel<->world coordinate transforms for placing slice planes in the scene.
    pub space: VolumeSpace,
    /// Smallest scalar value in `data`.
    pub min_value: f32,
    /// Largest scalar value in `data`.
    pub max_value: f32,
}

impl Volume {
    /// Read any volume format supported by the viewer.
    ///
    /// AFNI datasets may be named by their `.HEAD`, `.BRIK`, `.BRIK.gz`, or
    /// AFNI prefix (for example `anat+tlrc.`). All other inputs are passed to
    /// the NIfTI reader.
    pub fn read(path: &Path) -> Result<Self> {
        let mut volume = Self::read_frame(path, 0)?;
        volume.sanitize_for_display();
        Ok(volume)
    }

    /// Read one zero-based 3D frame, preserving nonfinite samples as invalid data.
    /// NIfTI dimensions beyond time must be singleton; AFNI sub-bricks may differ
    /// in datatype and scale. Geometry always remains the original header geometry.
    pub fn read_frame(path: &Path, frame: usize) -> Result<Self> {
        Self::read_frame_with_count(path, frame).map(|(volume, _)| volume)
    }

    /// Return source frame count alongside the selected frame, without decoding twice.
    pub(crate) fn read_frame_with_count(path: &Path, frame: usize) -> Result<(Self, usize)> {
        if let Some(paths) = AfniPaths::resolve(path)? {
            return Self::read_afni(&paths, frame);
        }
        Self::read_nifti_frame(path, frame)
    }

    fn sanitize_for_display(&mut self) {
        for value in &mut self.data {
            if !value.is_finite() {
                *value = 0.0;
            }
        }
    }

    /// Read a NIfTI (`.nii`/`.nii.gz`) file into a `Volume`.
    ///
    /// The voxel->world transform comes from the file's sform/qform affine (the
    /// same one AFNI reports as its geometry matrix), so slice planes land in
    /// the world space the surfaces share.
    pub fn read_nifti(path: &std::path::Path) -> Result<Self> {
        let (mut volume, _) = Self::read_nifti_frame(path, 0)?;
        volume.sanitize_for_display();
        Ok(volume)
    }

    fn read_nifti_frame(path: &Path, frame: usize) -> Result<(Self, usize)> {
        let object = ReaderOptions::new()
            .read_file(path)
            .with_context(|| format!("failed to read volume {}", path.display()))?;

        let affine = object.header().affine::<f32>();
        let dim = object.volume().dim().to_vec();
        anyhow::ensure!(
            dim.len() >= 3,
            "volume {} has fewer than 3 dimensions ({dim:?})",
            path.display()
        );
        let frames = dim.get(3).copied().unwrap_or(1) as usize;
        ensure!(
            frame < frames,
            "frame {frame} is out of range (dataset has {frames} frames)"
        );
        ensure!(
            dim.iter().skip(4).all(|&n| n == 1),
            "non-singleton NIfTI dimensions beyond time are not supported"
        );
        let dimensions = [dim[0] as usize, dim[1] as usize, dim[2] as usize];
        ensure!(
            dimensions.iter().all(|&n| n > 0),
            "volume dimensions must be positive"
        );
        validate_affine(nalgebra_affine_to_cols(&affine))?;
        let [nx, ny, nz] = dimensions;

        // Select one 3D frame in canonical (i,j,k) ndarray order, then
        // copy into our i-fastest buffer.
        let array = object
            .into_volume()
            .into_ndarray::<f32>()
            .with_context(|| format!("failed to decode volume data in {}", path.display()))?;

        let mut data = vec![0.0_f32; nx * ny * nz];
        let mut min_value = f32::INFINITY;
        let mut max_value = f32::NEG_INFINITY;
        for (idx, &value) in array.indexed_iter() {
            let (i, j, k) = (idx[0], idx[1], idx[2]);
            if i >= nx || j >= ny || k >= nz {
                continue;
            }
            if dim.len() > 3 && idx[3] != frame {
                continue;
            }
            data[i + nx * (j + ny * k)] = value;
            if value.is_finite() {
                min_value = min_value.min(value);
                max_value = max_value.max(value);
            }
        }
        if !min_value.is_finite() || !max_value.is_finite() {
            min_value = 0.0;
            max_value = 0.0;
        }

        let voxel_to_world = SurfaceTransform::from_matrix(nalgebra_affine_to_cols(&affine));
        let space = VolumeSpace::new(dimensions, voxel_to_world)?;

        Ok((
            Self {
                dimensions,
                data,
                space,
                min_value,
                max_value,
            },
            frames,
        ))
    }

    fn read_afni(paths: &AfniPaths, frame: usize) -> Result<(Self, usize)> {
        let header_bytes = std::fs::read(&paths.head)
            .with_context(|| format!("failed to read AFNI header {}", paths.head.display()))?;
        let header = AfniHeader::parse(&header_bytes)
            .with_context(|| format!("failed to parse AFNI header {}", paths.head.display()))?;

        let dimensions_values = header.ints("DATASET_DIMENSIONS")?;
        ensure!(
            dimensions_values.len() >= 3,
            "AFNI DATASET_DIMENSIONS must contain at least 3 values"
        );
        let mut dimensions = [0_usize; 3];
        for axis in 0..3 {
            dimensions[axis] = usize::try_from(dimensions_values[axis]).with_context(|| {
                format!("AFNI dimension {} is negative", dimensions_values[axis])
            })?;
            ensure!(dimensions[axis] > 0, "AFNI dimensions must be positive");
        }
        let voxel_count = dimensions
            .into_iter()
            .try_fold(1_usize, |size, dim| size.checked_mul(dim))
            .context("AFNI volume dimensions overflow addressable memory")?;

        let types = header.ints_optional("BRICK_TYPES");
        let frames = header
            .ints_optional("DATASET_RANK")
            .and_then(|v| v.get(1))
            .copied()
            .map(|n| usize::try_from(n).unwrap_or(0))
            .unwrap_or_else(|| types.map_or(1, |v| v.len()));
        ensure!(
            frame < frames,
            "frame {frame} is out of range (dataset has {frames} frames)"
        );
        let type_at = |i: usize| -> Result<i32> {
            match types {
                Some(values) => values
                    .get(i)
                    .copied()
                    .context("AFNI BRICK_TYPES is shorter than DATASET_RANK"),
                None => Ok(1),
            }
        };
        let brick_type = type_at(frame)?;
        let mut skip = 0_u64;
        for i in 0..frame {
            let bytes = voxel_count
                .checked_mul(brick_bytes(type_at(i)?)?)
                .context("AFNI frame size overflow")?;
            skip = skip
                .checked_add(bytes as u64)
                .context("AFNI frame offset overflow")?;
        }
        let scale = header
            .floats_optional("BRICK_FLOAT_FACS")
            .and_then(|values| values.get(frame).copied())
            .filter(|factor| *factor > 0.0)
            .unwrap_or(1.0);
        let little_endian = match header.string_optional("BYTEORDER_STRING") {
            Some(value) if value.starts_with("LSB_FIRST") => true,
            Some(value) if value.starts_with("MSB_FIRST") => false,
            Some(value) => bail!("unsupported AFNI BYTEORDER_STRING {value:?}"),
            // This is also AFNI's compatibility behavior for older headers.
            None => cfg!(target_endian = "little"),
        };

        let reader: Box<dyn Read> =
            if paths.brik.extension().is_some_and(|ext| ext == "gz") {
                Box::new(GzDecoder::new(File::open(&paths.brik).with_context(
                    || format!("failed to open AFNI brick {}", paths.brik.display()),
                )?))
            } else {
                Box::new(File::open(&paths.brik).with_context(|| {
                    format!("failed to open AFNI brick {}", paths.brik.display())
                })?)
            };
        let mut reader = BufReader::new(reader);
        let skipped = std::io::copy(&mut reader.by_ref().take(skip), &mut std::io::sink())?;
        ensure!(
            skipped == skip,
            "AFNI brick is shorter than the selected frame offset"
        );
        let data = decode_afni_brick(reader, brick_type, voxel_count, little_endian, scale)
            .with_context(|| format!("failed to decode AFNI brick {}", paths.brik.display()))?;
        let (min_value, max_value) = finite_range(&data);

        let affine = header.voxel_to_ras()?;
        validate_affine(affine)?;
        let voxel_to_world = SurfaceTransform::from_matrix(affine);
        let space = VolumeSpace::new(dimensions, voxel_to_world)?;
        Ok((
            Self {
                dimensions,
                data,
                space,
                min_value,
                max_value,
            },
            frames,
        ))
    }

    /// Sample the scalar value at integer voxel coordinates, if in range.
    pub fn sample(&self, i: usize, j: usize, k: usize) -> Option<f32> {
        let [nx, ny, nz] = self.dimensions;
        if i >= nx || j >= ny || k >= nz {
            return None;
        }
        Some(self.data[i + nx * (j + ny * k)])
    }
}

#[derive(Debug)]
struct AfniPaths {
    head: PathBuf,
    brik: PathBuf,
}

impl AfniPaths {
    fn resolve(path: &Path) -> Result<Option<Self>> {
        let text = path.as_os_str().to_string_lossy();
        let explicit_afni = text.ends_with(".HEAD")
            || text.ends_with(".BRIK")
            || text.ends_with(".BRIK.gz")
            || text.ends_with("+orig")
            || text.ends_with("+orig.")
            || text.ends_with("+acpc")
            || text.ends_with("+acpc.")
            || text.ends_with("+tlrc")
            || text.ends_with("+tlrc.");
        if !explicit_afni {
            return Ok(None);
        }

        let base = text
            .strip_suffix(".BRIK.gz")
            .or_else(|| text.strip_suffix(".BRIK"))
            .or_else(|| text.strip_suffix(".HEAD"))
            .unwrap_or(&text);
        let base = base.strip_suffix('.').unwrap_or(base);
        let head = PathBuf::from(format!("{base}.HEAD"));
        if !head.is_file() {
            bail!("AFNI header {} does not exist", head.display());
        }

        let uncompressed = PathBuf::from(format!("{base}.BRIK"));
        let compressed = PathBuf::from(format!("{base}.BRIK.gz"));
        let input_was_compressed = text.ends_with(".BRIK.gz");
        let brik = if input_was_compressed && compressed.is_file() {
            compressed
        } else if uncompressed.is_file() {
            uncompressed
        } else if compressed.is_file() {
            compressed
        } else {
            bail!(
                "AFNI dataset {} has no matching .BRIK or .BRIK.gz file",
                head.display()
            );
        };
        Ok(Some(Self { head, brik }))
    }
}

#[derive(Debug)]
enum AfniAttribute {
    Ints(Vec<i32>),
    Floats(Vec<f32>),
    String(String),
}

#[derive(Debug)]
struct AfniHeader {
    attributes: HashMap<String, AfniAttribute>,
}

impl AfniHeader {
    fn parse(bytes: &[u8]) -> Result<Self> {
        let mut scanner = HeaderScanner::new(bytes);
        let mut attributes = HashMap::new();
        while scanner.has_more() {
            scanner.expect_token("type")?;
            scanner.expect_token("=")?;
            let kind = scanner.token()?.to_owned();
            scanner.expect_token("name")?;
            scanner.expect_token("=")?;
            let name = scanner.token()?.to_owned();
            scanner.expect_token("count")?;
            scanner.expect_token("=")?;
            let count: usize = scanner
                .token()?
                .parse()
                .context("invalid AFNI attribute count")?;
            if count == 0 {
                continue;
            }
            let value = match kind.as_str() {
                "integer-attribute" => AfniAttribute::Ints(
                    (0..count)
                        .map(|_| {
                            scanner
                                .token()?
                                .parse()
                                .context("invalid AFNI integer value")
                        })
                        .collect::<Result<_>>()?,
                ),
                "float-attribute" => AfniAttribute::Floats(
                    (0..count)
                        .map(|_| scanner.token()?.parse().context("invalid AFNI float value"))
                        .collect::<Result<_>>()?,
                ),
                "string-attribute" => {
                    scanner.skip_whitespace();
                    scanner.expect_byte(b'\'')?;
                    let raw = scanner.take(count)?;
                    // AFNI uses '~' as an on-disk stand-in for embedded NULs.
                    AfniAttribute::String(
                        String::from_utf8_lossy(raw)
                            .replace('~', "\0")
                            .trim_end_matches('\0')
                            .to_owned(),
                    )
                }
                _ => bail!("unsupported AFNI attribute type {kind:?}"),
            };
            attributes.insert(name, value);
        }
        Ok(Self { attributes })
    }

    fn ints(&self, name: &str) -> Result<&[i32]> {
        match self.attributes.get(name) {
            Some(AfniAttribute::Ints(values)) => Ok(values),
            Some(_) => bail!("AFNI attribute {name} has the wrong type"),
            None => bail!("AFNI header is missing {name}"),
        }
    }

    fn ints_optional(&self, name: &str) -> Option<&[i32]> {
        match self.attributes.get(name) {
            Some(AfniAttribute::Ints(values)) => Some(values),
            _ => None,
        }
    }

    fn floats_optional(&self, name: &str) -> Option<&[f32]> {
        match self.attributes.get(name) {
            Some(AfniAttribute::Floats(values)) => Some(values),
            _ => None,
        }
    }

    fn string_optional(&self, name: &str) -> Option<&str> {
        match self.attributes.get(name) {
            Some(AfniAttribute::String(value)) => Some(value),
            _ => None,
        }
    }

    fn voxel_to_ras(&self) -> Result<[[f32; 4]; 4]> {
        let mut rows = [[0.0_f32; 4]; 4];
        rows[3][3] = 1.0;
        if let Some(values) = self.floats_optional("IJK_TO_DICOM_REAL") {
            ensure!(
                values.len() >= 12,
                "AFNI IJK_TO_DICOM_REAL must contain 12 values"
            );
            for row in 0..3 {
                rows[row].copy_from_slice(&values[row * 4..row * 4 + 4]);
            }
        } else {
            let orientations = self.ints("ORIENT_SPECIFIC")?;
            let origins = self
                .floats_optional("ORIGIN")
                .context("AFNI header is missing ORIGIN")?;
            let deltas = self
                .floats_optional("DELTA")
                .context("AFNI header is missing DELTA")?;
            ensure!(
                orientations.len() >= 3 && origins.len() >= 3 && deltas.len() >= 3,
                "AFNI orientation geometry attributes must contain 3 values"
            );
            for axis in 0..3 {
                let dicom_axis = match orientations[axis] {
                    0 | 1 => 0,
                    2 | 3 => 1,
                    4 | 5 => 2,
                    code => bail!("unsupported AFNI orientation code {code}"),
                };
                rows[dicom_axis][axis] = deltas[axis];
                rows[dicom_axis][3] = origins[axis];
            }
        }
        // AFNI stores DICOM LPS (called RAI in AFNI); NIfTI and Sumaru use RAS.
        for row in rows.iter_mut().take(2) {
            for value in row {
                *value = -*value;
            }
        }
        let mut columns = [[0.0_f32; 4]; 4];
        for row in 0..4 {
            for column in 0..4 {
                columns[column][row] = rows[row][column];
            }
        }
        Ok(columns)
    }
}

struct HeaderScanner<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> HeaderScanner<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }
    fn skip_whitespace(&mut self) {
        while self
            .bytes
            .get(self.position)
            .is_some_and(u8::is_ascii_whitespace)
        {
            self.position += 1;
        }
    }
    fn has_more(&mut self) -> bool {
        self.skip_whitespace();
        self.position < self.bytes.len()
    }
    fn token(&mut self) -> Result<&'a str> {
        self.skip_whitespace();
        let start = self.position;
        while self
            .bytes
            .get(self.position)
            .is_some_and(|byte| !byte.is_ascii_whitespace())
        {
            self.position += 1;
        }
        ensure!(self.position > start, "unexpected end of AFNI header");
        std::str::from_utf8(&self.bytes[start..self.position])
            .context("AFNI header token is not UTF-8")
    }
    fn expect_token(&mut self, expected: &str) -> Result<()> {
        let actual = self.token()?;
        ensure!(
            actual == expected,
            "expected {expected:?} in AFNI header, found {actual:?}"
        );
        Ok(())
    }
    fn expect_byte(&mut self, expected: u8) -> Result<()> {
        ensure!(
            self.bytes.get(self.position) == Some(&expected),
            "malformed AFNI string attribute"
        );
        self.position += 1;
        Ok(())
    }
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self
            .position
            .checked_add(count)
            .context("AFNI string length overflow")?;
        ensure!(end <= self.bytes.len(), "truncated AFNI string attribute");
        let value = &self.bytes[self.position..end];
        self.position = end;
        Ok(value)
    }
}

fn validate_affine(columns: [[f32; 4]; 4]) -> Result<()> {
    let matrix = glam::Mat4::from_cols_array_2d(&columns);
    ensure!(
        matrix.is_finite()
            && matrix.determinant().is_finite()
            && matrix.determinant().abs() > 1e-12
            && matrix.inverse().is_finite(),
        "volume has a nonfinite or singular voxel-to-world affine"
    );
    Ok(())
}

fn brick_bytes(kind: i32) -> Result<usize> {
    match kind {
        0 => Ok(1),
        1 => Ok(2),
        2 | 3 | 7 => Ok(4),
        4 | 5 => Ok(8),
        6 => Ok(3),
        _ => bail!("unsupported AFNI BRICK_TYPES code {kind}"),
    }
}

fn decode_afni_brick(
    mut reader: impl Read,
    brick_type: i32,
    voxel_count: usize,
    little_endian: bool,
    scale: f32,
) -> Result<Vec<f32>> {
    let bytes_per_voxel = brick_bytes(brick_type)?;
    let byte_count = voxel_count
        .checked_mul(bytes_per_voxel)
        .context("AFNI brick size overflow")?;
    let mut bytes = vec![0_u8; byte_count];
    reader
        .read_exact(&mut bytes)
        .context("AFNI brick is shorter than its header declares")?;
    let order2 = |chunk: &[u8]| {
        if little_endian {
            [chunk[0], chunk[1]]
        } else {
            [chunk[1], chunk[0]]
        }
    };
    let order4 = |chunk: &[u8]| {
        if little_endian {
            [chunk[0], chunk[1], chunk[2], chunk[3]]
        } else {
            [chunk[3], chunk[2], chunk[1], chunk[0]]
        }
    };
    let order8 = |chunk: &[u8]| {
        if little_endian {
            [
                chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
            ]
        } else {
            [
                chunk[7], chunk[6], chunk[5], chunk[4], chunk[3], chunk[2], chunk[1], chunk[0],
            ]
        }
    };
    let mut data = Vec::with_capacity(voxel_count);
    for chunk in bytes.chunks_exact(bytes_per_voxel) {
        let value = match brick_type {
            0 => chunk[0] as f32,
            1 => i16::from_le_bytes(order2(chunk)) as f32,
            2 => i32::from_le_bytes(order4(chunk)) as f32,
            3 => f32::from_le_bytes(order4(chunk)),
            4 => f64::from_le_bytes(order8(chunk)) as f32,
            5 => {
                let real = f32::from_le_bytes(order4(&chunk[..4]));
                let imaginary = f32::from_le_bytes(order4(&chunk[4..]));
                real.hypot(imaginary)
            }
            6 => 0.299 * chunk[0] as f32 + 0.587 * chunk[1] as f32 + 0.114 * chunk[2] as f32,
            7 => {
                (0.299 * chunk[0] as f32 + 0.587 * chunk[1] as f32 + 0.114 * chunk[2] as f32)
                    * (chunk[3] as f32 / 255.0)
            }
            _ => unreachable!(),
        } * scale;
        data.push(value);
    }
    Ok(data)
}

fn finite_range(data: &[f32]) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for &value in data {
        if value.is_finite() {
            min = min.min(value);
            max = max.max(value);
        }
    }
    if min.is_finite() && max.is_finite() {
        (min, max)
    } else {
        (0.0, 0.0)
    }
}

/// Convert a `(row, col)`-indexed 4x4 affine (e.g. nalgebra's `Matrix4`) into
/// the column-major `[[f32; 4]; 4]` (outer index = column) that
/// [`SurfaceTransform::from_matrix`] expects. Generic over the matrix type so we
/// don't take a direct dependency on `nalgebra`.
fn nalgebra_affine_to_cols<M>(affine: &M) -> [[f32; 4]; 4]
where
    M: std::ops::Index<(usize, usize), Output = f32>,
{
    let mut cols = [[0.0_f32; 4]; 4];
    for col in 0..4 {
        for row in 0..4 {
            cols[col][row] = affine[(row, col)];
        }
    }
    cols
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::fs;
    use std::io::Write;
    use std::path::Path;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn sample_volume_path() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("testing/SUMA/sub-3_SurfVol.nii")
    }

    #[test]
    fn loads_surfvol_geometry_and_data() {
        let path = sample_volume_path();
        if !path.exists() {
            eprintln!("skipping: sample volume not present at {}", path.display());
            return;
        }

        let volume = Volume::read_nifti(&path).expect("load sample volume");
        assert_eq!(volume.dimensions, [256, 256, 256]);
        assert_eq!(volume.data.len(), 256 * 256 * 256);

        // Byte-valued anatomical: range sits within 0..=255 and is non-trivial.
        assert!(volume.min_value >= 0.0);
        assert!(volume.max_value > volume.min_value);
        assert!(volume.max_value <= 255.0);

        // Voxel [0,0,0] maps near AFNI's reported geometry origin
        // (RAS world ~ (-124.15, +125.15, +122.45) up to RAS/LPI sign convention).
        let origin = volume.space.voxel_to_world([0.0, 0.0, 0.0]);
        assert!(
            origin.iter().any(|c| c.abs() > 100.0),
            "unexpected world origin {origin:?}"
        );
    }

    #[test]
    fn loads_afni_prefix_with_scaling_byte_order_and_ras_geometry() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "sumaru-afni-volume-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir(&directory).expect("create temporary dataset directory");
        let prefix = directory.join("synthetic+tlrc");
        let head = prefix.with_extension("HEAD");
        let brik = prefix.with_extension("BRIK");
        let header = "\
type = integer-attribute
name = DATASET_DIMENSIONS
count = 3
 2 2 1
type = integer-attribute
name = BRICK_TYPES
count = 1
 1
type = float-attribute
name = BRICK_FLOAT_FACS
count = 1
 0.5
type = string-attribute
name = BYTEORDER_STRING
count = 10
'MSB_FIRST~
type = float-attribute
name = IJK_TO_DICOM_REAL
count = 12
 1 0 0 10  0 2 0 20  0 0 3 30
";
        fs::write(&head, header).expect("write synthetic HEAD");
        let brick_bytes: Vec<u8> = [-1_i16, 2, 3, 4]
            .into_iter()
            .flat_map(i16::to_be_bytes)
            .collect();
        fs::write(&brik, &brick_bytes).expect("write synthetic BRIK");

        let requested_prefix = PathBuf::from(format!("{}.", prefix.display()));
        let volume = Volume::read(&requested_prefix).expect("load AFNI prefix");
        assert_eq!(volume.dimensions, [2, 2, 1]);
        assert_eq!(volume.data, [-0.5, 1.0, 1.5, 2.0]);
        assert_eq!(volume.min_value, -0.5);
        assert_eq!(volume.max_value, 2.0);
        assert_eq!(
            volume.space.voxel_to_world([1.0, 1.0, 0.0]),
            [-11.0, -22.0, 30.0]
        );

        // Either member of the pair resolves to the same dataset too.
        assert_eq!(Volume::read(&head).unwrap().data, volume.data);
        assert_eq!(Volume::read(&brik).unwrap().data, volume.data);

        let compressed_brick = prefix.with_extension("BRIK.gz");
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&brick_bytes).unwrap();
        fs::write(&compressed_brick, encoder.finish().unwrap()).unwrap();
        fs::remove_file(&brik).unwrap();
        assert_eq!(Volume::read(&requested_prefix).unwrap().data, volume.data);
        assert_eq!(Volume::read(&compressed_brick).unwrap().data, volume.data);
        fs::remove_dir_all(directory).expect("remove temporary dataset directory");
    }

    #[test]
    fn builds_geometry_from_legacy_orientation_attributes() {
        let header = AfniHeader::parse(
            b"type = integer-attribute\nname = ORIENT_SPECIFIC\ncount = 3\n0 3 4\n\
              type = float-attribute\nname = ORIGIN\ncount = 3\n10 20 30\n\
              type = float-attribute\nname = DELTA\ncount = 3\n1 -2 3\n",
        )
        .unwrap();
        let transform = SurfaceTransform::from_matrix(header.voxel_to_ras().unwrap());
        assert_eq!(
            transform.transform_point([1.0, 1.0, 1.0]),
            [-11.0, -18.0, 33.0]
        );
    }
}

#[cfg(test)]
mod alignment_frame_tests {
    use super::*;
    fn directory(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "sumaru-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    #[test]
    fn nifti_frame_zero_and_selected_frame_do_not_overwrite_each_other() {
        let dir = directory("nifti-frames");
        let path = dir.join("two_frames.nii");
        // Minimal NIfTI-1, two 2x2x2 float32 volumes, valid sform.
        let mut bytes = vec![0u8; 352];
        bytes[0..4].copy_from_slice(&348_i32.to_le_bytes());
        for (i, n) in [4_i16, 2, 2, 2, 2, 1, 1, 1].into_iter().enumerate() {
            bytes[40 + 2 * i..42 + 2 * i].copy_from_slice(&n.to_le_bytes());
        }
        bytes[70..72].copy_from_slice(&16_i16.to_le_bytes());
        bytes[72..74].copy_from_slice(&32_i16.to_le_bytes());
        for i in 0..8 {
            bytes[76 + 4 * i..80 + 4 * i].copy_from_slice(&1_f32.to_le_bytes());
        }
        bytes[108..112].copy_from_slice(&352_f32.to_le_bytes());
        bytes[112..116].copy_from_slice(&1_f32.to_le_bytes());
        bytes[254..256].copy_from_slice(&1_i16.to_le_bytes());
        for (offset, value) in [(280, 1_f32), (300, 2.0), (320, 3.0)] {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes[344..348].copy_from_slice(b"n+1\0");
        for value in (0..16).map(|i| if i == 15 { f32::NAN } else { i as f32 }) {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        std::fs::write(&path, bytes).unwrap();
        let zero = Volume::read(&path).unwrap();
        assert_eq!(zero.data, (0..8).map(|i| i as f32).collect::<Vec<_>>());
        let (one, count) = Volume::read_frame_with_count(&path, 1).unwrap();
        assert_eq!(count, 2);
        assert_eq!(one.data[0], 8.0);
        assert!(one.data[7].is_nan());
        assert_eq!(one.max_value, 14.0);
        assert_eq!(one.space.voxel_to_world([1.0; 3]), [1.0, 2.0, 3.0]);
        assert!(Volume::read_frame(&path, 2).is_err());
        // Both 3D and singleton-time 4D inputs must suppress frame selection.
        let mut bytes = std::fs::read(&path).unwrap();
        bytes.truncate(352 + 8 * 4);
        bytes[48..50].copy_from_slice(&1_i16.to_le_bytes());
        for rank in [3_i16, 4] {
            bytes[40..42].copy_from_slice(&rank.to_le_bytes());
            std::fs::write(&path, &bytes).unwrap();
            let (single, count) = Volume::read_frame_with_count(&path, 0).unwrap();
            assert_eq!(count, 1);
            assert_eq!(single.data, zero.data);
            assert!(Volume::read_frame(&path, 1).is_err());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn afni_selects_mixed_type_scaled_compressed_subbrick() {
        use std::io::Write;
        let dir = directory("afni-frames");
        let head = dir.join("two+orig.HEAD");
        let brik = dir.join("two+orig.BRIK.gz");
        std::fs::write(&head,"type = integer-attribute\nname = DATASET_DIMENSIONS\ncount = 3\n2 1 1\ntype = integer-attribute\nname = DATASET_RANK\ncount = 2\n3 2\ntype = integer-attribute\nname = BRICK_TYPES\ncount = 2\n0 3\ntype = float-attribute\nname = BRICK_FLOAT_FACS\ncount = 2\n0 2\ntype = string-attribute\nname = BYTEORDER_STRING\ncount = 10\n'LSB_FIRST~\ntype = float-attribute\nname = IJK_TO_DICOM_REAL\ncount = 12\n1 0 0 10 0 1 0 20 0 0 1 30\n").unwrap();
        let mut data = vec![3, 4];
        data.extend_from_slice(&5_f32.to_le_bytes());
        data.extend_from_slice(&7_f32.to_le_bytes());
        let mut gz = flate2::write::GzEncoder::new(
            File::create(brik).unwrap(),
            flate2::Compression::default(),
        );
        gz.write_all(&data).unwrap();
        gz.finish().unwrap();
        assert_eq!(Volume::read_frame(&head, 0).unwrap().data, [3.0, 4.0]);
        let (one, count) = Volume::read_frame_with_count(&head, 1).unwrap();
        assert_eq!(count, 2);
        assert_eq!(one.data, [10.0, 14.0]);
        assert_eq!(one.space.voxel_to_world([0.0; 3]), [-10.0, -20.0, 30.0]);
        assert!(Volume::read_frame(&head, 2).is_err());
        let header = std::fs::read_to_string(&head).unwrap();
        std::fs::write(&head, header.replace("3 2\n", "3 1\n")).unwrap();
        let (single, count) = Volume::read_frame_with_count(&head, 0).unwrap();
        assert_eq!(count, 1);
        assert_eq!(single.data, [3.0, 4.0]);
        assert!(Volume::read_frame(&head, 1).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn rejects_invalid_geometry() {
        assert!(validate_affine([[0.0; 4]; 4]).is_err());
        let mut cols = glam::Mat4::IDENTITY.to_cols_array_2d();
        cols[0][0] = f32::INFINITY;
        assert!(validate_affine(cols).is_err());
    }
}
