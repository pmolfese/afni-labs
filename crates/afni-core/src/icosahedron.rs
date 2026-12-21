//! Resample cortical surfaces and node data onto SUMA's standard linear-depth
//! icosahedron (the linear path of `MapIcosahedron`).
//!
//! Build the target with [`linear_icosahedron`], then call [`map_surface`] on a
//! registered sphere in the GIfTI RAS frame. Reuse the returned rows on native
//! geometry and surface datasets with the same vertex numbering. Attach the target
//! faces to the resulting positions. Use [`nearest_from_std`] to sample standard
//! labels at another subject’s native vertices. Both registrations must share
//! a hemisphere and atlas. Registration and file I/O happen upstream.
//!
//! Both directions use [`suma_sphere_center`] on the native sphere by default.
//! To use the previous fit, pass the result of [`extrema_sphere_center`] to
//! [`map_surface_with_center`] and [`map_from_std_with_center`] for this subject.

use crate::column::{ColumnData, ColumnRole, DataColumn};
use crate::dataset::{Dataset, DatasetKind};
use crate::domain::{flip_dicom_ras, Domain, SurfaceDomain};
use crate::{mesh::SurfaceMesh, Error, Result};
use std::collections::HashMap;

type V = [f64; 3];
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|k| a[k] - b[k])
}
fn dot(a: V, b: V) -> f64 {
    (0..3).map(|k| a[k] * b[k]).sum()
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn invalid(name: &str, reason: impl Into<String>) -> Error {
    Error::InvalidParameter {
        name: name.into(),
        reason: reason.into(),
    }
}

/// Standard target geometry in SUMA node order.
#[derive(Clone, Debug)]
pub struct Icosahedron {
    /// Points on the flat subdivided faces, relative to the sphere center.
    pub points: Vec<[f32; 3]>,
    /// Triangles indexing the standard points, with outward winding.
    pub faces: Vec<[u32; 3]>,
}

fn segment(points: &mut Vec<[f32; 3]>, from: u32, to: u32, n: usize, edge: bool) -> Vec<u32> {
    let (a, b) = (points[from as usize], points[to as usize]);
    let mut ids = vec![from];
    for i in 1..n {
        ids.push(points.len() as u32);
        // Match the intermediate precision in SUMA_divEdge and SUMA_triangulateRow.
        points.push(std::array::from_fn(|k| {
            if edge {
                ((i as f64 / n as f64) * f64::from(b[k] - a[k]) + f64::from(a[k])) as f32
            } else {
                a[k] + (i as f32 / n as f32) * (b[k] - a[k])
            }
        }));
    }
    ids.push(to);
    ids
}

/// SUMA's face traversal and shared edge order determine standard vertex IDs.
///
/// Linear depth `ld` divides each original edge into that many segments.
/// Returns 10 × ld² + 2 points and 20 × ld² faces. Depths outside 1..=256
/// are rejected to bound allocation. The unprojected points give directions,
/// not cortical coordinates.
#[doc(alias = "SUMA_CreateIcosahedron")]
pub fn linear_icosahedron(ld: usize) -> Result<Icosahedron> {
    if !(1..=256).contains(&ld) {
        return Err(invalid("ld", "linear depth must be in 1..=256"));
    }
    let root = 5_f64.sqrt();
    let denom = (10. + 2. * root).sqrt();
    let a = (100. * (1. + root) / denom) as f32;
    let b = (200. / denom) as f32;
    // Convert SUMA's x,y signs to the GIfTI RAS convention.
    let mut points = vec![
        [0., -b, -a],
        [0., -b, a],
        [0., b, a],
        [0., b, -a],
        [b, -a, 0.],
        [b, a, 0.],
        [-b, -a, 0.],
        [-b, a, 0.],
        [-a, 0., b],
        [a, 0., -b],
        [a, 0., b],
        [-a, 0., -b],
    ];
    let mut faces = Vec::with_capacity(20 * ld * ld);
    let mut edges = HashMap::<(u32, u32), Vec<u32>>::new();
    for [a, b, c] in [
        [0, 4, 6],
        [0, 9, 4],
        [0, 3, 9],
        [0, 11, 3],
        [0, 6, 11],
        [1, 6, 4],
        [1, 8, 6],
        [1, 2, 8],
        [1, 10, 2],
        [1, 4, 10],
        [2, 7, 8],
        [2, 5, 7],
        [2, 10, 5],
        [4, 9, 10],
        [5, 10, 9],
        [3, 11, 7],
        [3, 7, 5],
        [3, 5, 9],
        [6, 8, 11],
        [7, 11, 8],
    ] {
        let mut edge = |i, j| {
            if let Some(reverse) = edges.get(&(j, i)) {
                return reverse.iter().rev().copied().collect::<Vec<_>>();
            }
            edges
                .entry((i, j))
                .or_insert_with(|| segment(&mut points, i, j, ld, true))
                .clone()
        };
        let left = edge(a, b);
        let right = edge(c, b);
        let mut row = edge(a, c);
        for i in 1..ld {
            let next = segment(&mut points, left[i], right[i], ld - i, false);
            faces.push([row[1], row[0], next[0]]);
            for j in 1..next.len() {
                faces.push([next[j], row[j], next[j - 1]]);
                // SUMA starts the last triangle of each strip on the right edge.
                faces.push(if j + 1 == next.len() {
                    [next[j], row[j + 1], row[j]]
                } else {
                    [row[j], next[j], row[j + 1]]
                });
            }
            row = next;
        }
        faces.push([row[0], b, row[1]]);
    }
    Ok(Icosahedron { points, faces })
}

/// Estimate the registration sphere center in GIfTI RAS from opposite extrema.
/// Pass this estimate to [`map_surface_with_center`] or [`map_from_std_with_center`]
/// to opt into the previous fit. For each pair p,q the center
/// satisfies 2(p-q)·center = |p|²-|q|². Assumes a nearly exact sphere.
pub fn extrema_sphere_center(sphere: &SurfaceMesh) -> Result<[f64; 3]> {
    let xyz = sphere.vertices();
    if xyz.len() < 4 {
        return Err(invalid("sphere", "expected at least four finite vertices"));
    }
    let mut rows = [[0.; 3]; 3];
    let mut rhs = [0.; 3];
    for k in 0..3 {
        let cmp = |a: &&[f32; 3], b: &&[f32; 3]| a[k].total_cmp(&b[k]);
        let p = xyz.iter().max_by(cmp).unwrap().map(f64::from);
        let q = xyz.iter().min_by(cmp).unwrap().map(f64::from);
        rows[k] = sub(p, q);
        rhs[k] = (dot(p, p) - dot(q, q)) / 2.;
    }
    let [a, b, c] = rows;
    let d = dot(a, cross(b, c));
    if d.abs() < 1e-10 {
        return Err(invalid(
            "sphere",
            "cannot fit a center to degenerate extrema",
        ));
    }
    Ok(std::array::from_fn(|k| {
        (rhs[0] * cross(b, c)[k] + rhs[1] * cross(c, a)[k] + rhs[2] * cross(a, b)[k]) / d
    }))
}

// SUMA_GetCenterOfSphereSurface calls z_rand_order(0,n-1,111111311).
// Generate the POSIX drand48 sequence locally, without touching global state.
// z_iqsort orders the rounded f32 draws from largest to smallest.
fn suma_sample_order(n: usize, count: usize) -> Vec<usize> {
    let mut state = (111_111_311_u64 << 16) | 0x330e;
    let mut draws: Vec<_> = (0..n)
        .map(|i| {
            state = state.wrapping_mul(0x5deece66d).wrapping_add(11) & ((1_u64 << 48) - 1);
            let value = (state as f64 / (1_u64 << 48) as f64) as f32;
            (value, i)
        })
        .collect();
    sort_sample_prefix(&mut draws, count);
    draws.into_iter().take(count).map(|(_, i)| i).collect()
}

// Equal scores can straddle a group boundary. Reproduce the BSD qsort
// partition order used by our SUMA reference, including swaps of equal
// entries. Only visit partitions needed for the first 2,000 samples.
// The input is always the fixed pseudo-random sequence above.
fn sort_sample_prefix(a: &mut [(f32, usize)], count: usize) {
    let n = a.len();
    if count == 0 {
        return;
    }
    if n < 8 {
        a.sort_by(|x, y| y.0.total_cmp(&x.0));
        return;
    }
    let median = |i: usize, j: usize, k: usize| {
        let (x, y, z) = (a[i].0, a[j].0, a[k].0);
        if x > y {
            if y > z {
                j
            } else if x > z {
                k
            } else {
                i
            }
        } else if y < z {
            j
        } else if x > z {
            i
        } else {
            k
        }
    };
    let mid = n / 2;
    let pivot = if n > 40 {
        let d = n / 8;
        median(
            median(0, d, 2 * d),
            median(mid - d, mid, mid + d),
            median(n - 1 - 2 * d, n - 1 - d, n - 1),
        )
    } else {
        median(0, mid, n - 1)
    };
    a.swap(0, pivot);
    let key = a[0].0;
    // Park ties at both ends, then move them to the middle in two blocks.
    let mut exchanged = false;
    let (mut left, mut i, mut j, mut right) = (1, 1, n - 1, n - 1);
    loop {
        while i <= j && a[i].0 >= key {
            if a[i].0 == key {
                a.swap(left, i);
                left += 1;
            }
            i += 1;
        }
        while i <= j && a[j].0 <= key {
            if a[j].0 == key {
                a.swap(right, j);
                right -= 1;
            }
            j -= 1;
        }
        if i > j {
            break;
        }
        exchanged = true;
        a.swap(i, j);
        i += 1;
        j -= 1;
    }
    let before = i - left;
    let after = right - j;
    let block = left.min(before);
    for k in 0..block {
        a.swap(k, i - block + k);
    }
    let block = (n - 1 - right).min(after);
    for k in 0..block {
        a.swap(i + k, n - block + k);
    }
    // Darwin's qsort tries a bounded insertion pass when the partition
    // needed no exchanges. Its partial ordering affects later pivot ties.
    if !exchanged && left == 1 && right == n - 1 {
        let mut budget = n / 4 + 2;
        'insertion: for i in 1..n {
            let mut j = i;
            while j > 0 && a[j - 1].0 < a[j].0 {
                a.swap(j - 1, j);
                budget -= 1;
                if budget == 0 {
                    break 'insertion;
                }
                j -= 1;
            }
        }
        if budget > 0 {
            return;
        }
    }
    sort_sample_prefix(&mut a[..before], count.min(before));
    sort_sample_prefix(&mut a[n - after..], count.saturating_sub(n - after));
}

