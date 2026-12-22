"""Resample the teaching cortex onto the existing 10,242-node functional domain."""
from pathlib import Path
import subprocess
import sys

import nibabel as nib
import numpy as np

site = Path(__file__).resolve().parents[1]
sphere = Path(sys.argv[1]).resolve()
buf = subprocess.check_output(['cargo','run','--locked','--release','--bin','starter','--',sphere], cwd=site)
xyz = np.frombuffer(buf, dtype='<f4').reshape(10242, 3)
faces = nib.load(sphere).darrays[1].data
assert np.isfinite(xyz).all() and faces.shape == (20480, 3)
output = nib.gifti.GiftiImage(darrays=[
    nib.gifti.GiftiDataArray(xyz, intent='NIFTI_INTENT_POINTSET'),
    nib.gifti.GiftiDataArray(faces, intent='NIFTI_INTENT_TRIANGLE')])
output.darrays[1].coordsys = None
nib.save(output, site/'fixtures/SUMA/starter.lh.smoothwm.gii')
