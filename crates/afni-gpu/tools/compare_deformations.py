"""Check residual AFNI DICOM-mm pulls on the same grid as a scalar template.

Report full-grid fold checks and masked expansion, displacement and
inverse consistency. Use '-' for methods without a supplied inverse.
"""
import argparse
import csv
from pathlib import Path

import nibabel as nib
import numpy as np
from scipy.ndimage import map_coordinates


def field(path, base):
    image = nib.load(path)
    np.testing.assert_allclose(image.affine, base.affine, rtol=0, atol=1e-4)
    data = image.get_fdata(dtype=np.float32)
    if data.shape == (*base.shape, 1, 3):
        data = data[..., 0, :]
    if data.shape != (*base.shape, 3) or not np.isfinite(data).all():
        raise ValueError(f'invalid three-component pull {path}')
    return data


def det(x, y, z):
    return np.einsum('...i,...i->...', x, np.cross(y, z))


def jacobians(d, grid):
    """Return central differences plus the least of 8 one-sided tests per cell."""
    volume = np.linalg.det(grid)
    derivatives = [np.gradient(d, axis=i) + grid[:, i] for i in range(3)]
    central = det(*derivatives) / volume
    del derivatives
    shape = tuple(v-1 for v in d.shape[:3])
    corners = np.full(shape, np.inf, dtype='f4')
    # At a trilinear cell corner the three columns are its incident edges,
    # oriented along positive IJK. Test all corners in bounded slabs.
    for k in range(0, shape[2], 12):
        block = d[:, :, k:k+13, :]
        least = corners[:, :, k:k+12]
        dx, dy, dz = [np.diff(block, axis=i) + grid[:, i] for i in range(3)]
        for x in (slice(None, -1), slice(1, None)):
            for y in (slice(None, -1), slice(1, None)):
                for z in (slice(None, -1), slice(1, None)):
                    j = det(dx[:, y, z], dy[x, :, z], dz[x, y, :]) / volume
                    np.minimum(least, j, out=least)
    return central, corners


def roundtrip(d, inverse, grid, mask):
    """Compose the inverse at displaced points, excluding off-grid samples."""
    ijk = np.argwhere(mask)
    offsets = d[mask]
    q = ijk + offsets @ np.linalg.inv(grid).T
    ok = ((q >= 0) & (q <= np.array(mask.shape)-1)).all(axis=1)
    if not ok.any():
        raise ValueError('no round-trip samples inside grid')
    p = q[ok].T
    back = np.stack([map_coordinates(component, p, order=1)
                     for component in np.moveaxis(inverse, -1, 0)], axis=1)
    return np.linalg.norm(offsets[ok]+back, axis=1), int((~ok).sum())


def quality(d, grid, mask, inverse=None):
    central, corners = jacobians(d, grid)
    jac = central[mask]
    displacement = np.linalg.norm(d[mask], axis=1)
    result = dict(voxels=central.size, min_J=central.min(), max_J=central.max(),
                  nonpositive_J=int((central <= 0).sum()), cells=corners.size,
                  min_corner_J=corners.min(), cells_nonpositive=int((corners <= 0).sum()),
                  p01_J=np.percentile(jac, 1), median_J=np.median(jac),
                  p99_J=np.percentile(jac, 99),
                  sd_log_J=np.log(jac.astype(float)).std() if jac.min() > 0 else None,
                  median_mm=np.median(displacement), p95_mm=np.percentile(displacement, 95),
                  median_roundtrip_mm=None, p95_roundtrip_mm=None, outside=None)
    if inverse is not None:
        errors, outside = roundtrip(d, inverse, grid, mask)
        result.update(median_roundtrip_mm=np.median(errors),
                      p95_roundtrip_mm=np.percentile(errors, 95), outside=outside)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('base', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--pull', action='append', nargs=3, required=True,
                        metavar=('METHOD', 'FORWARD', 'INVERSE_OR_DASH'))
    args = parser.parse_args()
    base = nib.load(args.base)
    mask = base.get_fdata(dtype=np.float32) > 0
    if mask.ndim != 3 or not mask.any() or base.header.get_xyzt_units()[0] != 'mm':
        parser.error('expected a 3-D template in mm with positive voxels')
    grid = np.diag([-1., -1., 1.]) @ base.affine[:3, :3]
    rows = []
    for method, forward, inverse in args.pull:
        values = quality(field(forward, base), grid, mask,
                         None if inverse == '-' else field(inverse, base))
        rows.append(dict(method=method, **values))
        print(method, values, flush=True)
    with args.output.open('x', newline='') as f:
        writer = csv.DictWriter(f, list(rows[0]))
        writer.writeheader()
        writer.writerows(rows)


if __name__ == '__main__':
    main()
