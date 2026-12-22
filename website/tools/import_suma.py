"""Prepare left cortical files and a brain-only teaching volume from a SUMA directory."""
import argparse
import re
from pathlib import Path

import nibabel as nib
import numpy as np

SITE = Path(__file__).resolve().parents[1]
DEST = SITE / 'fixtures/SUMA'
STATES = ('smoothwm', 'inflated', 'sphere', 'sphere.reg')


def brain(src):
    # Use only the intersection of the brain mask and intracranial aseg labels.
    # Never read T1, SurfVol, full-head scans, or QC images.
    imgs = [nib.load(src / (name + '.nii.gz')) for name in ('brain.finalsurfs', 'brainmask', 'aseg')]
    for img in imgs:
        assert img.shape == (256,)*3
        np.testing.assert_allclose(img.affine, imgs[0].affine, atol=1e-4)
    a, mask, labels = [np.asarray(img.dataobj) for img in imgs]
    assert a.dtype == np.uint8 and nib.aff2axcodes(imgs[0].affine) == ('L','I','A')
    allowed = [2,3,4,5,7,8,10,11,12,13,14,15,16,17,18,24,26,28,41,42,43,44,
               46,47,49,50,51,52,53,54,58,60,77,251,252,253,254,255]
    keep = (mask > 0) & np.isin(labels, allowed)
    out = np.where(keep, a, 0).astype(np.uint8)
    assert np.count_nonzero(out) > 0 and not out[~keep].any()
    # Replace the entire original header, including scanner origin and extensions.
    affine = [[-1,0,0,128],[0,0,1,-128],[0,-1,0,128],[0,0,0,1]]
    img = nib.Nifti1Image(out, np.array(affine, float))
    img.set_qform(img.affine, 1)
    img.set_sform(img.affine, 1)
    img.header.set_xyzt_units('mm')
    nib.save(img, DEST/'brain.nii.gz')
    print('Retained', np.count_nonzero(out), 'brain voxels')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path)
    src = parser.parse_args().source.resolve()
    DEST.mkdir(parents=True, exist_ok=True)
    brain(src)
    # A fresh minimal spec avoids source paths, host names, history and unused surfaces.
    for prefix in ('', 'std.60.'):
        states = STATES if not prefix else STATES[:2]
        spec = ['Group = teaching']
        for state in states:
            spec.append('StateDef = ' + ('std.' if prefix else '') + state)
        for state in states:
            parent = 'SAME' if state == 'smoothwm' else prefix+'lh.smoothwm.gii'
            spec.extend(['', 'NewSurface', '    SurfaceFormat = ASCII', '    SurfaceType = GIFTI',
                         '    SurfaceName = '+prefix+'lh.'+state+'.gii', '    LocalDomainParent = '+parent,
                         '    SurfaceState = '+('std.' if prefix else '')+state, '    EmbedDimension = 3',
                         '    Anatomical = '+('Y' if state == 'smoothwm' else 'N')])
            if state == 'smoothwm':
                spec.append('    LabelDset = '+prefix+'lh.aparc.a2009s.annot.niml.dset')
        (DEST/(prefix+'teaching_lh.spec')).write_text('\n'.join(spec)+'\n')
    names = ['lh.'+state+'.gii' for state in STATES]
    names += ['std.60.lh.smoothwm.gii','std.60.lh.inflated.gii','std.141.lh.inflated.gii',
              'std.141.lh.sphere.reg.gii','lh.sulc.gii.dset','lh.thickness.gii.dset']
    for name in names:
        raw = (src/name).read_bytes()
        # Strip personal and acquisition metadata without re-encoding data arrays.
        clean = re.sub(rb'<MD>\s*<Name><!\[CDATA\[(?:UserName|Date|date|UniqueID)\]\]></Name>.*?</MD>',
                       b'',raw,flags=re.S)
        assert re.findall(b'<Data>(.*?)</Data>',raw,re.S) == re.findall(b'<Data>(.*?)</Data>',clean,re.S)
        (DEST/name).write_bytes(clean)
    for name in ['lh.aparc.a2009s.annot.niml.dset'] + [
            'std.60.lh.'+s+'.niml.dset' for s in ('curv','sulc','thickness','aparc.a2009s.annot')]:
        header, data = (src/name).read_bytes().split(b'<SPARSE_DATA',1)
        for attr in (b'filename', b'label'):
            header = re.sub(attr+b'="[^"]*"',attr+b'="'+name.encode()+b'"',header)
        header = re.sub(rb'self_idcode="[^"]*"', b'self_idcode="AFN_teaching_'+name.encode()+b'"',header)
        (DEST/name).write_bytes(header+b'<SPARSE_DATA'+data)
    mi, = src.glob('std.60.*_lh.MI.1D')
    (DEST/'std.60.teaching_lh.MI.1D').write_text(''.join(
        line for line in mi.read_text().splitlines(True) if line.strip() and line.split()[0].isdigit()))


if __name__ == '__main__':
    main()
