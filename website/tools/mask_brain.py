"""Build a 3 mm, anterior-up float mask example from the masked teaching brain."""
from pathlib import Path
import nibabel as nib
import numpy as np

site = Path(__file__).resolve().parents[1]
brain = np.asarray(nib.load(site/'fixtures/SUMA/brain.nii.gz').dataobj)
# Take a 192 mm cube and average each 3×3×3 block. Reduce intensity precision to six bits before export.
cube = brain.transpose(0,2,1)[::-1,::-1,::-1][30:222,34:226,46:238]
assert np.count_nonzero(cube) == np.count_nonzero(brain)
values = cube.reshape(64,3,64,3,64,3).mean(axis=(1,3,5))
affine = [[3,0,0,-96],[0,-3,0,96],[0,0,3,-96],[0,0,0,1]]
quantized = 4 * np.clip(np.rint(values / 4), 0, 63)
img = nib.Nifti1Image(quantized.astype('f4'),np.array(affine,float))
img.set_qform(img.affine, 1)
img.set_sform(img.affine, 1)
img.header.set_xyzt_units('mm')
nib.save(img,site/'fixtures/brain-3mm.nii')
