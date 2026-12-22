# Why the extrema fit changes eight LD 141 parcel labels

C and Rust now both use the SUMA center by default. They selected the
same source vertex at all 198,812 targets here. Choosing the previous
opposing-extrema fit in Rust changes 116 winners and eight parcel labels.

This check uses the [LD 141 example](./#lesson-13-parcels), the FreeSurfer
8.2.0 fsaverage5 left registration sphere converted to GIfTI, and its
Desikan–Killiany annotation. See the [fixture and build instructions](README.md#nearest-neighbor-parcellation-on-ld-141). The local AFNI source
checkout was at `67fbf5a0e`. The experiments linked the same local SUMA
library used by the example.

## What moved

After the SUMA-to-RAS X and Y sign conversion, all 10,242 source coordinates
and 198,812 LD 141 grid coordinates agreed exactly as stored floats. Both
grid centers were zero. The source sphere is slightly irregular. Its radii
about the origin ranged from 99.99291 to 100.00780 mm.

* In [afni-core](../crates/afni-core/src/icosahedron.rs), `extrema_sphere_center` solves three
  equations from the opposing coordinate extrema. This fixture has exact
  antipodal extrema at ±100 mm along each axis. Its fitted center is zero.
* In [SUMA_SetSphereParams](../../../afni/src/SUMA/SUMA_Load_Surface_Object.c),
  [SUMA_GetCenterOfSphereSurface](../../../afni/src/SUMA/SUMA_GeomComp.c)
  samples 500 groups of four vertices using a seeded ordering, fits a sphere
  to each successful group, and takes a median separately along each axis.
  The stored center in GIfTI RAS mm was
  `(-0.000827746233, +0.000046403686, -0.000326497044)`.

The offset is 0.00089102 mm. Subtracting it from the source coordinates
changes where a target ray intersects a triangle. A small movement can
change which corner has the largest barycentric weight. The parcel key
changes only if the two corners have different labels.

## Controlled runs

Each row compares all targets. Triangle counts compare ordered triples of
source IDs. A different triangle can still select the same winning vertex.

| Comparison | Different triangles | Different winning vertices | Different keys |
|---|---:|---:|---:|
| Default C vs Rust with `--extrema` | 503 | 116 | 8 |
| C at zero vs Rust with `--extrema` | 169 | 0 | 0 |
| Default Rust vs default C | 0 | 0 | 0 |
| Rust extrema weights rounded to f32 vs full precision | 0 | 0 | 0 |
| Classic C search vs current C search | 0 | 0 | 0 |

To repeat the center controls with the current examples, pass
`--extrema` to Rust before the sphere path to reproduce the eight changes.
Pass `--center 0 0 0` to C to match that fit on this fixture. With no flags,
Rust estimates the center independently and reproduces the stored C value here.
An explicit override works in both examples. For this SUMA run the RAS
arguments are `--center -0.000827746232971549 0.00004640368570107967 -0.0003264970437157899`.
Keep the original mesh, vertex order and ray directions.
The result also held when rounding the centered source coordinates to f32.
For the search control, replace `SUMA_MapSurface` with `SUMA_MapSurface_Classic`
and leave the default C center intact. The two searches produced identical
weights across the entire grid.

## The eight vertices

Every one of the 116 changed winners used the same triangle with either
fit. The table shows the eight where the labels differ. The gap is the
winning weight minus the runner-up weight, multiplied by one million.
Four exact ties with opposing extrema select the first maximum in face order. SUMA uses
the same tie rule.

| LD 141 ID | Rust extrema winner | Extrema gap × 10⁶ | C winner | C gap × 10⁶ |
|---:|---|---:|---|---:|
| 27558 | 10161 fusiform | 0.070 | 9918 parahippocampal | 22.799 |
| 27628 | 10161 fusiform | 0 | 9918 parahippocampal | 22.948 |
| 66862 | 3578 postcentral | 261.244 | 7505 supramarginal | 172.406 |
| 75675 | 8088 postcentral | 0 | 3999 precentral | 22.799 |
| 129968 | 6980 corpuscallosum | 0 | 5394 unknown | 22.531 |
| 129969 | 6980 corpuscallosum | 0 | 5394 unknown | 22.590 |
| 147182 | 8448 posteriorcingulate | 18.001 | 3232 corpuscallosum | 161.886 |
| 161391 | 3852 lateralorbitofrontal | 15.810 | 3853 unknown | 367.552 |

## How much comes from arithmetic?

[SUMA_MapSurface_Impl](../../../afni/src/SUMA/SUMA_SphericalMapping.c) scales
the direction to the mean radius. Its [intersection routine](../../../afni/src/SUMA/SUMA_MiscFunc.c)
uses double intermediates and stores a float hit point. The
[SUMA_TRI_AREA macro](../../../afni/src/SUMA/SUMA_Macros.h) computes three
float subtriangle areas, which SUMA normalizes. Rust’s `intersect` computes
the normalized scalar triple products directly in f64.

An independent double-precision ray–plane intersection followed by normalized
subtriangle areas agreed with Rust’s direct formula to within 8.3 × 10⁻¹⁴
over all targets at either center. Among the eight rows, the maximum absolute
C–Rust weight difference fell from 0.00030189 to 0.000000907 when both used
SUMA’s center. The remaining arithmetic differences did not change a winner
on this fixture.

## Reproducing a particular build

`suma_sphere_center` uses a private seeded sequence, rounds random scores
to float and follows a BSD-style sort. In fsaverage5, vertices 4315 and 35
tie across a group boundary. Changing their order can change the fit.
C's `qsort` leaves the order of equal scores unspecified. For strict
reproduction, supply the stored RAS center to `map_surface_with_center`.
No weight tolerance or nearest-neighbor tie rule changed.
