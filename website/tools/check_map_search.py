"""Compare MapIcosahedron's default search, -classic and an optional older build."""
import argparse
import base64
import hashlib
from pathlib import Path
import shutil
import subprocess
import tempfile
from xml.etree import ElementTree
import zlib

DATA = Path(__file__).resolve().parents[1] / 'fixtures/SUMA'
STATES = ('smoothwm', 'inflated', 'sphere', 'sphere.reg')


def measurements(directory, hemi, depth):
    """Compare data independently of timestamps, filenames, and history entries."""
    n = 10*depth*depth + 2
    result = {}
    mi = directory/f'check.teaching_{hemi}.MI.1D'
    rows = [line.split() for line in mi.read_bytes().splitlines()
            if line.strip() and line.split()[0].isdigit()]
    if len(rows) != n or any(len(r) != 7 or int(r[0]) != i for i,r in enumerate(rows)):
        raise ValueError(f'Unexpected map shape in {mi}')
    result['map'] = hashlib.sha256(b' '.join(b' '.join(r) for r in rows)).digest()
    for state in STATES:
        path = directory/f'check.{hemi}.{state}.gii'
        arrays = ElementTree.parse(path).findall('DataArray')
        if len(arrays) != 2:
            raise ValueError(f'Expected two arrays in {path}')
        for array, count, intent in zip(arrays, (n, 20*depth*depth), ('POINTSET','TRIANGLE')):
            buf = base64.b64decode(array.findtext('Data'))
            if array.get('Encoding') == 'GZipBase64Binary':
                buf = zlib.decompress(buf)
            if array.get('Intent') != 'NIFTI_INTENT_'+intent or len(buf) != count*12:
                raise ValueError(f'Unexpected {intent} array in {path}')
            result[state, intent] = hashlib.sha256(buf).digest()
    for name in ('thickness', 'aparc.a2009s.annot'):
        path = directory/f'check.{hemi}.{name}.niml.dset'
        text = path.read_bytes()
        for tag in (b'INDEX_LIST', b'SPARSE_DATA'):
            values = text.split(b'<'+tag,1)[1].split(b'>',1)[1].split(b'<',1)[0].split()
            if len(values) != n:
                raise ValueError(f'Expected {n} values in {path} {tag}')
            result[name, tag] = hashlib.sha256(b' '.join(values)).digest()
    return result


def run(binary, hemi, depth, classic=False):
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        spec = f'teaching_{hemi}.spec'
        thickness = f'{hemi}.thickness.gii.dset'
        # The spec automatically maps the annotation with nearest neighbor.
        for name in [spec, thickness, f'{hemi}.aparc.a2009s.annot.niml.dset',
                     *(f'{hemi}.{state}.gii' for state in STATES)]:
            shutil.copyfile(DATA/name, work/name)
        command = [binary, '-spec', spec, '-ld', str(depth), '-prefix', 'check.',
                   '-dset_map', thickness, '-write_nodemap']
        if classic:
            command.append('-classic')
        subprocess.run(command, cwd=work, check=True)
        return measurements(work, hemi, depth)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('current', type=Path)
    parser.add_argument('--before', type=Path, help='MapIcosahedron before the grid search')
    parser.add_argument('--depths', nargs='+', type=int, default=[60,141])
    args = parser.parse_args()
    failures = []
    for depth in args.depths:
        for hemi in ('lh',):
            ref = run(args.current.resolve(), hemi, depth)
            variants = [('classic', args.current)]
            if args.before:
                variants.append(('before', args.before))
            for name, binary in variants:
                other = run(binary.resolve(), hemi, depth, name == 'classic')
                changed = [k for k in ref if ref[k] != other[k]]
                print(f'{hemi} LD {depth}, default vs {name}', changed or 'identical')
                if changed:
                    failures.append((hemi,depth,name,changed))
    if failures:
        raise SystemExit(f'Differences in output arrays: {failures}')


if __name__ == '__main__':
    main()
