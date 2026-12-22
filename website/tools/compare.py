"""Compare the guide's Rust examples to local AFNI-linked C executables."""
from pathlib import Path
from subprocess import check_output
import argparse
import math

SITE = Path(__file__).resolve().parents[1]
DATA = SITE.parent / "crates/afni-io/tests/data"
EXAMPLES = SITE / "target/debug/examples"


def run(exe, *args):
    return check_output([exe, *args], text=True).splitlines()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset_c", type=Path)
    parser.add_argument("fdr_c", type=Path)
    parser.add_argument("series_c", type=Path)
    parser.add_argument("ttest_c", type=Path)
    args = parser.parse_args()
    files = ["volume/timeseries+orig.HEAD", "volume/stat.nii", "volume/fdr+orig.HEAD"]
    files += [f"surface/{kind}_asc.{fmt}.dset"
              for kind in ("dense", "sparse") for fmt in ("niml", "gii")]
    for file in files:
        for suffix in ("", "[1,0,1]"):
            path = str(DATA / file) + suffix
            c = run(args.dataset_c.resolve(), path)
            rs = run(EXAMPLES / "dataset", path, *(["42"] if "sparse" in file else []))
            if not c or c != rs:
                raise ValueError((path, c, rs))
    print("14 dataset comparisons passed")
    path = str(DATA / "volume/fdr+orig.HEAD") + "[1,0,1]"
    for threshold in ("0", "1.5", "2.5", "4", "10"):
        c = run(args.fdr_c.resolve(), path, threshold)
        rs = run(EXAMPLES / "fdr", path, threshold)
        if len(c) != 3 or len(rs) != 3 or rs[0] != rs[2]:
            raise ValueError((threshold, c, rs))
        for left, right in zip(c, rs):
            la, a = left.rsplit(" ", 1)
            lb, b = right.rsplit(" ", 1)
            if la != lb or not math.isclose(float(a), float(b), abs_tol=1e-6):
                raise ValueError((threshold, left, right))
    print("5 FDR comparisons passed")

    def check_numbers(c_path, example, *inputs):
        left = run(c_path.resolve(), *inputs)
        right = run(EXAMPLES / example, *inputs)
        if not left or len(left) != len(right):
            raise ValueError((inputs, left, right))
        for c_line, rs_line in zip(left, right):
            a, b = c_line.split(), rs_line.split()
            if len(a) != 2 or len(b) != 2 or any(
                not math.isclose(float(x), float(y), abs_tol=1e-6)
                for x, y in zip(a, b)
            ):
                raise ValueError((inputs, c_line, rs_line))

    for row in range(42):
        check_numbers(args.series_c, "series", DATA / "surface/ts_groups.niml.dset", str(row))
    print("42 time series with Pearson and Spearman comparisons passed")
    for df in ("10", "23", "60", "120"):
        for t in ("0", "0.5", "2.5", "3", "6"):
            check_numbers(args.ttest_c, "ttest", df, t)
    print("20 two-sided t-test comparisons passed")


if __name__ == "__main__":
    main()
