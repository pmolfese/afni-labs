"""Bridge the private trace_qwarp.py probes and afni-register restart.

Use the prefix of the first --strain dump, e.g. /private/data/patch1.
Only the three displacement arrays go into the NIfTI checkpoint.
"""
import argparse
import csv
from pathlib import Path

import nibabel as nib
import numpy as np


def checkpoint(prefix, base, output):
    image = nib.load(base)
    dims = tuple(np.loadtxt(prefix.with_suffix('.txt'), max_rows=1)[:3].astype(int))
    if dims != image.shape or image.header.get_xyzt_units()[0] != 'mm':
        raise ValueError('expected the original 3-D base in mm')
    n = int(np.prod(dims))
    field = np.fromfile(prefix.with_suffix('.bin'), dtype='f4', count=3*n)
    if not np.isfinite(field).all():
        raise ValueError('nonfinite displacement')
    ijk = field.reshape((*dims, 3), order='F')
    # DICOM directions. Do not add the grid translation to a vector.
    linear = np.diag([-1., -1., 1.]) @ image.affine[:3, :3]
    warp = nib.Nifti1Image((ijk @ linear.T).astype('f4'), image.affine)
    warp.header.set_xyzt_units('mm')
    if output.exists():
        raise FileExistsError(output)
    nib.save(warp, output)


def trials(prefix, trace):
    path = prefix.with_suffix('.txt')
    header = np.loadtxt(path, max_rows=1)
    raw = np.loadtxt(path, skiprows=1)
    if header.size != 11 or raw.shape[1] != 14:
        raise ValueError('expected --strain patch1.txt')
    low = header[3:6].astype(int)
    widths = header[6:9].astype(int) + 1 - low
    radius = widths.astype('f4') / 2
    with trace.open() as f:
        data = csv.reader(f, delimiter='\t')
        next(data)
        proposals = []
        for row in data:
            if list(map(int, row[2:9])) != [3, *low, *widths]:
                raise ValueError('first box differs from the C trace')
            if row[0] == 'commit':
                winner = np.array(row[11:], dtype='f4')
                break
            proposals.append(row[9:])
        else:
            raise ValueError('missing first commit')
    if not proposals:
        raise ValueError('use --newuoa-through 3 or --newuoa')
    gpu = np.array(proposals, dtype=float)
    xyz = np.vstack([gpu[:, 2:], winner]).astype('f4').reshape(-1, 4, 3)
    # Rust stores voxel-scaled XYZ triples. C takes normalized X, then Y, then Z.
    normalized = xyz / radius
    np.testing.assert_array_equal(normalized * radius, xyz)
    groups = normalized.transpose(0, 2, 1).reshape(-1, 12)
    # Omit C's two stress probes. Keep both final evaluations for independent checks.
    rows = np.vstack([raw[:-3, 2:], groups[:-1], raw[-1, 2:], groups[-1]])
    return raw[:-3], gpu, rows, radius


def improves(values):
    return np.r_[True, values[1:] < np.minimum.accumulate(values)[:-1]]


def compare(prefix, trace, costs, output):
    c, gpu, rows, radius = trials(prefix, trace)
    scores = np.loadtxt(costs)
    if scores.shape != (len(rows), 2):
        raise ValueError('wrong number of costs for these traces')
    np.testing.assert_allclose(scores[:len(c)], c[:, :2], atol=1e-12, rtol=0)
    fixed = scores[len(c):-2]
    common = min(len(c), len(gpu))
    xyz = (c[:, 2:].astype('f4').reshape(-1, 3, 4).transpose(0, 2, 1) * radius)
    delta = np.abs(xyz.reshape(-1, 12)[:common] - gpu[:common, 2:].astype('f4')).max(axis=1)
    print('First differing proposal (one-based)', next(iter(np.flatnonzero(delta) + 1), None))
    print('C costs for C and GPU commits', *scores[-2:, 0])
    print('GPU trials with a different running-best decision under C',
          np.flatnonzero(improves(fixed[:, 0]) != improves(gpu[:, 0])) + 1)
    with output.open('x') as f:
        writer = csv.writer(f)
        writer.writerow(['evaluation', 'C_cost', 'C_penalty', 'C_improves',
                         'GPU_cost', 'GPU_penalty', 'GPU_improves',
                         'C_cost_of_GPU', 'C_penalty_of_GPU', 'C_improves_on_GPU_path',
                         'max_coefficient_difference_voxels'])
        ci, gi, ri = (improves(v[:, 0]) for v in (c, gpu, fixed))
        for i in range(max(len(c), len(gpu))):
            a = [*c[i, :2], ci[i]] if i < len(c) else [''] * 3
            b = [*gpu[i, :2], gi[i], *fixed[i], ri[i]] if i < len(gpu) else [''] * 6
            writer.writerow([i+1, *a, *b, delta[i] if i < common else ''])


def updates(accepted, trace, output):
    """Compare commits in sweep order. A skipped box must not shift subsequent pairs."""
    c = np.loadtxt(accepted, ndmin=2)
    if c.shape[1] != 19:
        raise ValueError('expected level, low/high corners and 12 coefficients')
    with trace.open() as f:
        rows = [row for row in csv.reader(f, delimiter='\t') if row[0] == 'commit']
    if len(rows) != len(c):
        raise ValueError(f'patch count differs, C {len(c)}, GPU {len(rows)}')
    boxes = c[:, :7].astype(int)
    boxes[:, 4:] -= boxes[:, 1:4] - 1
    actual = np.array([r[2:9] for r in rows], dtype=int)
    mismatch = np.flatnonzero((boxes != actual).any(axis=1))
    if len(mismatch):
        raise ValueError(f'first box mismatch at commit {mismatch[0] + 1}')
    radius = boxes[:, None, 4:].astype('f4') / 2
    ref = c[:, 7:].astype('f4').reshape(-1, 3, 4).transpose(0, 2, 1) * radius
    gpu = np.array([r[11:] for r in rows], dtype='f4')
    delta = gpu - ref.reshape(-1, 12)
    names = ['d' + axis + term for term in ('000', '001', '010', '100') for axis in 'xyz']
    with output.open('x') as f:
        writer = csv.writer(f)
        writer.writerow(['commit', 'level', 'i', 'j', 'k', 'nx', 'ny', 'nz', 'max_abs_vox', *names])
        for i, (box, diff) in enumerate(zip(boxes, delta), 1):
            writer.writerow([i, *box, abs(diff).max(), *diff])
    print('Matching ordered boxes', len(c), 'exact coefficient vectors', (delta == 0).all(axis=1).sum())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='mode', required=True)
    for mode, params in [
        ('checkpoint', ['prefix', 'base']),
        ('rows', ['prefix', 'trace']),
        ('compare', ['prefix', 'trace', 'costs']),
        ('updates', ['accepted', 'trace']),
    ]:
        cmd = commands.add_parser(mode)
        for name in [*params, 'output']:
            cmd.add_argument(name, type=Path)
    args = parser.parse_args()
    if args.mode == 'checkpoint':
        checkpoint(args.prefix, args.base, args.output)
    elif args.mode == 'rows':
        with args.output.open('x') as f:
            np.savetxt(f, trials(args.prefix, args.trace)[2], fmt='%.17g')
    elif args.mode == 'updates':
        updates(args.accepted, args.trace, args.output)
    else:
        compare(args.prefix, args.trace, args.costs, args.output)


if __name__ == '__main__':
    main()
