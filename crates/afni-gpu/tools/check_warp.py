"""Check a combined AFNI DICOM warp and optional mapped scanner-RAS meshes."""
import argparse
import nibabel as nib
import numpy as np

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('prefix', help='afni-register --qwarp output prefix')
    parser.add_argument('--surface', nargs='+', default=[], help='original scanner-RAS surfaces in CLI order')
    args = parser.parse_args()
    field = nib.load(args.prefix+'_WARP.nii')
    d = field.get_fdata(dtype=np.float32)
    if d.ndim != 4 or d.shape[3] != 3 or not np.isfinite(d).all():
        raise ValueError('expected a finite three-frame field')
    signs = np.array([-1.,-1.,1.])
    grid = np.diag(signs) @ field.affine[:3,:3]
    # det(I + dD/dworld) = det(grid + dD/dijk) / det(grid).
    g = np.empty(d.shape+(3,),np.float32)
    for j in range(3):
        g[...,j] = np.gradient(d,axis=j)+grid[:,j]
    det = np.einsum('...i,...i->...',g[...,0,:],np.cross(g[...,1,:],g[...,2,:]))/np.linalg.det(grid)
    print('sampled Jacobian (min,p01,median,p99,max)',np.percentile(det,[0,1,50,99,100]))
    if not (det>0).all():
        raise ValueError('sampled nonpositive Jacobian')
    for i, path in enumerate(args.surface):
        from scipy.ndimage import map_coordinates
        src = nib.load(path)
        out = nib.load(f'{args.prefix}.{i}.surf.gii')
        np.testing.assert_array_equal(src.agg_data('triangle'),out.agg_data('triangle'))
        xyz = out.agg_data('pointset')
        ijk = nib.affines.apply_affine(np.linalg.inv(field.affine),xyz)
        if not np.all((ijk>=0)&(ijk<=np.array(field.shape[:3])-1)):
            raise ValueError('vertex outside base grid')
        # Vertices use the analytic inverse. The dense field samples this map
        # only at voxel centers. Interpolation makes this a distinct check.
        delta = np.stack([map_coordinates(d[...,k],ijk.T,order=1) for k in range(3)],axis=1)
        rms = np.linalg.norm(xyz+signs*delta-src.agg_data('pointset'),axis=1)
        print('vertices',len(xyz),'round-trip mm (median,p95,max)',np.percentile(rms,[50,95,100]))

if __name__=='__main__':
    main()