// Match the term order of AFNI's MAT_DET in SUMA_CenterOfSphere.
fn determinant([a, b, c]: [V; 3]) -> f64 {
    a[0] * b[1] * c[2] - a[0] * b[2] * c[1] - b[0] * a[1] * c[2]
        + b[0] * a[2] * c[1]
        + c[0] * a[1] * b[2]
        - c[0] * a[2] * b[1]
}

fn quad_center([p, q, r, s]: [V; 4]) -> Option<V> {
    let matrix = [q, r, s].map(|v| sub(v, p));
    let rhs = [q, r, s].map(|v| dot(v, v) - dot(p, p));
    let d = determinant(matrix);
    if d == 0.0 {
        return None;
    }
    Some(std::array::from_fn(|k| {
        let mut m = matrix;
        for i in 0..3 {
            m[i][k] = rhs[i];
        }
        determinant(m) / (2.0 * d)
    }))
}

/// Estimate the center of a registered sphere in GIfTI RAS millimeters using
/// SUMA's seeded four-point fits. Supply vertices in original file order.
/// This is the default fit for [`map_surface`] and [`map_from_std`].
/// SUMA samples at most (n − 1) / 4 groups, so it needs at least five
/// vertices and one nonsingular group. For smaller meshes, pass a known
/// center or [`extrema_sphere_center`] to the explicit-center functions.
///
/// Like SUMA_SetSphereParams, use up to 500 disjoint groups, skip singular
/// fits and take the upper median per coordinate in SUMA's DICOM frame.
/// Round to SUMA's f32 storage precision before returning RAS coordinates as
/// f64. Equal random scores follow a deterministic BSD-style partition
/// order. C qsort tie handling varies, so for exact reproduction of another
/// build pass its stored center to [`map_surface_with_center`]. Returns an
/// error if no valid fit exists. This estimates a center
/// only and does not test sphericity or perform registration.
#[doc(alias = "SUMA_GetCenterOfSphereSurface")]
#[doc(alias = "SUMA_SetSphereParams")]
pub fn suma_sphere_center(sphere: &SurfaceMesh) -> Result<[f64; 3]> {
    let vertices = sphere.vertices();
    let n = vertices.len();
    let groups = (n.saturating_sub(1) / 4).min(500);
    let order = suma_sample_order(n, 4 * groups);
    let mut centers: Vec<_> = order
        .chunks_exact(4)
        .filter_map(|group| {
            // With an even sample count, reversing the sign AFTER taking the
            // upper median would pick the other middle element for X and Y.
            quad_center(std::array::from_fn(|i| {
                flip_dicom_ras(vertices[group[i]]).map(f64::from)
            }))
        })
        .collect();
    if centers.is_empty() {
        return Err(invalid("sphere", "no nonsingular SUMA four-point fit"));
    }
    let mid = centers.len() / 2;
    let median = std::array::from_fn(|k| {
        centers
            .select_nth_unstable_by(mid, |a, b| a[k].total_cmp(&b[k]))
            .1[k] as f32
    });
    let center = flip_dicom_ras(median).map(f64::from);
    check_center(sphere, center)?;
    Ok(center)
}

