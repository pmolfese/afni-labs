"""Independent QA of an affine registration. Requires numpy and nibabel."""
import argparse
from pathlib import Path
import nibabel as nib
import numpy as np

def read_matrix(filename):
    rows = np.loadtxt(filename).reshape(3, 4)
    flip = np.diag([-1., -1., 1., 1.])
    return flip @ np.vstack((rows, [0, 0, 0, 1])) @ flip

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('base')
    p.add_argument('reference', help='AFNI base-to-source .aff12.1D')
    p.add_argument('prefix', help='Rust registration output prefix')
    p.add_argument('--replay', help='3dAllineate -float -final linear -1Dmatrix_apply result')
    p.add_argument('--compare', nargs='*', default=[], help='other aligned images on the base grid')
    p.add_argument('--surface', nargs='+', default=[], help='source smoothwm GIFTIs already in scanner RAS mm')
    a = p.parse_args()
    ref = nib.load(a.base)
    x = ref.get_fdata()
    def volume(path):
        image = nib.load(path)
        np.testing.assert_allclose(image.affine, ref.affine, atol=1e-4, rtol=0)
        v = image.get_fdata()
        if v.shape != x.shape or not np.isfinite(v).all():
            raise ValueError('invalid image')
        return v
    aligned = volume(a.prefix+'.nii')
    for path in [a.prefix+'.nii', *a.compare]:
        y = volume(path)
        inside = x>0
        overlap = inside & (y>0)
        print(Path(path).name, 'Pearson (grid, base>0, both>0)',
              *[round(np.corrcoef(u,v)[0,1],6) for u,v in
                [(x.ravel(),y.ravel()),(x[inside],y[inside]),(x[overlap],y[overlap])]])
    if a.replay:
        err = aligned-volume(a.replay)
        print('AFNI replay RMS / max',np.sqrt(np.mean(err**2)),np.max(abs(err)))
    # AFNI matrices pull base to source. Surface vertices go the other way.
    reference = np.linalg.inv(read_matrix(a.reference))
    fitted = np.linalg.inv(read_matrix(a.prefix+'.aff12.1D'))
    for filename in a.surface:
        vertices, = nib.load(filename).get_arrays_from_intent('NIFTI_INTENT_POINTSET')
        xyz = nib.affines.apply_affine(fitted,vertices.data)
        delta = np.linalg.norm(xyz-nib.affines.apply_affine(reference,vertices.data),axis=1)
        ijk = np.rint(nib.affines.apply_affine(np.linalg.inv(ref.affine),xyz)).astype(int)
        valid = np.all((ijk>=0)&(ijk<ref.shape),axis=1)
        print(Path(filename).name,len(xyz),'inside grid',valid.mean(),
              'positive base fraction',np.sum(x[tuple(ijk[valid].T)]>0)/len(xyz),
              'vs reference mm p50/p95/max',np.percentile(delta,[50,95,100]))

if __name__=='__main__':
    main()
