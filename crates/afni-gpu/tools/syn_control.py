"""Fit one ANTs SyN-only control on the same grid as afni-register.

Use an already affine-resampled source. Requires antspyx, numpy and
nibabel. Choose a fresh output directory outside the checkout.
"""
import argparse
import time
from pathlib import Path

import ants
import nibabel as nib
import numpy as np


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('base', type=Path)
    parser.add_argument('aligned', type=Path)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    base, aligned = (nib.load(p) for p in (args.base, args.aligned))
    if len(base.shape) != 3 or base.shape != aligned.shape:
        raise ValueError("expected two scalar volumes on a common grid")
    np.testing.assert_allclose(base.affine, aligned.affine, atol=1e-4, rtol=0)
    args.output.mkdir(mode=0o700)
    fixed, moving = (ants.image_read(str(p)) for p in (args.base, args.aligned))
    print("ANTsPy", ants.__version__, flush=True)
    start = time.perf_counter()
    result = ants.registration(
        fixed=fixed, moving=moving, type_of_transform='SyNOnly',
        initial_transform='Identity', syn_metric='CC', syn_sampling=4,
        grad_step=0.1, flow_sigma=3, total_sigma=0,
        reg_iterations=(100, 70, 50, 20), singleprecision=True,
        outprefix=str(args.output / "syn"), verbose=True,
    )
    print("registration wall seconds", time.perf_counter() - start, flush=True)
    save_control(base, args.output, result["fwdtransforms"], result["warpedmovout"])


def save_control(base, output, transforms, warped):
    # Some ANTs versions write an explicit identity initialization.
    # Never discard a fitted affine when comparing residuals.
    if len(transforms) == 2 and transforms[1].endswith(".mat"):
        affine = ants.read_transform(transforms[1])
        np.testing.assert_array_equal(affine.parameters, np.r_[np.eye(3).ravel(), np.zeros(3)])
        transforms = transforms[:1]
    if len(transforms) != 1 or not transforms[0].endswith(".nii.gz"):
        raise ValueError(f"expected only the forward displacement, got {transforms}")
    # Use ITK's vector reader to get LPS components, then store them as
    # scalar frames for AFNI. Check direction by replaying with 3dNwarpApply.
    warp = ants.image_read(transforms[0]).numpy()
    if warp.shape != base.shape + (3,) or not np.isfinite(warp).all():
        raise ValueError("invalid SyN pull")
    for name, data in [('warp', warp), ('image', warped.numpy())]:
        image = nib.Nifti1Image(data.astype('f4'), base.affine)
        image.header.set_xyzt_units('mm')
        nib.save(image, output / f'{name}.nii')


if __name__ == '__main__':
    main()