fn check_center(sphere: &SurfaceMesh, center: V) -> Result<()> {
    for (k, c) in center.into_iter().enumerate() {
        if !c.is_finite()
            || !sphere.vertices().iter().any(|p| f64::from(p[k]) < c)
            || !sphere.vertices().iter().any(|p| f64::from(p[k]) > c)
        {
            return Err(invalid(
                "sphere center",
                "expected a finite point inside the sphere bounds",
            ));
        }
    }
    Ok(())
}

/// One destination vertex’s correspondence to a source triangle.
#[derive(Clone, Copy, Debug)]
pub struct MapRow {
    nodes: [u32; 3],
    weights: [f64; 3],
    source_count: usize,
}

/// Apply the rows returned by [`map_surface`] in standard vertex order.
/// Import this trait to use the methods on a `Vec<MapRow>` or a slice.
/// Source vertex IDs must match the registration sphere.
pub trait MapRows {
    /// Map cortical XYZ to standard vertices. Keep the standard grid's faces.
    /// Coordinates are accumulated in f64 and rounded to f32 for mesh storage.
    #[doc(alias = "SUMA_morphToStd")]
    fn positions_to_std(&self, xyz: &[[f32; 3]]) -> Result<Vec<[f32; 3]>>;

    /// Interpolate a dense, continuous column using the same triangle weights.
    #[doc(alias = "SUMA_morphDsetToStd")]
    fn interpolate_to_std(&self, values: &[f32]) -> Result<Vec<f64>>;

    /// Interpolate every continuous column onto a dense standard surface.
    /// Equivalent to the weighted mode of SUMA_morphDsetToStd. Indexed rows
    /// are placed by source vertex ID, with zero for absent vertices.
    ///
    /// Output columns are f64 in input order. Labels, roles, units, statistic
    /// descriptors and timing are retained. Interpolated statistics are not
    /// refitted. Native IDs, recorded ranges and FDR/MDF curves are cleared.
    /// Volume, text, index, mask and categorical data are rejected. For parcel
    /// keys or masks use [`Self::nearest_dataset_to_std`].
    #[doc(alias = "SUMA_morphDsetToStd")]
    fn interpolate_dataset_to_std(&self, data: &Dataset) -> Result<Dataset>;

    /// Copy every numeric column from the winning source vertex onto a dense
    /// standard surface, as in SUMA_morphDsetToStd with useClosest = 1.
    /// [`MapRow::nearest_node`] selects the first maximum in face order.
    /// Indexed inputs use vertex IDs. Missing winners produce numeric zero.
    ///
    /// Column storage types, label tables, units, statistic descriptors and
    /// timing are preserved. Native IDs, ranges and FDR/MDF curves are cleared.
    /// Volumes, text and explicit node-index data columns are rejected.
    #[doc(alias = "SUMA_morphDsetToStd")]
    fn nearest_dataset_to_std(&self, data: &Dataset) -> Result<Dataset>;
}

impl MapRows for [MapRow] {
    fn positions_to_std(&self, xyz: &[[f32; 3]]) -> Result<Vec<[f32; 3]>> {
        self.iter()
            .map(|row| Ok(row.position_to_std(xyz)?.map(|x| x as f32)))
            .collect()
    }

    fn interpolate_to_std(&self, values: &[f32]) -> Result<Vec<f64>> {
        self.iter()
            .map(|row| row.interpolate_to_std(values))
            .collect()
    }

    fn interpolate_dataset_to_std(&self, data: &Dataset) -> Result<Dataset> {
        let target = dataset_target(self, data)?;
        if matches!(data.kind(), DatasetKind::Label | DatasetKind::Roi) {
            return Err(invalid(
                "dataset",
                "use nearest neighbor for labels and ROIs",
            ));
        }
        for column in data.columns() {
            if !column.values().is_numeric()
                || column.label_table().is_some()
                || matches!(column.role(), ColumnRole::Label | ColumnRole::Mask)
            {
                return Err(invalid(
                    "column",
                    format!("'{}' requires continuous numeric values", column.label()),
                ));
            }
        }

        // Every column shares the same sample map. Only unrepresented vertices
        // keep the initial zero, even when the stored rows are out of order.
        let mut native = vec![0.; data.domain().sample_count()];
        let mut columns = Vec::with_capacity(data.columns().len());
        for column in data.columns() {
            for i in 0..data.row_count() {
                let id = data
                    .sample_for_row(i)
                    .ok_or(Error::IndexOverflow { value: i })?;
                native[id as usize] = column
                    .values()
                    .get_f64(i)
                    .ok_or_else(|| invalid("column", "missing numeric value"))?;
            }
            let values = self
                .iter()
                .map(|r| dot(r.weights, r.nodes.map(|id| native[id as usize])))
                .collect();
            columns.push(mapped_column(column, ColumnData::Float64(values))?);
        }
        mapped_dataset(data, target, columns)
    }

    fn nearest_dataset_to_std(&self, data: &Dataset) -> Result<Dataset> {
        let target = dataset_target(self, data)?;
        // Resolve indexed input once. The same source row supplies every
        // column, including at ties and when a sparse row is missing.
        let lookup = data.map().row_lookup(data.domain().sample_count());
        let winners: Vec<_> = self
            .iter()
            .map(|row| lookup[row.nearest_node() as usize])
            .collect();
        let mut columns = Vec::with_capacity(data.columns().len());
        for column in data.columns() {
            let values = match column.values() {
                ColumnData::Int32(v) => ColumnData::Int32(gather(v, &winners)),
                ColumnData::UInt32(v) => ColumnData::UInt32(gather(v, &winners)),
                ColumnData::Int64(v) => ColumnData::Int64(gather(v, &winners)),
                ColumnData::Float32(v) => ColumnData::Float32(gather(v, &winners)),
                ColumnData::Float64(v) => ColumnData::Float64(gather(v, &winners)),
                ColumnData::Text(_) => {
                    return Err(invalid("column", "cannot map text as numeric data"))
                }
            };
            columns.push(mapped_column(column, values)?);
        }
        mapped_dataset(data, target, columns)
    }
}

