"""Time the same affine search on CPU and GPU, then the experimental GPU warp."""
import argparse
from pathlib import Path
import re
from statistics import median
import subprocess
from tempfile import TemporaryDirectory
from time import perf_counter

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('base')
    p.add_argument('source')
    p.add_argument('--bin', default='target/release/afni-register')
    p.add_argument('--runs', type=int, default=3)
    p.add_argument('--apply-affine', help='reuse this matrix and benchmark GPU nonlinear stages only')
    args = p.parse_args()
    if args.runs < 1:
        p.error('need at least one run')
    modes = [('cpu', []), ('gpu', [])]
    fixed = []
    if args.apply_affine:
        modes = []
        fixed = ['--apply-affine', args.apply_affine]
    for backend, extra in modes + [('gpu', ['--qwarp']), ('gpu', ['--qwarp', '--hermite'])]:
        rows = []
        for run in range(args.runs + 1):
            with TemporaryDirectory() as tmp:
                cmd = [args.bin, args.base, args.source, str(Path(tmp)/'out'),
                       '--backend', backend, *fixed, *extra]
                t = perf_counter()
                output = subprocess.check_output(cmd, text=True)
                elapsed = perf_counter()-t
                if run == 0:
                    print('Warm-up', backend, extra, output.strip(), flush=True)
                    continue
                row = {k:float(v) for k,v in re.findall(r'([a-z+]+)=([0-9.]+)',output)
                       if k in {'fit','refine','resample','total','trials'}}
                row['wall'] = elapsed
                rows.append(row)
        print(backend, extra, 'median', {k:round(median(r[k] for r in rows),5)
                                         for k in rows[0]}, flush=True)

if __name__ == '__main__':
    main()
