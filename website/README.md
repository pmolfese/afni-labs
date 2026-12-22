# AFNI Labs · Neuroimaging with AFNI functions in Rust

[Open the interactive guide](https://pmolfese.github.io/afni-labs/). The website
uses browser snapshots. The volumes contain only reduced brain data. The
surface lessons include recoverable full-precision cortical coordinates and
measurements. Treat these as personal anatomy. The original SUMA files and
all local imaging fixtures are excluded from the repository and GitHub Pages.

For an offline copy, open [index.html](index.html) in a browser. All lessons, plots and API entries
work offline. For a consistent browser storage location, run this command
from the `afni-labs/website` folder and visit <http://127.0.0.1:8421/>.

```sh
python3 -m http.server 8421 --bind 127.0.0.1
```

- **Field guide** pairs calls in AFNI C and Rust. Switch between HEAD/BRIK,
  NIfTI, NIML and GIfTI, then follow a selected sub-brick or its FDR curve. Lessons 4–6 compare raw time series,
  Pearson and Spearman correlations, and two-sided t probabilities.
  Lessons 7–9 cover [masking](index.html#lesson-7),
  [automasking](index.html#lesson-8) and [detrending](index.html#lesson-9).
  Lessons 10–12 cover [surface data](index.html#lesson-10),
  [mesh correspondence](index.html#lesson-11) and [vertex searches](index.html#lesson-12).
  [Lesson 13](index.html#lesson-13) follows MapIcosahedron from a native
  registered sphere to standard-mesh coordinates, thickness and parcel keys.
  [Compare subjects](index.html#lesson-13-subjects) shows how registration
  affects the correspondence between two left hemispheres.
  [Lesson 14](index.html#lesson-14) links three anatomical slices to one
  crosshair and compares cardinal and oblique IJK, DICOM and RAS readouts.
  [Lesson 15](index.html#lesson-15) compares AFNI, FSL and NiPy using the
  original HEAD and a pure NIfTI export of the same volume.
  The C and Rust panels include imports and complete main functions.
  Coordinate readouts use the same header matrices as the runnable examples.
- **API map** starts with the [THD index](index.html#thd). It pairs 89 reviewed
  C operations with Rust paths and lists 1,067 source names in total.
  Select All THD functions to see every entry. Source only means no mapping
  has been reviewed here. Filter by C filename or search a symbol. The
  [SUMA surfaces](index.html#suma) tab connects 22 C entries to Rust workflows.
  Other tabs search Rustdoc aliases and Rust declarations. Try `THD_open_dataset`,
  `DSET_NVOX` or `THD_fdrcurve_zval`. A search alias can describe a workflow.
  Check the return type and units before porting a call.
- **Naming decisions** records six agreed names in context. Choices and notes use
  browser storage for the current origin. File URLs and different server
  addresses can have separate storage. Download the Markdown review to keep
  a copy or share it. No notes are sent anywhere or applied to Rust code.

The input selector in Lessons 1–2 includes Subject A’s one-frame HEAD and NIfTI.
Lessons 7–8 start with a 3 mm brain formed by averaging 3 × 3 × 3 blocks and
rounding to multiples of four (64 possible intensities). The brain has already been masked. Choose
**Phantom** to repeat the controlled island and hole examples below.
Time series and statistical examples use independent data with the required
frames, statistics and metadata.

## Run the examples

The guide's Cargo project uses the crates in `../crates`. The code panels include imports and main functions. Run copied code
from this folder so fixture paths resolve correctly. The files under
`examples/` accept command-line arguments for use with different inputs.
The interactive guide needs no local fixtures. To run the command-line
examples with `fixtures/` paths, generate the phantom below or supply your
own compatible files as described in [Data sources](#data-sources).

```sh
python3 tools/phantom.py
data=../crates/afni-io/tests/data
cargo run --locked --example dataset -- "$data/volume/timeseries+orig.HEAD[2,0]"
cargo run --locked --example dataset -- "$data/surface/sparse_asc.gii.dset" 42
cargo run --locked --example fdr -- "$data/volume/fdr+orig.HEAD[1,0,1]" 2.5
cargo run --locked --example series -- "$data/surface/ts_groups.niml.dset" 28
cargo run --locked --example ttest -- 23 2.5
cargo run --locked --example mask -- fixtures/phantom.nii 60 150
cargo run --locked --example automask -- fixtures/phantom.nii 0.5 1
cargo run --locked --example detrend -- "$data/surface/ts_groups.niml.dset" 28 1 1
```

The sparse file has 11 stored rows on a 42-node mesh. Passing 42 gives Rust
the full spatial domain. In the FDR example, the two F bricks give the same
q-value (about 0.17759), with a T brick (about 0.019897) between them.
AFNI's `THD_fdrcurve_zval` gives z(q). The C example converts it to q, while
the Rust method returns an optional q-value.

To compare against AFNI, compile [dataset.c](examples/dataset.c),
[fdr.c](examples/fdr.c), [series.c](examples/series.c) and [ttest.c](examples/ttest.c) using the include paths and link libraries from
your AFNI build for a program using `mrilib.h` and `libmri`. Pass the four
resulting binaries to the check in that order.

```sh
cargo build --locked --examples
python3 tools/compare.py /path/to/dataset-c /path/to/fdr-c /path/to/series-c /path/to/ttest-c
```

The check compares counts, labels and the first scaled value of each brick
on seven fixtures with and without a selector. It also compares q-values
at five thresholds, the original 40 values in each of the 42 rows,
Pearson and Spearman correlations against row 5, and 20 two-sided t-test
cases. Floating-point comparisons use an absolute tolerance of 0.000001.
The series lesson uses the original data for both charts. Preparing a
series demonstrates its dimensions separately from the correlation inputs.

## Masking, automasking and detrending

Both mask lessons start with Subject A at 3 mm,
a 64³ grid generated by [tools/mask_brain.py](tools/mask_brain.py).
Choose **Phantom** for a synthetic NIfTI volume
generated by [tools/phantom.py](tools/phantom.py). The unscaled float data
have integer intensities, a brightness gradient, a disconnected island
and two enclosed dark pockets. Slice 12 shows all three features.
The images use array order with i increasing to the right and j downward.
Inspect a voxel by clicking any panel or focusing the input and using the
arrow keys. The slice count is local. The counts beneath the code cover
all 262,144 brain-grid voxels or 55,296 phantom voxels.

* **Mask** takes an inclusive lower and upper bound on frame 0.
  Zero is always excluded. Pass 1 and 0 for all nonzero values. Scaled
  integers have additional rounding rules in AFNI.
* **Automask** takes a clip fraction and a gradual flag (0 or 1). The
  three panels show input, final binary mask and their product. The
  diagnostics report the histogram clip level, initial voxel count and
  threshold range. Cleanup can remove islands and fill enclosed holes.
* **Detrend** takes a stored row (0–41), polynomial degree (0–3) and
  drift flag (0 or 1). With drift enabled the input adds 6u + 8u² where
  u = (t − 20) / 20 and t is the zero-based time index. The fitted trend
  equals the input minus the Rust residual. For each input the residual
  plot keeps the same vertical scale across all four polynomial degrees.
  RMS is the square root of the mean squared residual.

Compile [mask.c](examples/mask.c), [automask.c](examples/automask.c) and
[detrend.c](examples/detrend.c) with the same AFNI libraries as above.
Check 137 manual masks and 14 automasks per image voxel by voxel, then compare
all 40 residuals in each of 336 detrending cases. The latter allows an
absolute difference of 0.0003 for AFNI float arithmetic and Rust f64
projection on this fixture. The check also verifies the offline data.

```sh
cargo build --locked --examples
python3 tools/processing.py --check --compare /path/to/mask-c /path/to/automask-c /path/to/detrend-c
```

## Surface data, mapping and vertex searches

### Left cortex · std.60

Lessons 10–12 open the left hemisphere from `fixtures/SUMA`.
The smaller ISC dataset in the homepage viewer uses a separate 10,242-node
domain. The cortical lessons use 36,002 vertices and 72,000 triangles.

1. [Read a cortical dataset](index.html#lesson-10). Choose thickness,
   sulcal depth or curvature. Each file has one dense NIML column.
   Click a point to look up its row by vertex ID. The display clips
   the color scale at its endpoints and reports the original value.
2. [Map smoothwm to inflated](index.html#lesson-11). The spec names
   `std.60.lh.smoothwm.gii` as the inflated surface's `LocalDomainParent`.
   The programs also check that all indexed triangles match. Use one NIML
   row for the two positions of each vertex. There is no interpolation
   between surface states. For these GIfTI files, the C example negates
   SUMA's internal X and Y to report the file coordinates shown by Rust.
3. [Search the mesh](index.html#lesson-12-rings). Set View to Mesh and
   Zoom to 6×, then select a direct neighbor to move the seed. Vertex
   31731 has six direct neighbors and 60 neighbors within four rings in
   both states. The counts exclude the seed. The returned ID sets include it.
   Each CLI line begins with the seed ID, followed by the full set.

The [6 mm example](index.html#lesson-12-mm) demonstrates why the algorithm
and surface state both matter. For seed 31731, the C and Rust searches
both reach 35 neighbors on smoothwm. On inflated, SUMA reaches 35.
The Rust shortest-path search also reaches 31884, for 36 total. The browser computes the Rust-style search from the original
edge lengths. Zoom and rotation only affect display.

```sh
lh=fixtures/SUMA/std.60
cargo run --locked --example surface_data -- "$lh.lh.smoothwm.gii" "$lh.lh.thickness.niml.dset"
cargo run --locked --example cortical_map -- "$lh.teaching_lh.spec" "$lh.lh.thickness.niml.dset"
cargo run --locked --example vertex_search -- "$lh.lh.smoothwm.gii" rings 4 31731
cargo run --locked --example vertex_search -- "$lh.lh.inflated.gii" mm 6 31731
```

[cortical_map.c](examples/cortical_map.c) and [cortical_map.rs](examples/cortical_map.rs)
print the ID, row, scalar, smoothwm XYZ and inflated XYZ for every vertex.
Build the C programs with the SUMA flags described below. Compare all three
datasets, both geometries, selected rings and the 6 mm case with the local build.

```sh
cargo build --locked --examples
python3 tools/cortical.py --check --compare /path/to/cortical_map-c /path/to/vertex_search-c
```

[tools/cortical.py](tools/cortical.py) packs the Rust coordinates, values,
row indices and shared GIfTI faces into `cortical-data.js` for offline use.
It checks the two row-major little-endian GIfTI files against the Rust
output. The snapshot contains actual cortical geometry and measurements.
The GIfTI and NIML files remain local.

### Icosahedron · 42 nodes

Choose Icosahedron in the Mesh menu for the smaller examples.
Drag either mesh to rotate the view. Select a vertex on the mesh or use
the controls above it. The two panels show the code for your selection.
The command-line examples below print all rows, state pairs or seeds,
except for `nearest`, which accepts one XYZ point.

* **Surface data** opens a 42-vertex GIfTI mesh and a separate NIML or
  GIfTI dataset. In the sparse examples, vertex 8 has row 2 and vertex 7
  has no row. In Rust, pass 42 as `node_count`. The dense fallback in
  `SUMA_GetNodeRow_FromNodeIndex_s` needs the maximum index, 41.
  The viewer uses the GIfTI file coordinates returned by `read_surface`.
  SUMA reverses X and Y on loading this particular GIfTI mesh.
  The vertex IDs, connectivity and distances are unchanged.
* **Mesh mapping** checks the spec's `LocalDomainParent` and identical
  indexed triangles on the two FreeSurfer ASCII states. Vertex 8 keeps
  its data even though vertex 10 is now closest to its previous position.
  This example assumes a shared domain. For unrelated meshes, establish
  correspondence or registration before transferring values.
* **Vertex search** includes the seed in both ring and edge-distance
  results. The C loop adds it to the ring mask. SUMA propagates distances
  in layers and Rust uses Dijkstra's algorithm, so irregular meshes can
  produce different neighborhoods. Nearest XYZ uses `ico.asc` in both
  languages. The 200 mm SUMA search bound covers the example's entire
  mesh and slider range. Rust scans all 42 vertices.

```sh
surf=../crates/afni-io/tests/data/surface
cargo run --locked --example surface_data -- "$surf/ico_ascii.gii" "$surf/sparse_asc.niml.dset"
cargo run --locked --example surface_map -- "$surf/ico_states.spec"
cargo run --locked --example vertex_search -- "$surf/ico_ascii.gii" rings 1
cargo run --locked --example vertex_search -- "$surf/ico_ascii.gii" mm 55
cargo run --locked --example nearest -- "$surf/ico.asc" 35 5 20
```

Build [surface_data.c](examples/surface_data.c), [surface_map.c](examples/surface_map.c),
[vertex_search.c](examples/vertex_search.c) and [nearest.c](examples/nearest.c)
with the standalone SUMA flags and libraries from the `SurfInfo` rule in
`src/SUMA/SUMA_Makefile_NoDev`. Define `SUMA_COMPILED`, put `-ISUMA` before
`-I.` when building from `src`, and link libSUMA and its AFNI dependencies.
Compare four datasets, 42 state pairs, 840 neighborhoods and five XYZ
points with the Rust programs and check the offline snapshot.

```sh
cargo build --locked --examples
python3 tools/surfaces.py --check --compare /path/to/surface_data-c /path/to/surface_map-c /path/to/vertex_search-c /path/to/nearest-c
```

## MapIcosahedron

[Lesson 13](index.html#lesson-13) starts one step upstream of the std.60
examples. It uses the native left hemisphere under `fixtures/SUMA`.
Choose LD 1 to see the original 20 faces. At LD 12, toggle between Flat
faces and Projected sphere. Increase to LD 60, pick a point and zoom 4×.
Changing depth selects the closest available direction to the one you picked.
Vertex numbers belong to a particular grid and can change across depths.

1. **Generate the target.** Divide each original edge into LD segments
   and triangulate the strips. Shared edges reuse the same IDs. The resulting
   sphere has 10 × LD² + 2 vertices and 20 × LD² faces. Reproducing SUMA's
   edge and face traversal preserves the ordering of the standard mesh.
2. **Locate a source face.** The source is the already registered
   `lh.sphere.reg.gii`, with 151,390 native vertices. Cast each target
   direction from the fitted sphere center. Both `map_surface` and
   `map_from_std` now fit the native center with `suma_sphere_center`.
   [Choose a different center](#choose-the-registration-sphere-center)
   to reproduce the earlier mapping. SUMA searches a 3D grid for the
   exact three closest nodes, then tests triangles incident to them. It
   falls back to all faces on a miss. The earlier X-slab search is available
   with `-classic`. These three search seeds can differ from the face
   vertices, and label selection happens only after the face is known.
   The Rust implementation projects triangles to a cube grid to narrow the search and intersects the ray with a 3D triangle.
   The middle diagram unfolds that triangle using its three measured
   edge lengths. Its orange point is the intersection.
3. **Compute a map row.** With the sphere centered at zero, solve
   `[A B C] q = ray` for the three corner vectors. A forward hit has
   nonnegative coefficients. Divide each coefficient by their sum to
   get barycentric weights. Each is the opposite subtriangle's share of
   the face area. The three closest vertices alone need not form the hit face.
4. **Reuse the row.** Sum the three weighted `lh.smoothwm.gii` positions
   for each target, preserving target connectivity. Apply the same weights
   to `lh.thickness.gii.dset`. At LD 60, target 31731 uses native vertices
   40725, 41733 and 41747. The result is about 3.626704 mm. This gives
   the thickness used in the preceding lessons.
5. **Copy labels.** Open [Parcellation](index.html#lesson-13-labels) and try
   **Next boundary**. At LD 60, target 4058 hits native nodes 87997,
   87998 and 87086. Corners A and C both carry 3988703. B has the largest
   weight (0.5964), so the target takes its key 3947700. SUMA moves the
   first maximum-weight corner to slot zero in `SUMA_MorphInfo2M2M`.
   `SUMA_morphDsetToStd(ds, m2m, 1)` copies its value. Rust exposes that
   source ID with `nearest_node()` and copies the original integer with
   `nearest_to_std(keys)?`. Geometry remains weighted in both modes.

The [Rust CLI](examples/map_icosahedron.rs) uses
[`afni_core::icosahedron`](../crates/afni-core/src/icosahedron.rs)
and the afni-io readers. Use `surface_to_core` to validate the native mesh.
`position_to_std`, `interpolate_to_std` and `nearest_to_std` each operate on
one target row and require a dense slice in native node order. The example
reads `lh.aparc.a2009s.annot.niml.dset` with `NimlDataset` to keep the
Int32 column. Its label table contains repeated zero-key padding. The viewer
uses the first definition of zero and displays the source colors with shading.

 The [C CLI](examples/map_icosahedron.c)
calls SUMA directly. Build it with the same SUMA flags as the other surface
examples. Each prints the target ID, three native IDs, three weights,
smoothwm file XYZ and thickness. With `--labels`, the final thickness field
becomes the parcel key, winning native ID and three source keys.
Omit the target ID for all rows.
The Rust CLI can also print a flat target or mapped FreeSurfer ASCII mesh.

```sh
data=fixtures/SUMA
cargo run --locked --example map_icosahedron -- "$data" 60 31731
cargo run --locked --example map_icosahedron -- "$data" 60 --labels 4058
cargo run --locked --example map_icosahedron -- "$data" 60 --target > target/ico60.asc
cargo run --locked --example map_icosahedron -- "$data" 60 --smoothwm > target/lesson60.lh.smoothwm.asc
cargo build --locked --examples
python3 tools/icosahedron.py --check --compare /path/to/map_icosahedron-c
```

To run the original program from a scratch copy of the SUMA directory, use
a fresh output prefix. The full program reads the spec, handles multiple
states and writes new files.

```sh
MapIcosahedron -spec teaching_lh.spec -ld 60 -dset_map lh.thickness.gii.dset -prefix lesson.60.
MapIcosahedron -spec teaching_lh.spec -ld 60 -NN_dset_map lh.aparc.a2009s.annot.niml.dset -prefix parcels.60.
```

The guide covers linear subdivision, a closed, nearly spherical registration
and dense scalars or labels in native order. Registration is an input.
The example omits cut-surface repair, recursive subdivision and
output spec generation. Both implementations use SUMA’s center estimator.
The intersection arithmetic and stored weight precision still differ.

[tools/icosahedron.py](tools/icosahedron.py) verifies the Rust results
against the saved LD 60 `.MI.1D`, smoothwm GIfTI, thickness and
parcellation NIML files. Native ID triples, indexed faces and all 36,002
parcel keys must match exactly. Maximum
absolute weight and thickness errors and Euclidean position errors must
each be below 0.0001. The optional C comparison checks every map row,
winning native ID and parcel key at LD 1, 4, 12, 30 and 60. The offline snapshot includes derived measurements
and geometry and should stay local with the other cortical data.

### October search comparison

In AFNI revision `67fbf5a0e`, the default `SUMA_MapSurface` uses the
node grid introduced in `7d4319c41` and refined in `0dfe45f5b`. Its
spacing estimate is the square root of sphere area per node. The older
X-slab search remains available with `-classic`.

On Subject A's left hemisphere, the default and `-classic` outputs matched
at LD 60 and 141. We compared numeric map rows, the four retained surface
states, thickness and parcel keys. The three node IDs in each map row are
the corners of the intersected face.

Run [the comparison script](tools/check_map_search.py) from the website
directory to compare the numeric map rows, coordinates and triangles of
the four left hemisphere surface states, thickness, parcel keys and node indices.
It uses temporary copies and ignores variable history and metadata.
Omit `--before` to compare the two current modes alone.

```sh
python3 tools/check_map_search.py /path/to/MapIcosahedron --before /path/to/older/MapIcosahedron
```

### Matching two different meshes

[Match two surfaces](index.html#lesson-13-pair) compares two samplings of
the same left hemisphere. A uses native `lh.smoothwm.gii` and
`lh.sphere.reg.gii` (151,390 vertices). B uses `std.141.lh.inflated.gii`
and `std.141.lh.sphere.reg.gii` (198,812 vertices). Register both to a common
atlas before applying this technique to different subjects.

The [Rust](examples/map_pair.rs) and [C](examples/map_pair.c) examples
build one target and compute a distinct map for each registered sphere.
Each map only applies to geometry in its own source vertex order. After
mapping, both meshes have the same connectivity and standard vertex IDs.
At LD 60, ID 31731 pairs A’s triangle (40725, 41733, 41747) with B’s
(174724, 174628, 174723). Select a neighbor or click either surface to
change both selections. The overlay comes from the single-surface lesson.
It transfers by standard ID after the two meshes have been resampled.

```sh
cargo run --release --locked --example map_pair -- fixtures/SUMA 60 31731
python3 -B tools/pair.py --check --compare /path/to/map_pair-c
```

The comparison checks mapped positions and weights indexed by source ID.
A ray near an edge can select a different adjacent triangle. At LD 60 on B,
664 rows used alternate faces. All mapped XYZ differences were below
0.000036 mm.

### Comparing different subjects

[Compare subjects](index.html#lesson-13-subjects) follows the illustrations
on pages 29–34 of the SUMA teaching slides. It uses the native left
hemispheres of Subject A (151,390 vertices) and the AFNI MNI_N27 reconstruction
(177,828 vertices). [Colin27](https://www.mcgill.ca/bic/neuroinformatics/brain-atlases-human)
combines 27 scans of one individual. It is distinct from Subject A.

1. Select **Original meshes** and color by vertex ID. Each hemisphere has
   its own connectivity and vertex order. Vertex 160000 exists only on B.
2. Select **Sphere only** with shape **Sphere**. Each unregistered
   `lh.sphere.gii` is sampled in the same 36,002 LD 60 directions. The
   color bands line up by construction. The yellow central sulcus masks
   still disagree. At ID 15506, only subject A is inside the mask.
3. Select **Registered sphere**. Each map now samples its own
   `lh.sphere.reg.gii`. Both subjects assign 15506 to the central sulcus.
   Switch to **Inflated** or **Smoothwm** to see two distinct positions
   reconstructed from the two source triangles. The displayed XYZ readout
   always refers to smoothwm in the subject’s GIfTI frame.

The registration is an input produced upstream. We assume the two
FreeSurfer registrations refer to a compatible atlas. Their exact atlas
versions were not independently established. Confirm the atlas, hemisphere
and registration convention before analyzing a cohort. Registering to one
atlas makes correspondence approximate, even where the labels agree.

Each subject supplies its own `lh.sulc.gii.dset` and
`lh.aparc.a2009s.annot.niml.dset`. Both annotation tables identify
`wm_lh_S_central` with key 660701. Sulcal depth is barycentrically
interpolated. Label keys use the maximum-weight corner. For this example
the Pearson correlation of the two depth columns over all LD 60 IDs goes
from 0.119 to 0.804. The Dice coefficient of the two central sulcus masks
(2 × intersection size divided by the sum of mask sizes) goes from 0.012
to 0.953. These quantities illustrate this pair, with no medial-wall
exclusion, and are not independent validation of registration quality.

The [C](examples/map_subjects.c) and [Rust](examples/map_subjects.rs)
examples take two SUMA directories, a sphere state and an optional LD 60
ID. Each line contains side (0 or 1), target ID, three source IDs, three
weights, smoothwm XYZ, sulcal depth and parcel key. Match rows by target
ID only after using the same target and compatible registered spheres.

```sh
# From afni-labs/website, with the local AFNI N27 archive
mkdir -p target/demo
tar -xzf "$HOME/Downloads/suma_MNI_N27.tgz" -C target/demo
export N27="$PWD/target/demo/suma_MNI_N27"
cargo build --locked --release --example map_subjects
target/release/examples/map_subjects fixtures/SUMA "$N27" sphere 15506
target/release/examples/map_subjects fixtures/SUMA "$N27" sphere.reg 15506
python3 -B tools/subjects.py "$N27" --check --compare /path/to/map_subjects-c
```

To rebuild, omit `--check`. The generator reuses the target from
`icosahedron-data.js` and verifies registered maps against both saved
LD 60 outputs. It compares both sphere states to C when `--compare` is
specified. C and Rust agreed on all 144,008 parcel keys. One unregistered ray
for Subject A at target 2675 hit adjacent triangles across a shared edge.
The weight comparison aligns corners by source ID. Maximum XYZ distance was below 0.000037 mm. Browser snapshots
store XYZ to 0.01 mm and use the same weights for inflated geometry.
The viewer loads the derived native mesh arrays on demand.

### Transfer an ROI between subjects

Open [Transfer an ROI](index.html#lesson-13-roi). Draw on the left hemisphere
of Subject A. The brush starts at the visible vertex and expands by mesh edges.
Radius 0 selects a single vertex. The example uses 14 rings around 77240.
The lesson opens with smoothwm on A and inflated on B. Each brain has its
own shape selector. Switching either shape preserves the drawing and native
vertex IDs. The transfer uses each subject’s `lh.sphere.reg.gii` in every view.

Each edit runs six independent round trips on the same drawing. Each
density compares nearest neighbor with barycentric interpolation. Use
Transfer to choose which forward result appears on the sphere and B.
Select LD 60, 120 or 141 in the center panel or a comparison card to
change the standard sphere, B overlay, vertex trace and forward downloads.
The return views share a camera on inflated A. The close-up centers on the
last brush location. Toggle Zoom 5× to see the whole hemisphere. Counts
include hidden vertices.

For nearest neighbor, each pass copies a binary label.

1. Each standard vertex samples the largest-weight corner of its triangle on
   A’s registered sphere. Rust uses `map_surface` and `nearest_to_std`.
2. Each native Colin27 direction on B’s registered sphere samples the
   projected standard mesh via `nearest_from_std`. In C, both steps call
   `SUMA_MapSurface` with the destination first. The second step builds a
   separate map with 177,828 rows. Click B to inspect the lookup chain.
3. Resample native B onto the same standard grid using B’s registered
   sphere. Each native A vertex samples this new mask using A’s registered
   sphere. Compare those labels with the original drawing.

Both subjects need compatible registrations to the same atlas and hemisphere.
Each standard grid has 10 × LD² + 2 vertices. The example starts with 699
native A vertices at every density. The first table shows nearest neighbor.

| LD | Grid size | On grid | Native B | Back on grid | Returned A | Recovered | Missed | Added | Recovery | Dice |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 60 | 36,002 | 255 | 932 | 255 | 709 | 687 | 12 | 22 | 98.3% | 0.976 |
| 120 | 144,002 | 1,009 | 911 | 1,000 | 695 | 686 | 13 | 9 | 98.1% | 0.984 |
| 141 | 198,812 | 1,394 | 913 | 1,387 | 695 | 685 | 14 | 10 | 98.0% | 0.983 |

Barycentric interpolation starts with 0 and 1 on A. At all four stages,
each sample combines the three input values using the ray intersection
weights. The Rust example uses `interpolate_to_std` and
`interpolate_from_std`. The C example uses the matching `M2ne_M1n` and
`M2we_M1n` entries. Keep the fractions through the complete round trip.
The slider (0.01–1.00) applies an inclusive cutoff to each displayed or
exported mask independently. The return trip starts with the continuous
B field, so a downloaded binary B mask cannot reproduce it by itself.
For the same 699 vertices at the default cutoff of 0.50, the results are

| LD | Returned A | Recovered | Missed | Added | Recovery | Dice |
|---:|---:|---:|---:|---:|---:|---:|
| 60 | 703 | 697 | 2 | 6 | 99.7% | 0.994 |
| 120 | 700 | 699 | 0 | 1 | 100% | 0.999 |
| 141 | 700 | 699 | 0 | 1 | 100% | 0.999 |

Recovery divides the recovered count by the original count. Dice divides
twice the recovered count by the sum of the original and returned counts.
An empty drawing leaves both scores undefined. A nonempty drawing that
vanishes scores zero. These scores measure sampling loss and cannot
establish anatomical alignment. Finer grids can change which vertices
sample an edge, so recovery depends on the drawing.

Each download contains one zero-based ID per line in its own mesh order.
Save `roi-A.1D` here to reproduce a drawing. Use the N27 folder from the
preceding section. Build [map_roi.c](examples/map_roi.c) with the same
SUMA setup as `map_subjects.c`. Both examples default to LD 60. Use
`--ld N` before `--round-trip`. The programs write returned A IDs to
stdout and overlap statistics to stderr. Omit `--round-trip` for B IDs.

```sh
cargo build --locked --release --example map_roi --example map_icosahedron --example roi_weights
A=fixtures/SUMA/lh.sphere.reg.gii
B="$N27/lh.sphere.reg.gii"
for ld in 60 120 141; do
    target/release/examples/map_roi "$A" "$B" --ld "$ld" --round-trip < roi-A.1D > "rust-A-$ld.1D"
    ./map_roi-c "$A" "$B" --ld "$ld" --round-trip < roi-A.1D > "c-A-$ld.1D"
    diff -u "c-A-$ld.1D" "rust-A-$ld.1D"
    target/release/examples/map_roi "$A" "$B" --ld "$ld" --barycentric --threshold 0.50 --round-trip < roi-A.1D > "rust-bary-$ld.1D"
    ./map_roi-c "$A" "$B" --ld "$ld" --barycentric --threshold 0.50 --round-trip < roi-A.1D > "c-bary-$ld.1D"
    diff -u "c-bary-$ld.1D" "rust-bary-$ld.1D"
done
python3 -B tools/roi.py "$N27" --check --compare ./map_roi-c
python3 -B tools/roi_weights.py "$N27" --check --compare ./map_roi-c
```

Omit `--check` to regenerate `subjects-roi.js`. Keep `--compare` to include
the local SUMA results for interactive warnings. The generator runs
`--lookup` in each direction, then checks all stages against the same
source drawing. The browser uses 32-bit vertex IDs. Higher-density sphere
coordinates are rounded to 0.001 mm for display only.

For the nearest-neighbor sample, C and Rust agree on every label at all four stages for
each LD. Across the four lookup tables, the local builds chose different
source IDs in zero rows at LD 60, one forward row at LD 120 and three
reverse rows at LD 141. The [reverse lookup audit](reverse-lookups.md)
traces these three choices to rounding in projection or intersection.
The page flags drawings affected by these differences. For an example,
clear the drawing and mark only A vertex 99809 at radius zero. At LD 141
the returned vertex 99809 samples 99809 in Rust and 99123 in C.

Omit `--check` from the second command to regenerate the three local
`subjects-bary*.js` files. The browser loads these only for the ROI lesson.
They hold triangle indices and two double-precision weights per sample,
with the third computed as 1 − u − v. The fields use float32 at each
stage. C and Rust produced the same returned IDs for the sample at all
three densities at thresholds 0.25, 0.50 and 0.75. Floating-point differences
near a cutoff can change labels for other inputs. The live SUMA discrepancy
warnings apply only to nearest neighbor.

### Functional data on LD 141

Open [the LD 141 inspector](./#lesson-13-functional). Drag either cortex to
rotate both. Each LD 141 click selects one row by target ID. A starter click
selects the row with the highest weight for that starter ID (first target on
a tie). The diagram shows the three weights in a reference triangle. Zoom
and mesh edges show the corresponding triangle on the folded surface.
The inspector recalculates all 12 columns when you change the center. Choose a sub-brick or click
a value in the selected row to update both surfaces and the arithmetic.
The two views share the selected column's scale with lighting for cortical relief.

The short [C](examples/functional_141.c) and [Rust](examples/functional_141.rs)
examples use Subject A’s smoothwm sampled onto the 10,242-vertex
functional domain by [the starter builder](tools/starter.rs). Its triangle
indices match the fsaverage5 left registration sphere in FreeSurfer 8.2.0.
Both programs use the GIfTI conversion of that sphere so their XYZ axes
agree. Supplying the binary FreeSurfer sphere directly produced different
coordinate conventions in the two readers. The native Subject A sphere used in
the ROI example has a different topology.

1. Compute the LD 141 target and map it to the sphere. Apply those rows
   to the starter cortex and retain the grid's 397,620 triangles.
2. Apply the same rows to the entire functional dataset in one call.
   SUMA uses `SUMA_morphDsetToStd(data, rows, 0)`. With the `MapRows` trait
   in scope, Rust uses `rows.interpolate_dataset_to_std(data.dataset())?`.
   The output is a dense core `Dataset` with 198,812 rows and 12 columns.

The weighted method accepts continuous numeric surface data. Indexed rows
use source vertex IDs and absent vertices contribute zero, as in SUMA.
Columns keep their order, labels, roles, units and statistic descriptors.
Values are f64. Timing is preserved. The new dataset drops native IDs,
recorded ranges and FDR/MDF curves. The six t-statistics are interpolated
from the original fits. No model is refit on the target. Use nearest
neighbor for parcel IDs and binary labels.

Rust's `map_surface` returns one `MapRow` per target, so it needs no
`SUMA_MorphInfo2M2M` conversion. Rust preserves face order. SUMA places
the largest weight first, equivalent to `row.nearest_node()`. Import
`afni_core::icosahedron::MapRows` for the bulk `rows.positions_to_std`
and `rows.interpolate_dataset_to_std` methods. For a single dense f32
column, use `rows.interpolate_to_std(&effect)?`. For one target, inspect
`rows[id].nodes()`, `rows[id].weights()` and `rows[id].interpolate_to_std(&effect)?`.

### Choose the registration sphere center

The inspector and both programs start on **SUMA fit**. Choose
**Opposing extrema** to compare the same target with the former Rust
default. The short Rust listing follows the selection. The center changes
where a ray hits each source triangle. The inspector reconstructs the
cortex, values and parcel keys from two independently computed Rust maps.

| Fit | C example | Rust example |
|---|---|---|
| SUMA | No flag | No flag |
| Opposing extrema on fsaverage5 | `--center 0 0 0` | `--extrema` |
| Explicit GIfTI RAS mm | `--center X Y Z` | `--center X Y Z` |

Place flags before the sphere path. Rust also accepts the earlier `--suma`
flag. Both programs print the selected center
to stderr. Use the center of the **registration sphere** for this subject.
SUMA stores DICOM coordinates, so negate X and Y when reading its fields
directly. The flags already take RAS in both programs.

```rust
use afni_core::icosahedron::{
    extrema_sphere_center, map_from_std, map_from_std_with_center,
    map_surface, map_surface_with_center,
};

// Default in both directions.
let forward = map_surface(&grid, &sphere)?;
let reverse = map_from_std(&grid, &sphere)?;

// Reproduce the previous fit for the same subject.
let center = extrema_sphere_center(&sphere)?;
let old_forward = map_surface_with_center(&grid, &sphere, center)?;
let old_reverse = map_from_std_with_center(&grid, &sphere, center)?;
```

To reuse a center, pass an explicit `[f64; 3]` or call `suma_sphere_center`
once and supply its result in both directions. The complete Rust program
does this to report the estimate. Keep the original vertex order for the
seeded SUMA fit. It requires at least five vertices and one nonsingular
four-point sample. Equal random scores can sort differently across C
libraries. Use an explicit center to reproduce a particular build.

From the website directory, build the C source as `functional_141-c` using
the same SUMA setup as `map_roi-c`. Set `FREESURFER_HOME` to your installation.

```sh
cargo build --locked --release --example functional_141
guide="$PWD"
reg="$guide/target/fsaverage5.lh.sphere.reg.gii"
"$FREESURFER_HOME/bin/mris_convert" "$FREESURFER_HOME/subjects/fsaverage5/surf/lh.sphere.reg" "$reg"
(
  "$guide/functional_141-c" "$reg" > "$guide/target/dataset-c.1D"
  "$guide/target/release/examples/functional_141" "$reg" > "$guide/target/dataset-rust.1D"
)
```

Both programs print 198,812 rows of vertex ID, cortical XYZ in the GIfTI
frame and all 12 interpolated values in source order. On this fixture the maximum distance
between C and Rust coordinates was under 0.000025 mm and the maximum
absolute differences were under 1.4 × 10⁻⁸ for effects and 6.5 × 10⁻⁶ for t-statistics.

The inspector reuses the LD 141 faces in the ROI snapshot. Its separate
`subjects-functional.js` holds the starter XYZ, all 12 columns, faces and all
source ID triples with f64 weights for the default SUMA fit. Rebuild it with the same `reg` as above.
The generator checks every target against the Rust example. Include
`--compare` for the SUMA comparison and `--check` to verify without writing.
The two program listings are embedded by `tools/roi.py`.

```sh
cargo build --locked --release --bin functional-rows --example functional_141
python3 -B tools/functional.py "$reg" --compare ./functional_141-c
```

### Nearest-neighbor parcellation on LD 141

Open [the parcellation inspector](./#lesson-13-parcels) to see the fsaverage5
Desikan–Killiany atlas on both cortical meshes. **Show a boundary** selects
target 184107. Vertex 1677 has the greatest individual weight
(0.41839911 with the SUMA fit, 0.41841937 with opposing extrema)
and supplies the `bankssts` key 2647065, even though the other two corners
share the `superiortemporal` label. Surface positions still use all three weights.

Both programs accept an optional path after the sphere for the converted
fsaverage5 `lh.aparc.annot`. This selects `SUMA_morphDsetToStd(data, rows, 1)`
or `rows.nearest_dataset_to_std(data.dataset())?`. Each method maps the
entire dataset. The atlas example prints one column, along with target ID,
source ID, the three triangle IDs and their weights. The Rust method
preserves numeric types and label tables and fills missing indexed winners
with zero. The first maximum in triangle order wins a tie.

From the website directory, reuse the sphere and build commands above.
Use the external FreeSurfer color table to decode the annotation colors.

```sh
export FREESURFER_HOME
atlas="$guide/target/fsaverage5.lh.aparc.niml.dset"
AFNI_NIML_TEXT_DATA=YES FSread_annot -input "$FREESURFER_HOME/subjects/fsaverage5/label/lh.aparc.annot" -FScmap FS_DEFAULT -FScmaprange 1000 1035 -hemi lh -dset "$atlas"
(
  "$guide/functional_141-c" "$reg" "$atlas" > "$guide/target/parcels-c.1D"
  "$guide/target/release/examples/functional_141" "$reg" "$atlas" > "$guide/target/parcels-rust.1D"
)
python3 -B tools/parcels.py "$reg" "$atlas" --compare ./functional_141-c
```

The generator validates all 198,812 winners and keys against each program's
own weights. It checks the default triangles and weights against the functional snapshot,
compares the Rust SUMA fit with C and reconstructs all 12 columns with
the second set of rows. It writes the extrema rows and label comparison to
`subjects-parcels.js`. Add `--check` to verify without changing files.
Here the Rust SUMA fit exactly reproduced the C center. All 198,812
winning IDs and parcel keys matched. With opposing extrema 116 winning
source IDs differed. All 116 had the same three source IDs in both implementations, with
a gap below 0.000431 between the two highest weights. Eight yielded
different parcel keys. **Inspect a label flip** cycles through those
cases and shows the weights from each implementation. These counts depend
on the registration, mesh and build.

[Controlled center and precision tests](parcel-weights.md) explain all eight
label changes on this fixture. Matching the source sphere center eliminated
all 116 winning-vertex differences. The report compares both programs with each center.

## Voxel coordinates and obliquity

Open [Lesson 14](index.html#lesson-14). Drag in any view, press the arrow
keys with a slice focused, step through slices with the sliders or edit the
zero-based IJK indices. Screen left is anatomical left in the axial and
coronal views, and anterior in the sagittal view. The edge labels give the
nearest cardinal directions. All three views show the stored slices.

[The fixture builder](tools/coordinates.py) reads the same 64³ reduced
brain as the masking lessons. It reverses the anterior axis and linearly
interpolates the 3 mm averages onto a 193³ LPI grid with 1 mm spacing.
Interpolation adds grid points without restoring the original detail.
The teaching copy has a new world origin at [96, 96, 96] and a simulated
18° rotation about the left–right axis through that point. Changing
the header pitch leaves these teaching intensities unchanged.

Drag **Pitch** from −40° to +40° in one-degree steps. The sign specifies
direction around the RAS +X axis. In this range the absolute value is the
obliquity. **Cardinal** selects 0° and **Header** restores the stored 18°
transform. In **IJK → mm**, pitch changes preserve the current voxel.
**Reset** restores this mode, the starting voxel and the 18° header.
The dots compare the selected voxel center at the current pitch and at 0°.

In **DICOM → IJK** or **RAS → IJK**, enter X, Y and Z in millimeters.
Press Enter or choose **Move crosshair**. The entered point stays fixed
as you change pitch, so the crosshair can move to another voxel. Switching
between DICOM and RAS changes the signs of X and Y. Dragging a crosshair,
using a slice slider or editing IJK selects a new voxel center as the target.

The inverse transform produces fractional IJK. On this orthogonal grid
the nearest center is found by rounding each index with `floor(v + 0.5)`.
Ties go to the higher index. The viewer reports the distance from the
requested point to that center. Points outside the half-open voxel extent
of [−0.5, 192.5) on any axis leave the crosshair at its last valid voxel.
Try DICOM [−16, 34.14, 1.52] or RAS [16, −34.14, 1.52]. Both select
[112, 64, 108] at 18° and [112, 62, 98] at 0°.

At the default 18°, **Center voxel** puts both transforms at zero. Increase j by one to move
1 mm anterior in cardinal mode. In oblique mode the same step moves
0.951 mm anterior and 0.309 mm superior. AFNI DICOM uses positive left,
posterior and superior. RAS uses positive right, anterior and superior.
The matrix in the viewer rounds to three decimals for display. The readouts
use the unrounded coefficients. Switching transforms only changes the
world position assigned to each voxel.

Build [coordinates.c](examples/coordinates.c) against your AFNI build as
above. [coordinates.rs](examples/coordinates.rs) uses the same arguments.
The real mode reads `IJK_TO_DICOM_REAL` from the AFNI header. The card mode
reconstructs the cardinal transform from orientation, origin and signed
voxel steps. A numeric argument applies a pitch in degrees to the cardinal
coordinates about the DICOM origin, which coincides with the center of this
fixture. A different dataset may have its origin elsewhere. With IJK input
the programs print DICOM followed by RAS in millimeters. Append `dicom`
or `ras` to interpret the triple as millimeters and print fractional and
rounded IJK. C uses `DMAT_INV` and `VECSUB_DMAT` to apply the inverse to
the shifted DICOM point. Rust uses `GridSpec::world_to_ijk` in RAS.
Numeric pitch uses double
precision, while the stored header coefficients have single precision.

```sh
cargo build --locked --example coordinates
target/debug/examples/coordinates fixtures/tilt+orig.HEAD 112 64 108 real
target/debug/examples/coordinates fixtures/tilt+orig.HEAD 112 64 108 card
target/debug/examples/coordinates fixtures/tilt+orig.HEAD 112 64 108 -25
target/debug/examples/coordinates fixtures/tilt+orig.HEAD -16 34.14 1.52 real dicom
target/debug/examples/coordinates fixtures/tilt+orig.HEAD 16 -34.14 1.52 -25 ras
3dinfo -orient -obliquity fixtures/tilt+orig.HEAD
python3 tools/coordinates.py --check --compare target/debug/examples/coordinates ./coordinates-c
```

Python 3.10+ with NumPy and the masked teaching file are needed to regenerate or
check the fixture. The check compares the browser data and HEAD/BRIK to
the source. It tests both header transforms and seven simulated pitches,
including fractional DICOM and RAS lookups and out-of-bounds points. The
tolerances are 0.00001 mm forward and 0.00001 voxel in reverse. The
browser loads `coordinates-data.js` on first use
and decodes the local volume with `DecompressionStream`.

### Sample a fractional voxel

Open [Sample IJK](index.html#lesson-14-sample) to compare two methods on
sub-brick 0. Enter fractional coordinates and press **Sample**, or adjust
the three fraction sliders below the slices. The crosshair follows the
nearest voxel. Dragging it translates the sample by whole voxel steps.
To start from a world point, choose **DICOM → IJK** or **RAS → IJK**,
apply the point and switch to **Sample IJK**. The sampler uses the
fractional result before rounding. It accepts points between the outer
voxel centers, inclusive, on all three axes.

At [111.25, 70.6, 111.4], nearest neighbor selects [111, 71, 111] with
intensity 88. Its trilinear weight is approximately 0.75 × 0.6 × 0.6 =
0.27. It contributes 23.76 to the weighted sum of 93.44. Select each
square in the two axial planes to see the corresponding row and factors.
**Equal weights** puts the sample halfway along all three axes, giving each
corner 1/8. **Voxel center** assigns all the weight to one voxel. At an
integer coordinate the neighborhood starts there, except at the last
voxel center where it uses the final pair of centers.

[The C example](examples/sample_volume.c) extracts a scaled float brick
with `THD_extract_float_brick`, then calls `GA_interp_NN` and
`GA_interp_linear` from AFNI's `mri_genalign_util.c`.
[The Rust example](examples/sample_volume.rs) reads the frame with
`VolumeReader::frame` and borrows it with `afni_core::sampling::VolumeSampler`.
`nearest_neighbor` corresponds to `GA_interp_NN`, and `trilinear` to
`GA_interp_linear`. Both implementations blend along i, then j, then k
in single precision. The viewer runs the same Rust methods through an
[offline WebAssembly adapter](tools/sampling-wasm/lib.rs). It also calls
`nearest_ijk` for the crosshair and `trilinear_corners` for the table.
The displayed sum uses double-precision products and can differ in the last
digits from the staged float calculation.

The lesson limits input to voxel centers and the space between them.
The library additionally implements AFNI’s edge margin and configurable
outside fill. See the [core tests](../crates/afni-core/tests/sampling_conformance.rs).
Compile [the C example](examples/sample_volume.c) as `sample-c` and
[the live probe](../crates/afni-core/tests/data/ga_sampling.c)
as `ga-probe` with the same AFNI build as `coordinates.c`.

```sh
cargo build --locked --example sample_volume
target/debug/examples/sample_volume fixtures/tilt+orig.HEAD 111.25 70.6 111.4
python3 tools/sampling.py --check --compare target/debug/examples/sample_volume ./sample-c
AFNI_GA_PROBE="$PWD/ga-probe" cargo test --manifest-path ../Cargo.toml -p afni-core --test sampling_conformance -- --include-ignored --nocapture
```

The Python check uses NumPy and Node to compare the embedded WebAssembly
with each program at nine anatomical points and all 72 corner weights.
The live C probe exercises a further 65,680 sample positions on two grids,
including exact half steps, adjacent floats and outside coordinates.

After changing the sampler or the adapter, rebuild the embedded module.
The first command installs the target once. Run the last command alone
without `--wasm` after changes limited to the sample snippets.

```sh
rustup target add wasm32-unknown-unknown --toolchain stable
RUSTC="$(rustup which --toolchain stable rustc)" rustup run stable cargo build --locked --release --target wasm32-unknown-unknown --target-dir target --manifest-path tools/sampling-wasm/Cargo.toml
python3 tools/sampling.py --wasm target/wasm32-unknown-unknown/release/lesson14_sampling.wasm
```

## Cardinal axes across AFNI, FSL and NiPy

[Lesson 15](index.html#lesson-15) opens at 0°. Apply +18° and then −18°.
Both have the same obliquity. The superior component of a +j step changes
sign. Set the crosshair to the center and compare the positions again.
The sagittal panels project the same slice onto fixed world axes. They
illustrate coordinate transforms, independently of viewer display settings.
Only the +18° preset reads the stored oblique matrix. The other pitches
use the rotation model from Lesson 14, which keeps the grid center fixed.

At IJK [112, 64, 108] and +18°, the results below use RAS+ millimeters.

| Mapping | X | Y | Z |
| --- | ---: | ---: | ---: |
| AFNI HEAD cardinal | 16.00 | −32.00 | 12.00 |
| AFNI real, FSL world, NiPy scanner | 16.00 | −34.14 | 1.52 |
| AFNI cardinal after pure NIfTI import | 16.00 | 2.36 | −12.97 |

The HEAD retains a distinct cardinal origin. For this LPI teaching volume,
AFNI imports the full NIfTI origin into its cardinal grid. The [C example](examples/obliquity.c)
queries both mappings through AFNI. The [Rust example](examples/obliquity.rs)
uses the HEAD steps with the NIfTI translation to reproduce this particular
import. Both measure the largest voxel-axis deviation from a cardinal axis.
The [AFNI transform descriptions](https://afni.nimh.nih.gov/pub/dist/doc/program_help/3dinfo.html)
explain why the orthogonal matrix can retain the full pitch.

Both NIfTI forms encode the same +18° scanner geometry. Compare the
qform and sform at the grid center and at an off-center voxel. The AFNI
and Rust tabs use matrices read from their respective files by NiBabel.
To inspect each form with AFNI, run

```sh
3dinfo -aform_real fixtures/tilt.nii.gz
AFNI_NIFTI_PRIORITY=QFORM 3dinfo -aform_real fixtures/tilt.nii.gz
```

The check uses [fslpy](https://fsl.fmrib.ox.ac.uk/fsl/docs/other/orientation.html)
and [NiPy](https://nipy.org/nipy/api/generated/nipy.io.nifti_ref.html) for
NIfTI world coordinates. It also checks [FLIRT scaled coordinates](https://fsl.fmrib.ox.ac.uk/fsl/docs/registration/flirt/faq.html)
separately and repeats the C lookup with qform priority against NiBabel.
For this positive-determinant 1 mm grid they are [192 − i, j, k].
No FSL GUI or registration run is required.

Build the C example against your local AFNI libraries as above. The optional
comparison needs NumPy, NiBabel, fslpy, NiPy and AFNI's 3dAFNItoNIFTI.
The browser needs no Python packages. The AFNI example uses a pure
NIfTI export of the teaching HEAD, created with `3dAFNItoNIFTI -pure`.

```sh
3dinfo -orient -obliquity -aform_real -aform_orth fixtures/tilt+orig.HEAD fixtures/tilt.nii.gz
cargo build --locked --example obliquity
target/debug/examples/obliquity 112 64 108
python3 tools/obliquity.py --compare ./obliquity-c target/debug/examples/obliquity
```

The [comparison](tools/obliquity.py) checks the packaged pair at +18° and
creates temporary exports at 0°, −18°, +25° and −25°. All voxel values
must agree exactly. Eight points per angle include the center, a single
+j step and volume corners. Tolerances are 0.00001 mm and 0.0001°.
Run `python3 tools/obliquity.py` alone to refresh the browser code samples.

### Compare 3drefit and 3dWarp

[Two ways to remove obliquity](index.html#lesson-15-deoblique) uses the
saved +18° teaching HEAD. The pitch slider in the first experiment leaves
these files unchanged. **Hold IJK** follows an array address. **Hold RAS**
projects the selected input center through each inverse affine and reads
the closest stored center. Points beyond the grid are marked outside.
**Linear** and **Nearest neighbor** select separate 3dWarp outputs.

At input [102, 56, 143] the stored byte is 56. After 3drefit it is still
56 at that index. Hold RAS to inspect [102, 43, 128] in the refitted grid
(value 55) and [90, 174, 154] in the warped grid (linear 54, nearest 56).
The expanded 193 × 244 × 244 RAI grid is specific to this dataset and
these commands.

Build [the C reader](examples/deoblique.c) against AFNI as ./deoblique-c.
With AFNI on PATH and NiBabel and NumPy installed, run

```sh
cargo build --locked --release --example deoblique
python3 tools/deoblique.py --compare ./deoblique-c target/release/examples/deoblique
```

[The check](tools/deoblique.py) creates a temporary copy for the in-place
header edit, runs 3dWarp twice on the original and verifies both readers
against NiBabel. It checks all input and refit bytes, both stored warp
volumes and the displayed code. Add `--update` to regenerate
`deoblique-data.js` from the command outputs and example sources.

### Write and verify both forms

The [C example](examples/nifti_forms.c) writes the teaching HEAD with
`THD_write_nifti`. The [Rust example](examples/nifti_forms.rs) accepts an input,
a new output name and optional `--stream` and `--nifti2` flags. Both reopen
their outputs. To refresh the C code panel, run `python3 tools/obliquity.py`.

```sh
cargo build --locked --release --example nifti_forms
target/release/examples/nifti_forms fixtures/tilt+orig.HEAD tilt-rust.nii.gz
python3 tools/nifti_forms.py
```

[The verifier](tools/nifti_forms.py) uses NiBabel and NumPy to compare the
coded qform and sform independently against known matrices, then checks the
voxel values. It runs each case through both NIfTI versions and both Rust
writers. Cases include a reflection, a half turn, shear, single coded forms,
a NIfTI round trip and two differently coded references. The
matrix tolerance is 1e-5 per element. For a changed writer, inspect the
results and run `python3 tools/nifti_forms.py --update` to regenerate
`nifti-forms.js`. Lesson 15 uses the NIfTI-1 header measurements to map
the selected IJK. The shear and dual-space examples use synthetic transforms
on the teaching array. The example MNI transform is illustrative.

## Refresh after changing the crates

Edit `guide.js` for lesson text, `workflows.js` for lessons 7–9 and
`surfaces.js` and `cortical.js` for lessons 10–12, and `icosahedron.js`,
`subjects.js`, `roi.js` and `functional.js` for lesson 13. Lesson 14 uses
`coordinates.js`. Add Rustdoc aliases
next to matching public functions in the crates. Rebuild the snapshots
from this directory after editing names, examples or data.

```sh
cargo doc --manifest-path ../Cargo.toml --locked --no-deps -p afni-core -p afni-io
python3 tools/index.py
python3 tools/thd.py ../../../afni/src
python3 tools/phantom.py
python3 tools/mask_brain.py
python3 tools/coordinates.py
3dAFNItoNIFTI -pure -prefix fixtures/tilt.nii.gz fixtures/tilt+orig.HEAD
python3 tools/deoblique.py --update
cargo run --locked --bin export > data.js.new && mv data.js.new data.js
python3 tools/sampling.py
cargo build --locked --examples
python3 tools/processing.py
python3 tools/surfaces.py
python3 tools/cortical.py
python3 tools/icosahedron.py
cargo build --locked --release --example map_pair
python3 -B tools/pair.py
node --check icosahedron.js && node --check subjects.js && node --check roi.js
node --check guide.js && node --check cortex.js && node --check workflows.js && node --check surfaces.js && node --check cortical.js
```

[tools/index.py](tools/index.py) reads generated Rustdoc HTML under
`../target/doc` and source aliases. It includes documented types,
functions and public methods for the default features. The parser depends
on Rustdoc's HTML layout. Check the counts after a toolchain upgrade.
When removing or moving types, regenerate documentation in a clean doc
directory to avoid stale pages. The API map is a discovery aid rather than
a count of implemented C functions.

[tools/thd.py](tools/thd.py) reads the local AFNI C checkout. It runs the
AFNI Labs coverage script with the system `ctags -x` to identify functions
in top-level `thd_*.[ch]` files. Its snapshot records the short Git revision
and source line numbers. It joins reviewed symbols, explicit workflow
notes and Rustdoc aliases to the current Rust declarations. A source file’s
overall classification never assigns a Rust mapping to a function. Regenerate
`symbols.js` before `thd.js`. The committed release inventory stays separate.

## Data sources

The local `fixtures/SUMA` folder holds Subject A’s left cortical surfaces,
measurements, minimal specs and a masked brain. [The importer](tools/import_suma.py)
intersects brain.finalsurfs with brainmask and an explicit list of intracranial
aseg labels. It creates a fresh NIfTI header and removes source paths and
personal metadata from surface copies. These remain personal anatomical data.
Keep local inputs under the ignored `fixtures/` directory.

To refresh from a SUMA folder with the same mesh topology and matching LD
60 and 141 derivatives, use the following commands before rebuilding the
lesson snapshots. The starter preserves fsaverage5 vertex order for the
existing group ISC overlay and atlas. The group values do not come from
Subject A. Colin27 remains the second subject for registration and ROI transfer.

```sh
python3 tools/import_suma.py "$SUMA_DIR"
python3 tools/starter.py "$reg"
python3 tools/mask_brain.py
```

[tools/export.rs](tools/export.rs) reads the volume and surface test
fixtures under `crates/afni-io/tests/data`. The left hemisphere
viewer uses `fixtures/SUMA/starter.lh.smoothwm.gii` and column 1 (`Grp_HV t`) of
`ISC_lh_theta_neg.niml.dset` under `apps/sumaru/testing`.
The exporter maps stored rows to mesh nodes and rounds coordinates to
0.01 mm and t values to 0.001 for display. Drag or use the arrow keys to
rotate. Click to inspect a node. The overlay shows interpolated positive
t values from 4.0, with color saturating at 9.0. This display threshold
is independent of the FDR lesson.

## GitHub Pages

Run `python3 tools/pages.py ../_site` from this directory with a new output
directory. Serve that directory on loopback for a clean preview. GitHub
Actions runs the same packaging step on main and deploys only its output.
The packager checks the approved data hashes in `snapshots.sha256` and
copies the listed files only. Inspect any new data for identifying metadata,
anatomical detail and redistribution rights before updating those hashes.
Check staged paths before committing. A deployment check cannot remove a
file that has already entered Git history.
