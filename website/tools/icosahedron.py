"""Build the MapIcosahedron lesson from Rust output. Compare to local SUMA."""
import argparse
import base64
import json
import math
from pathlib import Path
import struct
from subprocess import check_output
import zlib

SITE = Path(__file__).resolve().parents[1]
DATA = SITE / 'fixtures/SUMA'
EXAMPLE = SITE / 'target/debug/examples/map_icosahedron'


def gifti(name, fmt, array=0):
    parts = (DATA / name).read_text().split('<Data>')
    buf = base64.b64decode(parts[array+1].split('</Data>')[0])
    if 'GZipBase64Binary' in parts[array].split('<DataArray')[-1]:
        buf = zlib.decompress(buf)
    return list(struct.iter_unpack('<'+fmt, buf))


def packed(fmt, rows):
    return base64.b64encode(b''.join(struct.pack('<'+fmt, *r) for r in rows)).decode()


def compare(rows, ref, ld):
    assert len(rows) == len(ref)
    error = [0.0]*3
    for r, c in zip(rows, ref):
        assert r[:4] == c[:4], (ld, r, c)
        assert all(math.isfinite(x) for x in r+c)
        assert min(r[4:7]) >= 0 and abs(sum(r[4:7])-1) < 1e-6
        delta = (max(abs(r[i]-c[i]) for i in range(4,7)),
                 math.dist(r[7:10], c[7:10]), abs(r[10]-c[10]))
        error = list(map(max, error, delta))
    print(f'LD {ld}, {len(rows)} matching triples. Max weight, XYZ, thickness errors', error)
    assert max(error) < 0.0001


def read_rows(binary, ld, *flags):
    lines = check_output([binary, DATA, str(ld), *flags], text=True).splitlines()
    return [list(map(float, line.split())) for line in lines]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true')
    parser.add_argument('--compare', type=Path, metavar='MAP_ICOSAHEDRON_C')
    args = parser.parse_args()
    source = gifti('lh.sphere.reg.gii', '3f')
    thickness = gifti('lh.thickness.gii.dset', 'f')
    assert len(source) == len(thickness) == 151390
    # Keep the first definition of zero. This NIML file pads its table
    # with additional "undefined" entries that also have key zero.
    table = {}
    for line in check_output([EXAMPLE, DATA, '1', '--label-table'], text=True).splitlines():
        key, r, g, b, name = line.split(maxsplit=4)
        table.setdefault(int(key), [name, [round(255*float(x)) for x in (r,g,b)]])
    used = set()
    snapshot = {}
    for ld in (1, 4, 12, 30, 60):
        lines = check_output([EXAMPLE, DATA, str(ld), '--target'], text=True).splitlines()
        n, nf = map(int, lines[1].split())
        assert (n, nf) == (10*ld*ld+2, 20*ld*ld)
        points = [tuple(map(float,s.split()[:3])) for s in lines[2:n+2]]
        faces = [tuple(map(int,s.split()[:3])) for s in lines[n+2:]]
        rows = read_rows(EXAMPLE, ld)
        parcels = read_rows(EXAMPLE, ld, '--labels')
        assert len(rows) == len(parcels) == n and len(faces) == nf
        keys, winners = [], []
        for r, p in zip(rows, parcels):
            assert r[:10] == p[:10] and len(p) == 15
            winner = r[1:4].index(p[11])
            assert p[10] == p[12+winner] and p[4+winner] == max(p[4:7])
            keys.append(list(map(int, p[12:])))
            used.update(keys[-1])
            winners.append([winner])
        print(f'LD {ld}, {sum(len(set(k)) > 1 for k in keys)} triangles spanning label boundaries')
        if args.compare:
            compare(rows, read_rows(args.compare.resolve(), ld), ld)
            ref = read_rows(args.compare.resolve(), ld, '--labels')
            assert len(ref) == n
            for r, c in zip(parcels, ref):
                assert r[:4] == c[:4] and r[10:] == c[10:], (ld, r, c)
        if ld == 60:
            # Independent AFNI outputs from the original MapIcosahedron run.
            assert faces == gifti('std.60.lh.smoothwm.gii', '3i', 1)
            xyz = gifti('std.60.lh.smoothwm.gii', '3f')
            meta = (DATA/'std.60.teaching_lh.MI.1D').read_text().splitlines()
            mi = [list(map(float,s.split())) for s in meta if s.strip() and s.split()[0].isdigit()]
            niml = (DATA/'std.60.lh.thickness.niml.dset').read_text()
            vals = list(map(float,niml.split('<SPARSE_DATA')[1].split('>',1)[1].split('<')[0].split()))
            annot = (DATA/'std.60.lh.aparc.a2009s.annot.niml.dset').read_text()
            saved = annot.split('<SPARSE_DATA')[1].split('>',1)[1].split('<')[0]
            assert list(map(int, saved.split())) == [p[10] for p in parcels]
            assert len(mi) == len(xyz) == len(vals) == n
            compare(rows, [m+list(p)+[v] for m,p,v in zip(mi,xyz,vals)], ld)
        nodes, values, lengths = [], [], []
        for i, r in enumerate(rows):
            assert r[0] == i
            ids = list(map(int, r[1:4]))
            nodes.append(ids)
            values.append([thickness[j][0] for j in ids])
            assert abs(sum(a*b for a,b in zip(values[-1], r[4:7]))-r[10]) < 1e-6
            a,b,c = [source[j] for j in ids]
            lengths.append([math.dist(a,b),math.dist(b,c),math.dist(c,a)])
        snapshot[ld] = dict(points=packed('3f',points),faces=packed('3H',faces),
                            keys=packed('3i',keys),winner=packed('B',winners),
                            nodes=packed('3I',nodes),values=packed('3f',values),
                            lengths=packed('3f',lengths),weights=packed('3f',(r[4:7] for r in rows)),
                            wm=packed('3f',(r[7:10] for r in rows)))
    text = '// Generated by tools/icosahedron.py\nconst icoMaps='+json.dumps(snapshot)+';\n'
    labels = {key: table[key] for key in sorted(used)}
    text += 'const icoParcels='+json.dumps(labels)+';\n'
    out = SITE/'icosahedron-data.js'
    if args.check:
        assert out.read_text() == text, 'refresh icosahedron-data.js'
    else:
        out.write_text(text)


if __name__ == '__main__':
    main()