fn gather<T: Copy + Default>(values: &[T], winners: &[Option<usize>]) -> Vec<T> {
    winners
        .iter()
        .map(|winner| winner.map(|i| values[i]).unwrap_or_default())
        .collect()
}

fn dataset_target(rows: &[MapRow], data: &Dataset) -> Result<Domain> {
    let Domain::Surface(source) = data.domain() else {
        return Err(invalid("dataset", "expected a surface dataset"));
    };
    for row in rows {
        row.check_len(source.node_count())?;
    }
    if data
        .columns()
        .iter()
        .any(|c| c.role() == &ColumnRole::NodeIndex)
    {
        return Err(invalid(
            "column",
            "native vertex indices cannot label standard vertices",
        ));
    }
    Ok(Domain::Surface(SurfaceDomain::new(None, rows.len())?))
}

fn mapped_column(column: &DataColumn, values: ColumnData) -> Result<DataColumn> {
    Ok(
        DataColumn::new(column.label(), column.role().clone(), values)?
            .with_units(column.units().map(str::to_owned))
            .with_stat(column.stat().cloned())
            .with_label_table(column.label_table().cloned()),
    )
}

fn mapped_dataset(data: &Dataset, target: Domain, columns: Vec<DataColumn>) -> Result<Dataset> {
    Dataset::dense(data.kind().clone(), target, columns)?
        .with_time_step_seconds(data.time_step_seconds())?
        .with_time_start_seconds(data.time_start_seconds())
}

impl MapRow {
    /// Source vertex IDs in face order.
    pub fn nodes(&self) -> [u32; 3] {
        self.nodes
    }

    /// Barycentric coefficients in the same order as [`Self::nodes`].
    pub fn weights(&self) -> [f64; 3] {
        self.weights
    }

    fn check_len(&self, found: usize) -> Result<()> {
        if found != self.source_count {
            return Err(Error::LengthMismatch {
                what: "source vertex data".into(),
                expected: self.source_count,
                found,
            });
        }
        Ok(())
    }

    /// Interpolate one continuous value per native vertex onto this standard node.
    /// A different length from the registered sphere is an error.
    #[doc(alias = "SUMA_morphDsetToStd")]
    pub fn interpolate_to_std(&self, values: &[f32]) -> Result<f64> {
        self.interpolate(values)
    }

    /// Interpolate one scalar per source vertex for either direction of a map.
    /// The values must follow the source mesh's vertex order.
    pub fn interpolate(&self, values: &[f32]) -> Result<f64> {
        self.check_len(values.len())?;
        Ok(dot(
            self.weights,
            self.nodes.map(|i| f64::from(values[i as usize])),
        ))
    }

    /// Map XYZ onto this standard node. Supply one position per native vertex
    /// in sphere order. A different length is an error.
    #[doc(alias = "SUMA_morphToStd")]
    pub fn position_to_std(&self, xyz: &[[f32; 3]]) -> Result<[f64; 3]> {
        self.check_len(xyz.len())?;
        Ok(std::array::from_fn(|k| {
            dot(
                self.weights,
                self.nodes.map(|i| f64::from(xyz[i as usize][k])),
            )
        }))
    }

    /// Source node chosen by SUMA's nearest-neighbor rule. The largest
    /// barycentric weight wins, with ties resolved in source face order.
    /// This is a local choice within the hit triangle, not an XYZ search.
    #[doc(alias = "SUMA_MorphInfo2M2M")]
    pub fn nearest_node(&self) -> u32 {
        let mut best = 0;
        for i in 1..3 {
            if self.weights[i] > self.weights[best] {
                best = i;
            }
        }
        self.nodes[best]
    }

    /// Copy the value at [`Self::nearest_node`] onto this standard node.
    /// Use for parcel keys and masks. All values, including zero, are copied
    /// verbatim. The input must have one entry per native vertex in node order.
    #[doc(alias = "SUMA_M2M_interpolate")]
    pub fn nearest_to_std<T: Copy>(&self, values: &[T]) -> Result<T> {
        self.check_len(values.len())?;
        Ok(values[self.nearest_node() as usize])
    }
}

// For a radial hit, express the direction in the basis of the three native
// vectors. Normalize the three coefficients to put the hit in the face plane.
fn intersect(ray: V, [a, b, c]: [V; 3]) -> Option<V> {
    let volume = dot(a, cross(b, c));
    if volume.abs() < 1e-12 {
        return None;
    }
    let w = [
        dot(ray, cross(b, c)),
        dot(ray, cross(c, a)),
        dot(ray, cross(a, b)),
    ]
    .map(|x| x / volume);
    if w.iter().any(|x| *x < -1e-10) {
        return None;
    }
    let w = w.map(|x| x.max(0.));
    let sum = w.iter().sum::<f64>();
    (sum > 0.).then(|| w.map(|x| x / sum))
}

// Each cube face is a perspective grid. Project native triangle bounds to
// candidate cells. The final ray test uses the original 3D triangle.
const SIDE: usize = 128;
fn cell(x: f64) -> usize {
    (((x + 1.) * 0.5 * SIDE as f64) as usize).min(SIDE - 1)
}
fn project(p: V, k: usize) -> [f64; 2] {
    [p[(k + 1) % 3] / p[k].abs(), p[(k + 2) % 3] / p[k].abs()]
}
fn index(face: usize, x: usize, y: usize) -> usize {
    (face * SIDE + y) * SIDE + x
}

/// Intersect each target ray with sphere.reg using [`suma_sphere_center`].
/// Use [`map_surface_with_center`] for [`extrema_sphere_center`] or a known center.
/// Assumes a closed, densely tessellated spherical registration without folds.
/// Returns one row per standard point, in target order. Errors on open or
/// non-manifold edges, an invalid center or direction, or a missed triangle.
/// The sphere must already be registered. The fit does not detect folds.
///
/// The rows already contain the IDs and weights exposed by SUMA_MorphInfo2M2M.
/// They retain face order. Use [`MapRow::nearest_node`] for SUMA's first slot
/// or import [`MapRows`] to map the complete surface and data column.
#[doc(alias = "MapIcosahedron")]
#[doc(alias = "SUMA_MapSurface")]
#[doc(alias = "SUMA_MorphInfo2M2M")]
pub fn map_surface(target: &Icosahedron, sphere: &SurfaceMesh) -> Result<Vec<MapRow>> {
    map_surface_with_center(target, sphere, suma_sphere_center(sphere)?)
}

