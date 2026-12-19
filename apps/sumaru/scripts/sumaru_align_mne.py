#!/usr/bin/env python3
"""Transfer decimated surface data directly to a target mesh using Sumaru.

Default: centroid translation, then bidirectional normal projection, with no
nearest-node fallback. This follows suma_align_mne.py's geometric workflow;
it does not reconstruct/smooth a full parent or perform spherical registration.
Requires Python 3.9+ and a Sumaru build with surface-map/resample support.
"""

import argparse
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys


def existing_file(value: str) -> Path:
    path = Path(value).expanduser().resolve()
    if not path.is_file():
        raise argparse.ArgumentTypeError(f"File does not exist: {path}")
    return path


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--source", type=existing_file, required=True,
                        help="Decimated anatomical surface defining input vertex order.")
    parser.add_argument("--input", type=existing_file, required=True,
                        help="Source scalar/time-series GIFTI, NIML, or STC file.")
    parser.add_argument("--target", type=existing_file, required=True,
                        help="Destination surface, e.g. std.60.lh.white.gii.")
    parser.add_argument("--output", type=Path, required=True,
                        help="NEW output data FILE ending in .gii or .niml.dset (not a directory).")
    parser.add_argument("--sumaru", default="sumaru", metavar="EXECUTABLE",
                        help="Executable name on PATH or explicit path (default: sumaru).")
    parser.add_argument("--map-output", type=Path,
                        help="NEW map filename; default: OUTPUT.map.json.")
    parser.add_argument("--m2m-output", type=Path,
                        help="Also export the map to this NEW AFNI .niml.M2M file.")
    parser.add_argument("--m2m-ascii", action="store_true",
                        help="Use ASCII for --m2m-output instead of binary.")
    parser.add_argument("--missing-value", choices=("zero", "nan"),
                        help="Unmapped output rows: zero with --m2m-output, otherwise NaN. Missing source samples remain NaN.")
    parser.add_argument("--method", choices=("normal-projection", "closest-triangle", "nearest-node"),
                        default="normal-projection", help="Mapping method (default: normal-projection).")
    alignment = parser.add_mutually_exclusive_group()
    alignment.add_argument("--no-centroid", action="store_true", help="Keep original source coordinates.")
    alignment.add_argument("--affine", type=existing_file,
                           help="Use this source-to-target affine instead of centroid translation.")
    parser.add_argument("--affine-afni", action="store_true",
                        help="Convert --affine from AFNI DICOM basis for RAS input geometry.")
    parser.add_argument("--preview", action="store_true", help="Open exported data and geometric QC; waits until the viewer closes.")
    parser.add_argument("--dry-run", action="store_true", help="Validate paths and print commands without creating outputs.")
    args = parser.parse_args(argv)
    if args.affine_afni and args.affine is None:
        parser.error("--affine-afni requires --affine")
    if args.m2m_ascii and args.m2m_output is None:
        parser.error("--m2m-ascii requires --m2m-output")
    if args.m2m_output:
        args.m2m_output = args.m2m_output.expanduser().resolve()
    args.output = args.output.expanduser().resolve()
    if not (str(args.output).endswith(".gii") or str(args.output).endswith(".niml.dset")):
        parser.error("--output must end in .gii or .niml.dset")
    args.map_output = (args.map_output.expanduser().resolve() if args.map_output
                       else Path(str(args.output) + ".map.json"))
    # shutil.which is the portable Python equivalent of `which sumaru` and
    # also checks an explicitly supplied executable path. No shell is used.
    executable = shutil.which(os.path.expanduser(args.sumaru))
    if executable is None:
        parser.error("Sumaru executable not found or not executable. Add it to PATH or use "
                     "--sumaru /absolute/path/to/sumaru (e.g. target/release/sumaru).")
    args.sumaru = str(Path(executable).resolve())
    return args


def run(args) -> None:
    map_report = Path(str(args.map_output) + ".report.json")
    data_report = Path(str(args.output) + ".json")
    outputs = [args.map_output, map_report, args.output, data_report]
    if args.m2m_output:
        outputs.append(args.m2m_output)
    if len(set(outputs)) != len(outputs):
        raise ValueError("Map, data, and report paths must all be distinct.")
    for path in outputs:
        if path.exists():
            raise ValueError(f"Refusing to overwrite {path}; choose a new output name.")

    mapping = [args.sumaru, "surface-map", "--source", str(args.source),
               "--target", str(args.target), "--method", args.method,
               "--output", str(args.map_output), "--report", str(map_report)]
    if args.affine:
        mapping += ["--affine", str(args.affine)]
        if args.affine_afni:
            mapping += ["--affine-afni"]
    elif not args.no_centroid:
        mapping += ["--centroid"]

    resampling = [args.sumaru, "resample", "--input", str(args.input),
                  "--source-surface", str(args.source), "--target", str(args.target),
                  "--map", str(args.map_output), "--output", str(args.output),
                  "--report", str(data_report)]
    missing = args.missing_value or ("zero" if args.m2m_output else None)
    if missing:
        resampling += ["--missing-value", missing]
    if args.preview:
        resampling += ["--preview"]

    if not args.dry_run:
        for path in outputs:
            path.parent.mkdir(parents=True, exist_ok=True)
    commands = [mapping]
    if args.m2m_output:
        export = [args.sumaru, "map-export-m2m", "--map", str(args.map_output),
                  "--source", str(args.source), "--target", str(args.target),
                  "--output", str(args.m2m_output)]
        if args.m2m_ascii:
            export += ["--ascii"]
        commands.append(export)
    commands.append(resampling)
    for command in commands:
        print("+ " + shlex.join(command), flush=True)
        if not args.dry_run:
            subprocess.run(command, check=True)
    if not args.dry_run:
        if args.m2m_output:
            print(f"AFNI M2M: {args.m2m_output}")
        print(f"Data: {args.output}\nMap: {args.map_output}\n"
              f"Data report: {data_report}\nMap report: {map_report}")


def main(argv=None) -> int:
    args = parse_args(argv)
    try:
        run(args)
    except subprocess.CalledProcessError as error:
        print(f"Sumaru failed (exit {error.returncode}). Remaining steps were not run. "
              "Completed outputs are retained; a preview failure may occur after data was saved.",
              file=sys.stderr)
        return error.returncode if 0 < error.returncode < 256 else 1
    except (OSError, ValueError) as error:
        print(f"Error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
