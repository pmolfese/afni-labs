"""Compare nearest-neighbor FreeSurfer aparc+aseg pulls on a common template.

Input label maps use FreeSurfer IDs. The AFNI DK atlases use REN IDs.
Pass the AFNI 2000 lookup table explicitly. Keep subject data outside Git.
"""
import argparse
import csv
import io
from pathlib import Path
import subprocess

import nibabel as nib
import numpy as np


def same_grid(image, base):
    if image.shape[:3] != base.shape[:3]:
        raise ValueError('grid dimensions differ')
    np.testing.assert_allclose(image.affine, base.affine, atol=1e-4, rtol=0)


def labels(image):
    x = np.asarray(image.dataobj)
    if x.ndim != 3 or not np.isfinite(x).all() or x.min() < 0 or x.max() >= 65536:
        raise ValueError('expected one nonnegative 3-D segmentation')
    integer = x.astype(np.int32)
    if not np.array_equal(x, integer):
        raise ValueError('non-integer ROI values, check nearest-neighbor interpolation')
    return integer


def n27_atlas(base, tt_path, atlas):
    """Sample TT_N27 labels at MNI_caez_N27 centers using the AFNI header warp."""
    from scipy.ndimage import map_coordinates

    tt = nib.load(tt_path)
    same_grid(atlas, tt)
    if len(tt.header.info.get('WARP_DATA', [])) != 360:
        raise ValueError('expected TT_N27+tlrc.HEAD with its 12-piece transform')
    flip = np.diag([-1., -1., 1., 1.])
    to_dicom = flip @ base.affine
    to_ijk = np.linalg.inv(flip @ tt.affine)
    target = base.get_fdata(dtype=np.float32)
    anatomy = tt.get_fdata(dtype=np.float32).squeeze()
    replay = np.empty_like(target)
    result = np.empty(base.shape, dtype=np.int32)
    regions = labels(atlas)
    # Vecwarp reads DICOM xyz. Bound the text conversion to one slab at a time.
    for k in range(0, base.shape[2], 12):
        sl = np.s_[:, :, k:k+12]
        shape = target[sl].shape
        ijk = np.indices(shape).reshape(3, -1).T
        ijk[:, 2] += k
        buf = io.BytesIO()
        np.savetxt(buf, nib.affines.apply_affine(to_dicom, ijk), fmt='%.8g')
        out = subprocess.run(['Vecwarp', '-apar', tt_path, '-forward', '-input', '-'],
                             input=buf.getvalue(), stdout=subprocess.PIPE, check=True)
        xyz = np.fromstring(out.stdout.decode('ascii'), sep=' ').reshape(ijk.shape)
        coords = nib.affines.apply_affine(to_ijk, xyz).T.reshape((3, *shape))
        replay[sl] = map_coordinates(anatomy, coords, order=1)
        result[sl] = map_coordinates(regions, coords, order=0)
    mask = target > 0
    r = np.corrcoef(target[mask], replay[mask])[0, 1]
    print(f'Colin27 intensity replay, positive template voxels, r={r:.7f}')
    if not r > 0.99:
        raise ValueError('check Colin27 template and transform before comparing labels')
    return result


def lookup(path):
    entries = {}
    for line in path.read_text().splitlines():
        fields = line.split()
        if fields and fields[0].isdigit():
            fs_id, name, _, ren = fields[:4]
            entries[int(ren)] = (int(fs_id), name)
    return entries


def counts(target, prediction, ids):
    """Keep false positives even where the reference is background."""
    if target.shape != prediction.shape:
        raise ValueError('different label shapes')
    def hist(x):
        return np.bincount(x.ravel(), minlength=max(ids)+1)[ids]

    nref = hist(target)
    nout = hist(prediction)
    intersection = hist(target[target == prediction])
    if not np.all(nref):
        raise ValueError('missing reference ROI')
    return nref, nout, intersection, 2.0 * intersection / (nref + nout)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('base', type=Path)
    p.add_argument('lut', type=Path, help='afni_fs_aparc+aseg_2000.txt')
    p.add_argument('atlas', type=Path, help='FS.afni.MNI2009c_asym or FS.afni.TTN27')
    p.add_argument('output', type=Path, help='new CSV file')
    p.add_argument('--tt-n27', type=Path, help='TT_N27+tlrc.HEAD for an MNI_caez_N27 base')
    p.add_argument('--synthseg', type=Path, help='optional SynthSeg --parc on the base grid')
    p.add_argument('--labels', nargs=2, action='append', required=True, metavar=('METHOD', 'NIFTI'))
    args = p.parse_args()
    lut = lookup(args.lut)
    base, atlas = nib.load(args.base), nib.load(args.atlas)
    if len(base.shape) != 3:
        p.error('expected a 3-D template')
    if args.tt_n27:
        ren = n27_atlas(base, args.tt_n27, atlas)
    else:
        same_grid(atlas, base)
        ren = labels(atlas)
    remap = np.full(65536, -1, dtype=np.int32)
    for key, (code, _) in lut.items():
        remap[key] = code
    ref = remap[ren]
    if ref.min() < 0:
        p.error('atlas contains an unmapped AFNI ID')
    ids = np.unique(ref[ref != 0])
    references = {'AFNI FS': ref}
    if args.synthseg:
        synth = nib.load(args.synthseg)
        same_grid(synth, base)
        references['SynthSeg'] = labels(synth)
    by_id = {code: (key, name) for key, (code, name) in lut.items()}
    valid = set(by_id)
    rows = []
    if len(dict(args.labels)) != len(args.labels):
        p.error('duplicate method name')
    for method, path in args.labels:
        image = nib.load(path)
        same_grid(image, base)
        pred = labels(image)
        unknown = set(np.unique(pred)) - valid
        if unknown:
            p.error(f'unknown FreeSurfer IDs {unknown}')
        for reference, target in references.items():
            a, b, ab, scores = counts(target, pred, ids)
            print(f'{reference:10} {method:16} n={len(ids)} mean={scores.mean():.6f}')
            for code, nref, nout, both, score in zip(ids, a, b, ab, scores):
                key, name = by_id[code]
                rows.append([reference, method, code, key, name,
                             'cortical' if name.startswith('ctx-') else 'other',
                             nref, nout, both, score])
    with args.output.open('x', newline='') as f:
        writer = csv.writer(f)
        writer.writerow(['reference', 'method', 'fs_id', 'ren_id', 'region', 'group',
                         'reference_voxels', 'warped_voxels', 'intersection', 'dice'])
        writer.writerows(rows)


if __name__ == '__main__':
    main()