/// Like [`map_surface`], using a supplied registration-sphere center in
/// GIfTI RAS millimeters. Pass [`extrema_sphere_center`] for the previous fit.
/// The standard grid defines directions and remains centered at the origin.
/// The caller must choose a point inside the registered sphere.
pub fn map_surface_with_center(
    target: &Icosahedron,
    sphere: &SurfaceMesh,
    center: [f64; 3],
) -> Result<Vec<MapRow>> {
    let xyz = centered_sphere(sphere, center)?;
    map_rays(
        target.points.iter().map(|p| p.map(f64::from)),
        &xyz,
        sphere.topology().faces(),
    )
}

/// Sample categorical data on a standard mesh at every native vertex.
///
/// Supply one label per standard point in [`linear_icosahedron`] order and
/// the destination's registered sphere in GIfTI RAS. This independently
/// queries the radially projected standard faces from each native direction.
/// The corner with the largest barycentric weight wins (first on ties).
/// Output follows the destination's native order. Native → standard → native
/// resampling is lossy, especially for small ROIs.
///
/// To reuse the lookup across masks, pass standard vertex IDs as `values`.
/// Rejects length mismatches, invalid standard faces or points, a malformed
/// destination sphere, or a ray with no hit.
pub fn nearest_from_std<T: Copy>(
    standard: &Icosahedron,
    native_sphere: &SurfaceMesh,
    values: &[T],
) -> Result<Vec<T>> {
    if values.len() != standard.points.len() {
        return Err(Error::LengthMismatch {
            what: "standard vertex data".into(),
            expected: standard.points.len(),
            found: values.len(),
        });
    }
    Ok(map_from_std(standard, native_sphere)?
        .into_iter()
        .map(|row| values[row.nearest_node() as usize])
        .collect())
}

/// Barycentrically interpolate a continuous standard field onto a native sphere.
///
/// Supply one scalar per standard vertex in [`linear_icosahedron`] order.
/// Returns one value per native vertex. For binary ROI recovery, keep
/// intermediate values continuous and threshold only the final result.
pub fn interpolate_from_std(
    standard: &Icosahedron,
    native_sphere: &SurfaceMesh,
    values: &[f32],
) -> Result<Vec<f32>> {
    if values.len() != standard.points.len() {
        return Err(Error::LengthMismatch {
            what: "standard vertex data".into(),
            expected: standard.points.len(),
            found: values.len(),
        });
    }
    map_from_std(standard, native_sphere)?
        .iter()
        .map(|row| row.interpolate(values).map(|v| v as f32))
        .collect()
}

/// Build reusable rows that sample the radially projected standard grid
/// at every vertex of a native registered sphere in GIfTI RAS. Each row
/// indexes the standard points. The order follows the native sphere.
/// The native sphere uses [`suma_sphere_center`]. To override it, use
/// [`map_from_std_with_center`]. See [`nearest_from_std`] for mesh requirements.
pub fn map_from_std(standard: &Icosahedron, native_sphere: &SurfaceMesh) -> Result<Vec<MapRow>> {
    map_from_std_with_center(standard, native_sphere, suma_sphere_center(native_sphere)?)
}

/// Like [`map_from_std`], with the native sphere center in GIfTI RAS mm.
/// Use the same center as [`map_surface_with_center`] for this subject.
pub fn map_from_std_with_center(
    standard: &Icosahedron,
    native_sphere: &SurfaceMesh,
    center: [f64; 3],
) -> Result<Vec<MapRow>> {
    let points = standard
        .points
        .iter()
        .map(|p| {
            let v = p.map(f64::from);
            let len = dot(v, v).sqrt();
            if !len.is_finite() || len == 0. {
                return Err(invalid("standard", "invalid spherical direction"));
            }
            Ok(v.map(|x| (100. * x / len) as f32))
        })
        .collect::<Result<Vec<_>>>()?;
    let mesh = SurfaceMesh::from_triangles(points, standard.faces.clone())?;
    // The standard vertices were just projected about the origin.
    // The supplied center applies only to the native registration.
    let source = centered_sphere(&mesh, [0.; 3])?;
    let directions = centered_sphere(native_sphere, center)?;
    map_rays(directions.into_iter(), &source, mesh.topology().faces())
}

fn centered_sphere(sphere: &SurfaceMesh, ctr: V) -> Result<Vec<V>> {
    check_center(sphere, ctr)?;
    if sphere
        .topology()
        .edges()
        .iter()
        .any(|edge| edge.faces.len() != 2)
    {
        return Err(invalid(
            "sphere",
            "expected a closed sphere with two faces per edge",
        ));
    }
    let mut xyz: Vec<_> = sphere.vertices().iter().map(|p| p.map(f64::from)).collect();
    for p in &mut xyz {
        *p = sub(*p, ctr)
    }
    Ok(xyz)
}

