"""Build Lesson 14 from the reduced 3 mm mask lesson and validate both affine paths."""
import argparse
import base64
import gzip
import json
import math
from pathlib import Path
import subprocess

import nibabel as nib
import numpy as np

SITE = Path(__file__).resolve().parents[1]
HEAD = SITE / "fixtures/tilt+orig.HEAD"
N = 193
CENTER = (N - 1) // 2
ANGLE = 18


def anatomy():
    # Use only the same low-resolution input as lessons 7 and 8. The 1 mm
    # teaching grid keeps the affine and crosshair exercises in integer mm.
    image = nib.load(SITE / "fixtures/brain-3mm.nii")
    grid = np.asarray(image.dataobj, dtype=np.float64)[:, ::-1, :]
    if grid.shape != (64,) * 3 or np.any(grid % 4) or grid.min() < 0 or grid.max() > 252:
        raise ValueError("Rebuild the reduced volume with tools/mask_brain.py")
    # Block centers in the original crop are 1, 4, ..., 190 on each axis.
    # Linear interpolation in three passes, with zero padding outside the brain.
    coord = (np.arange(N) - 1) / 3 + 1
    lo = np.floor(coord).astype(int)
    for axis in range(3):
        padded = np.pad(grid, [(int(i == axis),) * 2 for i in range(3)])
        weight = (coord - lo).reshape([N if i == axis else 1 for i in range(3)])
        grid = (1 - weight) * padded.take(lo, axis) + weight * padded.take(lo + 1, axis)
    return np.rint(grid).astype(np.uint8).tobytes(order="F")


def affine(deg, dtype="f4"):
    # Rotate about RAS +X through the center, then express the result in DICOM.
    s, c = math.sin(math.radians(deg)), math.cos(math.radians(deg))
    rotation = np.array([[-1, 0, 0], [0, -c, s], [0, s, c]])
    return np.column_stack([rotation, -rotation @ np.full(3, CENTER)]).astype(dtype)


def header(raw, matrices):
    def attr(name, values, kind="integer"):
        if kind == "string":
            body = "'" + values + "~"
            count = len(values) + 1
        else:
            body = " " + " ".join(map(str, values))
            count = len(values)
        return f"\ntype = {kind}-attribute\nname = {name}\ncount = {count}\n{body}\n"

    return "".join([
        attr("TYPESTRING", "3DIM_HEAD_ANAT", "string"),
        attr("IDCODE_STRING", "AFN_Lesson14TiltExample001", "string"),
        attr("HISTORY_NOTE", "AFNI Labs brain-only teaching volume. Simulated 18 degree pitch.", "string"),
        attr("SCENE_DATA", [0, 11, 0, -999, -999, -999, -999, -999]),
        attr("ORIENT_SPECIFIC", [1, 2, 4]),
        attr("ORIGIN", [CENTER, CENTER, -CENTER], "float"),
        attr("DELTA", [-1, -1, 1], "float"),
        attr("IJK_TO_DICOM", matrices["card"].flatten().tolist(), "float"),
        attr("IJK_TO_DICOM_REAL", matrices["real"].flatten().tolist(), "float"),
        attr("BRICK_STATS", [min(raw), max(raw)], "float"),
        attr("DATASET_RANK", [3, 1, 0, 0, 0, 0, 0, 0]),
        attr("DATASET_DIMENSIONS", [N, N, N, 0, 0]),
        attr("BRICK_TYPES", [0]),
        attr("BRICK_FLOAT_FACS", [0], "float"),
        attr("BYTEORDER_STRING", "LSB_FIRST", "string"),
    ]).encode()


def compare(executable, matrices):
    # Stored AFNI coefficients are floats. Simulated pitches use doubles.
    cases = {**matrices, **{str(a): affine(a, "f8") for a in (-40, -18, 0, 1, 18, 27, 40)}}
    for mode, matrix in cases.items():
        for ijk in [(0, 0, 0), (192, 192, 192), (96, 96, 96), (112, 64, 108),
                    (97, 96, 96), (96, 97, 96), (96, 96, 97), (0, 192, 50)]:
            out = subprocess.check_output([executable, HEAD, *map(str, ijk), mode], text=True)
            xyz = matrix @ [*ijk, 1]
            for line, label, expected in zip(out.splitlines(), ["DICOM", "RAS"],
                                              [xyz, xyz * [-1, -1, 1]], strict=True):
                name, *values = line.split()
                assert label == name
                np.testing.assert_allclose(list(map(float, values)), expected, rtol=0, atol=1e-5)
        for q in [(0, 0, 0), (192, 192, 192), (96, 96, 96), (112, 64, 108),
                  (25.36, 67.72, 134.84), (-0.49, 0, 192.49)]:
            xyz = matrix @ [*q, 1]
            for space, point in [("dicom", xyz), ("ras", xyz * [-1, -1, 1])]:
                out = subprocess.check_output([executable, HEAD, *map(str, point), mode, space], text=True)
                frac, voxel = out.splitlines()
                assert frac.startswith("Fractional ") and voxel.startswith("IJK ")
                np.testing.assert_allclose(list(map(float, frac.split()[1:])), q, rtol=0, atol=1e-5)
                assert list(map(int, voxel.split()[1:])) == [math.floor(v + 0.5) for v in q]
        for q in [(-0.51, 96, 96), (96, 192.51, 96), (96, 96, -0.51)]:
            point = matrix @ [*q, 1]
            result = subprocess.run([executable, HEAD, *map(str, point), mode, "dicom"], capture_output=True)
            assert result.returncode == 1 and b"IJK " not in result.stdout
    print(executable, "passed forward, DICOM and RAS lookups and bounds checks at 9 transforms")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--compare", nargs="+", type=Path)
    args = parser.parse_args()
    raw = anatomy()
    matrices = {"real": affine(ANGLE), "card": affine(0)}
    brick = gzip.compress(raw, compresslevel=6, mtime=0)
    js = SITE / "coordinates-data.js"
    meta = dict(size=N, angle=ANGLE, **{k: m.tolist() for k, m in matrices.items()})
    if args.check:
        assert HEAD.read_bytes() == header(raw, matrices)
        assert gzip.decompress(HEAD.with_suffix(".BRIK.gz").read_bytes()) == raw
        obj = json.loads(js.read_text().split("=", 1)[1].rstrip(";\n"))
        assert gzip.decompress(base64.b64decode(obj.pop("brick"))) == raw
        assert obj == meta
    else:
        HEAD.write_bytes(header(raw, matrices))
        HEAD.with_suffix(".BRIK.gz").write_bytes(brick)
        meta["brick"] = base64.b64encode(brick).decode()
        js.write_text("// Generated by tools/coordinates.py\nwindow.coordinateData=" + json.dumps(meta) + ";\n")
    for executable in args.compare or []:
        compare(executable, matrices)


if __name__ == "__main__":
    main()
