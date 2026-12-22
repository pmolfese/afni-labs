"""Compare aligned scalar images and, optionally, their matching DICOM pulls."""
import argparse
from pathlib import Path

import nibabel as nib
import numpy as np


def local_cc_squared(x, y, mask):
    """Mean squared Pearson over 9³ windows, centered inside the fixed mask."""
    from scipy.ndimage import uniform_filter

    def mean(data):
        return uniform_filter(data, size=9, mode='constant', output=np.float64)[mask]

    x, y = x.astype(np.float64), y.astype(np.float64)
    a, b = mean(x), mean(y)
    va, vb = mean(x*x) - a*a, mean(y*y) - b*b
    cov = mean(x*y) - a*b
    # A constant window contributes zero. Keep a common denominator across fits.
    valid = (va > 1e-6) & (vb > 1e-6)
    return (cov[valid]**2 / (va[valid]*vb[valid])).sum() / mask.sum()


def compare(base, reference, trial, fields, distance_map=None, local_cc=False):
    if distance_map:
        if not fields:
            raise ValueError('a distance map requires both displacement fields')
        if not str(distance_map).endswith(('.nii', '.nii.gz')):
            raise ValueError('use .nii or .nii.gz for the distance map')
        if Path(distance_map).exists():
            raise FileExistsError(distance_map)
    grid = nib.load(base)
    x = grid.get_fdata(dtype=np.float32)
    if x.ndim != 3:
        raise ValueError('provide a single 3D base')
    mask = x > 0
    if not np.isfinite(x).all() or not mask.any():
        raise ValueError('base must be finite with a nonempty positive mask')

    def read(path, shape, masked=True):
        image = nib.load(path)
        np.testing.assert_allclose(image.affine, grid.affine, atol=1e-4, rtol=0)
        values = image.get_fdata(dtype=np.float32)
        if values.ndim == 5 and values.shape[3] == 1:
            values = values[:, :, :, 0, :]
        if values.shape != shape or not np.isfinite(values).all():
            raise ValueError(f'invalid shape or values in {path}')
        return values[mask].astype(np.float64) if masked else values

    def scalar(path):
        y = read(path, x.shape, masked=False)
        if local_cc:
            print(Path(path).name, 'local mean r² (9³)', round(local_cc_squared(x, y, mask), 6))
        return y[mask].astype(np.float64)

    a, b = scalar(reference), scalar(trial)
    correlations = np.corrcoef([x[mask], a, b])
    print(Path(trial).name, 'base > 0 voxels', len(a),
          'Pearson (base/reference, base/trial, reference/trial)',
          *np.round(correlations[np.triu_indices(3, 1)], 6),
          'RMS', round(np.mean((a - b)**2)**0.5, 5))
    if fields:
        ref, fit = (read(p, x.shape + (3,)) for p in fields)
        delta = fit - ref
        for label, values in [('reference', ref), ('trial', fit), ('difference', delta)]:
            print(label, 'mm (median,p95,max)',
                  np.percentile(np.linalg.norm(values, axis=1), [50, 95, 100]))
        distance = np.linalg.norm(delta, axis=1)
        print('mean trial minus reference DICOM vector (mm)', delta.mean(axis=0))
        print('fraction above 2 mm and 5 mm', (distance > 2).mean(), (distance > 5).mean())
        peak = np.flatnonzero(mask)[distance.argmax()]
        ijk = np.array(np.unravel_index(peak, mask.shape))
        ras = nib.affines.apply_affine(grid.affine, ijk)
        print('largest difference at IJK', ijk, 'DICOM mm', ras * [-1, -1, 1])
        if distance_map:
            # Keep base geometry, without carrying scalar input scaling or metadata.
            data = np.zeros(x.shape, dtype=np.float32)
            data[mask] = distance
            out = nib.Nifti1Image(data, grid.affine)
            if isinstance(grid, nib.Nifti1Image):
                for form in ('qform', 'sform'):
                    matrix, code = getattr(grid, 'get_' + form)(coded=True)
                    getattr(out, 'set_' + form)(matrix, int(code))
            out.header.set_xyzt_units('mm')
            out.header['descrip'] = 'Euclidean pull difference in mm within base > 0'
            nib.save(out, distance_map)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('base')
    parser.add_argument('reference')
    parser.add_argument('trial')
    parser.add_argument('--local-cc', action='store_true',
                        help='also report radius-four local mean squared correlation (requires scipy)')
    parser.add_argument('--fields', nargs=2, metavar=('REFERENCE', 'TRIAL'),
                        help='DICOM fields with identical affine inclusion and source space')
    parser.add_argument('--distance-map', metavar='NEW_NIFTI',
                        help='save vector difference magnitude in mm, zero outside base > 0')
    args = parser.parse_args()
    if args.distance_map and not args.fields:
        parser.error('--distance-map requires --fields')
    compare(args.base, args.reference, args.trial, args.fields, args.distance_map, args.local_cc)