// All rays and source faces use the same origin. The caller validates
// connectivity and keeps the two directions of transfer distinct.
fn map_rays(rays: impl Iterator<Item = V>, xyz: &[V], faces: &[[u32; 3]]) -> Result<Vec<MapRow>> {
    let mut grid = vec![Vec::new(); 6 * SIDE * SIDE];
    for &nodes in faces {
        let tri = nodes.map(|i| xyz[i as usize]);
        for k in 0..3 {
            if !tri.iter().all(|p| p[k] * tri[0][k] > 0.) {
                continue;
            }
            let face = 2 * k + usize::from(tri[0][k] < 0.);
            let uv = tri.map(|p| project(p, k));
            let bounds = |axis: usize| {
                let v = uv.map(|q| q[axis]);
                (
                    v.into_iter().fold(f64::INFINITY, f64::min),
                    v.into_iter().fold(f64::NEG_INFINITY, f64::max),
                )
            };
            let (l, r) = bounds(0);
            let (b, t) = bounds(1);
            if l > 1. || r < -1. || b > 1. || t < -1. {
                continue;
            }
            for y in cell(b)..=cell(t) {
                for x in cell(l)..=cell(r) {
                    grid[index(face, x, y)].push(nodes);
                }
            }
        }
    }
    rays.enumerate()
        .map(|(id, ray)| {
            if !ray.iter().all(|x| x.is_finite()) || ray == [0.; 3] {
                return Err(invalid("target", format!("invalid direction at node {id}")));
            }
            let k = (0..3)
                .max_by(|&i, &j| ray[i].abs().total_cmp(&ray[j].abs()))
                .unwrap();
            let face = 2 * k + usize::from(ray[k] < 0.);
            let [x, y] = project(ray, k).map(cell);
            let hit = |&nodes: &[u32; 3]| {
                let weights = intersect(ray, nodes.map(|i| xyz[i as usize]))?;
                Some(MapRow {
                    nodes,
                    weights,
                    source_count: xyz.len(),
                })
            };
            grid[index(face, x, y)]
                .iter()
                .find_map(hit)
                .or_else(|| faces.iter().find_map(hit))
                .ok_or_else(|| invalid("sphere", format!("no native triangle for target {id}")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn target_order() {
        for ld in [1, 4, 12, 30, 60] {
            let target = linear_icosahedron(ld).unwrap();
            assert_eq!(target.points.len(), 10 * ld * ld + 2);
            assert_eq!(target.faces.len(), 20 * ld * ld);
            for face in &target.faces {
                let [a, b, c] = face.map(|v| target.points[v as usize].map(f64::from));
                assert!(dot(a, cross(b, c)) > 0., "{ld} {face:?}");
            }
        }
    }
    #[test]
    fn radial_weights() {
        let tri = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        assert_eq!(intersect([1., 1., 2.], tri), Some([0.25, 0.25, 0.50]));
        assert_eq!(intersect([0., 0., -1.], tri), None);
        assert_eq!(intersect([1., 0., 0.], tri), Some([1., 0., 0.]));
    }

    #[test]
    fn bulk_mapping_keeps_target_order_and_checks_source_length() {
        let row = MapRow {
            nodes: [2, 0, 1],
            weights: [0.25, 0.25, 0.5],
            source_count: 3,
        };
        let rows = [
            row,
            MapRow {
                weights: [1., 0., 0.],
                ..row
            },
        ];
        let xyz = [[4., 0., 0.], [0., 4., 0.], [0., 0., 4.]];
        assert_eq!(rows.positions_to_std(&xyz).unwrap(), [[1., 2., 1.], xyz[2]]);
        assert_eq!(rows.interpolate_to_std(&[8., 4., 0.]).unwrap(), [4., 0.]);
        assert!(rows.positions_to_std(&xyz[..2]).is_err());
        assert!(rows.interpolate_to_std(&[0.; 4]).is_err());
    }

    #[test]
    fn map_dataset_in_vertex_order_preserves_column_identity_and_timing() -> Result<()> {
        use crate::column::{ColumnRange, RecordedRange};
        use crate::dataset::ParentIds;
        use crate::stat::{StatKind, StatSpec};

        let first = MapRow {
            nodes: [2, 0, 1],
            weights: [0.25, 0.25, 0.5],
            source_count: 3,
        };
        let rows = [
            first,
            MapRow {
                weights: [1., 0., 0.],
                ..first
            },
        ];
        let data = Dataset::indexed(
            DatasetKind::TimeSeries,
            Domain::Surface(SurfaceDomain::new(None, 3)?),
            vec![2, 0],
            vec![
                DataColumn::new(
                    "signal",
                    ColumnRole::TimePoint,
                    ColumnData::Float32(vec![8., 4.]),
                )?
                .with_units(Some("percent".into()))
                .with_recorded_range(Some(RecordedRange {
                    range: ColumnRange::new(4., 8.)?,
                    min_sample: Some(0),
                    max_sample: Some(2),
                })),
                DataColumn::new(
                    "z",
                    ColumnRole::Statistic,
                    ColumnData::Float64(vec![2., -4.]),
                )?
                .with_stat(Some(StatSpec::new(StatKind::Zscore, &[], 0.0))),
            ],
        )?
        .with_time_step_seconds(Some(1.25))?
        .with_time_start_seconds(Some(2.))?
        .with_parent_ids(ParentIds {
            self_id: Some("native".into()),
            ..Default::default()
        });
        let out = rows.interpolate_dataset_to_std(&data)?;
        assert_eq!(out.domain(), &Domain::Surface(SurfaceDomain::new(None, 2)?));
        assert!(!out.is_sparse());
        assert_eq!(out.parent_ids(), &ParentIds::default());
        assert_eq!(out.kind(), data.kind());
        assert_eq!(out.time_step_seconds(), Some(1.25));
        assert_eq!(out.time_start_seconds(), Some(2.));
        let signal = out.column_at(0)?;
        assert_eq!(signal.label(), "signal");
        assert_eq!(signal.units(), Some("percent"));
        assert!(signal.range_report().recorded.is_none());
        assert_eq!(
            signal.values(),
            &ColumnData::Float64(rows.interpolate_to_std(&[4., 0., 8.])?)
        );
        let z = out.column_at(1)?;
        assert_eq!(z.role(), &ColumnRole::Statistic);
        assert_eq!(z.stat(), data.column_at(1)?.stat());
        assert_eq!(z.values(), &ColumnData::Float64(vec![-0.5, 2.]));
        Ok(())
    }

    #[test]
    fn nearest_dataset_keeps_keys_and_uses_one_winner_for_all_columns() -> Result<()> {
        use crate::labels::{LabelEntry, LabelTable};
        let table = LabelTable::new(vec![LabelEntry {
            key: i64::MAX,
            name: "parcel".into(),
            rgba: Some([0., 0.5, 1., 1.]),
        }])?;
        let data = Dataset::indexed(
            DatasetKind::Label,
            Domain::Surface(SurfaceDomain::new(None, 3)?),
            vec![2, 0],
            vec![
                DataColumn::new(
                    "parcel",
                    ColumnRole::Label,
                    ColumnData::Int64(vec![i64::MAX, -3]),
                )?
                .with_label_table(Some(table.clone())),
                DataColumn::new(
                    "mask",
                    ColumnRole::Mask,
                    ColumnData::UInt32(vec![0, u32::MAX]),
                )?,
                DataColumn::new(
                    "signal",
                    ColumnRole::Generic,
                    ColumnData::Float32(vec![9., -8.]),
                )?,
            ],
        )?;
        let row = MapRow {
            nodes: [2, 0, 1],
            weights: [0.5, 0.5, 0.],
            source_count: 3,
        };
        let rows = [
            row,
            MapRow {
                weights: [0., 0., 1.],
                ..row
            },
            MapRow {
                weights: [0., 1., 0.],
                ..row
            },
            row,
        ];
        let out = rows.nearest_dataset_to_std(&data)?;
        assert_eq!(out.kind(), &DatasetKind::Label);
        assert_eq!(out.domain().sample_count(), 4);
        assert!(!out.is_sparse());
        let labels = out.column_at(0)?;
        assert_eq!(labels.label(), "parcel");
        assert_eq!(labels.role(), &ColumnRole::Label);
        assert_eq!(labels.label_table(), Some(&table));
        assert_eq!(
            labels.values(),
            &ColumnData::Int64(vec![i64::MAX, 0, -3, i64::MAX])
        );
        assert_eq!(
            out.column_at(1)?.values(),
            &ColumnData::UInt32(vec![0, 0, u32::MAX, 0])
        );
        assert_eq!(
            out.column_at(2)?.values(),
            &ColumnData::Float32(vec![9., 0., -8., 9.])
        );
        assert!(rows.interpolate_dataset_to_std(&data).is_err());
        Ok(())
    }

    #[test]
    fn nearest_dataset_checks_domain_and_values() -> Result<()> {
        use crate::domain::VolumeDomain;
        let row = MapRow {
            nodes: [0, 1, 2],
            weights: [0.1, 0.25, 0.65],
            source_count: 3,
        };
        let domain = Domain::Surface(SurfaceDomain::new(None, 3)?);
        let label = DataColumn::new("id", ColumnRole::Label, ColumnData::Int32(vec![1, 2, 0]))?;
        let data = Dataset::dense(DatasetKind::Label, domain.clone(), vec![label.clone()])?;
        assert_eq!(
            [row].nearest_dataset_to_std(&data)?.column_at(0)?.values(),
            &ColumnData::Int32(vec![0])
        );
        assert!([
            row,
            MapRow {
                source_count: 4,
                ..row
            }
        ]
        .nearest_dataset_to_std(&data)
        .is_err());
        let volume = Domain::Volume(VolumeDomain::new(None, [3, 1, 1], None)?);
        let text = DataColumn::new(
            "name",
            ColumnRole::Generic,
            ColumnData::Text(vec!["abc".into(); 3]),
        )?;
        let indices = DataColumn::new(
            "nodes",
            ColumnRole::NodeIndex,
            ColumnData::Int32(vec![0, 1, 2]),
        )?;
        for invalid in [
            Dataset::dense(DatasetKind::Label, volume, vec![label])?,
            Dataset::dense(DatasetKind::Scalar, domain.clone(), vec![text])?,
            Dataset::dense(DatasetKind::Scalar, domain, vec![indices])?,
        ] {
            assert!([row].nearest_dataset_to_std(&invalid).is_err());
        }
        Ok(())
    }

    #[test]
    fn dataset_mapping_rejects_incompatible_inputs() -> Result<()> {
        use crate::domain::VolumeDomain;
        let row = MapRow {
            nodes: [0, 1, 2],
            weights: [0.25, 0.25, 0.5],
            source_count: 3,
        };
        let domain = Domain::Surface(SurfaceDomain::new(None, 3)?);
        let col = DataColumn::new(
            "x",
            ColumnRole::Generic,
            ColumnData::Float32(vec![1., 2., 3.]),
        )?;
        let data = Dataset::dense(DatasetKind::Scalar, domain.clone(), vec![col.clone()])?;
        assert_eq!(
            [row]
                .interpolate_dataset_to_std(&data)?
                .column_at(0)?
                .values()
                .get_f64(0),
            Some(2.25)
        );
        assert!([
            row,
            MapRow {
                source_count: 4,
                ..row
            }
        ]
        .interpolate_dataset_to_std(&data)
        .is_err());
        let volume = Domain::Volume(VolumeDomain::new(None, [3, 1, 1], None)?);
        let mask = DataColumn::new("mask", ColumnRole::Mask, ColumnData::Int32(vec![1, 0, 1]))?;
        let text = DataColumn::new(
            "text",
            ColumnRole::Generic,
            ColumnData::Text(vec!["a".into(); 3]),
        )?;
        for invalid in [
            Dataset::dense(DatasetKind::Scalar, volume, vec![col.clone()])?,
            Dataset::dense(DatasetKind::Label, domain.clone(), vec![col.clone()])?,
            Dataset::dense(DatasetKind::Scalar, domain.clone(), vec![col.clone(), mask])?,
            Dataset::dense(DatasetKind::Scalar, domain, vec![col, text])?,
        ] {
            assert!([row].interpolate_dataset_to_std(&invalid).is_err());
        }
        Ok(())
    }

    #[test]
    fn same_row_for_geometry_data_and_parcels() {
        let row = MapRow {
            nodes: [2, 0, 1],
            weights: [0.25, 0.25, 0.5],
            source_count: 3,
        };
        assert_eq!(
            row.position_to_std(&[[4., 0., 0.], [0., 4., 0.], [0., 0., 4.]])
                .unwrap(),
            [1., 2., 1.]
        );
        assert_eq!(row.interpolate_to_std(&[8., 4., 0.]).unwrap(), 4.);
        assert_eq!(row.nearest_node(), 1);
        assert_eq!(row.nearest_to_std(&[7, i32::MAX, 7]).unwrap(), i32::MAX);
        assert_eq!(row.nearest_to_std(&[7, 0, 7]).unwrap(), 0);
        let tie = MapRow {
            weights: [0.5, 0.5, 0.],
            ..row
        };
        assert_eq!(tie.nearest_to_std(&[0, 1, -5]).unwrap(), -5);
        assert!(row.nearest_to_std(&[1]).is_err());
        assert!(row.position_to_std(&[]).is_err());
        assert!(row.interpolate_to_std(&[0.; 4]).is_err());
    }

    #[test]
    fn suma_sampling_matches_reference_groups() {
        // z_rand_order on fsaverage5. The tied scores at 1231/1232 fall
        // on opposite sides of a four-point sample boundary.
        let order = suma_sample_order(10242, 2000);
        assert_eq!(
            &order[..8],
            &[6960, 9146, 6603, 6377, 7729, 5404, 3968, 5597]
        );
        assert_eq!(&order[1231..1233], &[4315, 35]);
        // A second boundary tie at LD 120 exercises the insertion pass.
        let order = suma_sample_order(144002, 2000);
        assert_eq!(&order[859..861], &[25851, 100653]);
    }

    #[test]
    fn suma_medians_are_taken_in_dicom_before_returning_ras() {
        // For nine vertices the seeded groups are [6,1,5,7] and [2,3,8,0].
        // Their centers in RAS are (0,0,0) and (1,2,3). The upper medians
        // in DICOM pick the smaller RAS X/Y and the larger RAS Z.
        let points = vec![
            [1., 2., 13.],
            [0., 10., 0.],
            [11., 2., 3.],
            [1., 12., 3.],
            [0., -10., 0.],
            [0., 0., 10.],
            [10., 0., 0.],
            [-10., 0., 0.],
            [-9., 2., 3.],
        ];
        let mesh =
            SurfaceMesh::from_triangles(points, (1..8).map(|i| [0, i, i + 1]).collect()).unwrap();
        assert_eq!(suma_sphere_center(&mesh).unwrap(), [0., 0., 3.]);
    }

    #[test]
    fn center_override_in_both_directions() {
        let grid = linear_icosahedron(4).unwrap();
        let center = [8., -12., 3.];
        let mut points: Vec<[f32; 3]> = grid
            .points
            .iter()
            .map(|p| {
                let len = dot(p.map(f64::from), p.map(f64::from)).sqrt();
                std::array::from_fn(|i| (100. * f64::from(p[i]) / len + center[i]) as f32)
            })
            .collect();
        // Displace one extremum so the two estimators are distinguishable.
        points
            .iter_mut()
            .max_by(|a, b| a[0].total_cmp(&b[0]))
            .unwrap()[0] += 0.01;
        let mesh = SurfaceMesh::from_triangles(points, grid.faces.clone()).unwrap();
        let fit = suma_sphere_center(&mesh).unwrap();
        for k in 0..3 {
            assert!((fit[k] - center[k]).abs() < 1e-5);
        }
        for map in [map_surface_with_center, map_from_std_with_center] {
            let rows = map(&grid, &mesh, center).unwrap();
            for (i, row) in rows.iter().enumerate() {
                assert_eq!(row.nearest_node() as usize, i);
            }
            assert!(map(&grid, &mesh, [f64::NAN, 0., 0.]).is_err());
            assert!(map(&grid, &mesh, [0., 0., 1000.]).is_err());
            let shifted = map(&grid, &mesh, [40., 0., 0.]).unwrap();
            assert!(shifted
                .iter()
                .enumerate()
                .any(|(i, row)| row.nearest_node() as usize != i));
        }
        let extrema = extrema_sphere_center(&mesh).unwrap();
        assert_ne!(fit, extrema);
        for (default, explicit, previous) in [
            (
                map_surface(&grid, &mesh),
                map_surface_with_center(&grid, &mesh, fit),
                map_surface_with_center(&grid, &mesh, extrema),
            ),
            (
                map_from_std(&grid, &mesh),
                map_from_std_with_center(&grid, &mesh, fit),
                map_from_std_with_center(&grid, &mesh, extrema),
            ),
        ] {
            let (default, explicit, previous) =
                (default.unwrap(), explicit.unwrap(), previous.unwrap());
            assert_eq!(default.len(), explicit.len());
            for (a, b) in default.iter().zip(explicit) {
                assert_eq!(a.nodes(), b.nodes());
                assert_eq!(a.weights(), b.weights());
            }
            assert!(default
                .iter()
                .zip(previous)
                .any(|(a, b)| a.weights() != b.weights()));
        }
    }

    #[test]
    fn suma_rejects_coplanar_samples() {
        let mesh = SurfaceMesh::from_triangles(
            vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [1., 1., 0.],
                [0., 1., 0.],
                [0.5, 0.5, 0.],
            ],
            vec![[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]],
        )
        .unwrap();
        assert!(suma_sphere_center(&mesh).is_err());
    }

    #[test]
    fn translated_sphere_preserves_node_ids() {
        let t = linear_icosahedron(1).unwrap();
        let mut points = t.points.clone();
        for p in &mut points {
            p[0] += 10.;
        }
        let mesh = SurfaceMesh::from_triangles(points, t.faces.clone()).unwrap();
        let rows = map_surface(&t, &mesh).unwrap();
        assert_eq!(rows.len(), 12);
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row.nearest_node() as usize, i);
            assert!((row.weights().iter().sum::<f64>() - 1.).abs() < 1e-12);
        }
    }

    #[test]
    fn label_transfer_to_a_different_native_domain() {
        let standard = linear_icosahedron(1).unwrap();
        let fine = linear_icosahedron(3).unwrap();
        let shifted = fine
            .points
            .iter()
            .map(|p| {
                let v = p.map(f64::from);
                let len = dot(v, v).sqrt();
                std::array::from_fn(|i| [12., -4., 23.][i] + (100. * v[i] / len) as f32)
            })
            .collect();
        let native = SurfaceMesh::from_triangles(shifted, fine.faces).unwrap();
        let mut codes = [0; 12];
        codes[2] = i32::MAX;
        codes[5] = -13;
        let projected = nearest_from_std(&standard, &native, &codes).unwrap();
        assert_eq!(projected.len(), 92);
        assert_eq!(&projected[..12], &codes);
        assert!(projected[12..].contains(&i32::MAX));
        assert!(projected.iter().all(|x| codes.contains(x)));
        let rows = map_surface(&standard, &native).unwrap();
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row.nearest_to_std(&projected).unwrap(), codes[i]);
        }
        assert!(nearest_from_std(&standard, &native, &codes[1..]).is_err());
        let mut roi = [0.0; 12];
        roi[2] = 1.0;
        let field = interpolate_from_std(&standard, &native, &roi).unwrap();
        assert_eq!(field.len(), native.vertices().len());
        assert!((field[2] - 1.).abs() < 1e-5);
        assert!(field.iter().all(|v| (0.0..=1.0).contains(v)));
        assert!(field.iter().any(|v| *v > 0.1 && *v < 0.9));
        assert!(interpolate_from_std(&standard, &native, &roi[1..]).is_err());
        let constant = interpolate_from_std(&standard, &native, &[1.; 12]).unwrap();
        assert_eq!(constant, vec![1.; field.len()]);
        let mut broken = standard.clone();
        broken.faces[0][1] = 999;
        assert!(nearest_from_std(&broken, &native, &codes).is_err());
        broken.points[0] = [0.; 3];
        assert!(nearest_from_std(&broken, &native, &codes).is_err());
    }

    #[test]
    fn invalid_inputs() {
        assert!(linear_icosahedron(0).is_err());
        assert!(linear_icosahedron(257).is_err());
        let mut t = linear_icosahedron(1).unwrap();
        let open = SurfaceMesh::from_triangles(t.points.clone(), t.faces[1..].to_vec()).unwrap();
        assert!(map_surface(&t, &open).is_err());
        let mesh = SurfaceMesh::from_triangles(t.points.clone(), t.faces.clone()).unwrap();
        t.points[0] = [0.; 3];
        assert!(map_surface(&t, &mesh).is_err());
    }
}
