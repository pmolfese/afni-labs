"""Build four ROI lookups per density and verify the node-list examples."""
import argparse
from array import array
import json
from pathlib import Path
from subprocess import check_output, run
import sys

from icosahedron import DATA, SITE, gifti
from subjects import encode

N_A, N_B = 151390, 177828
# Standard, native B, return standard, returned A, kept, missed, added.
REFERENCE = {60: (255,932,255,709,687,12,22),
             120: (1009,911,1000,695,686,13,9),
             141: (1394,913,1387,695,685,14,10)}

def lookups(program, spheres, ld):
    n = 10*ld*ld+2
    rows = []
    for (source,target),ns,nt in [(spheres,N_A,N_B),(spheres[::-1],N_B,N_A)]:
        cmd = [program, source, target, '--ld', str(ld), '--lookup']
        ids = list(map(int, check_output(cmd).splitlines()))
        assert len(ids) == n+nt
        to_std, from_std = ids[:n], ids[n:]
        assert all(0 <= x < ns for x in to_std)
        assert all(0 <= x < n for x in from_std)
        rows.extend((to_std,from_std))
    return rows


def example_roi():
    near = [set() for _ in range(N_A)]
    for a,b,c in gifti('lh.smoothwm.gii','3i',1):
        near[a].update((b,c))
        near[b].update((a,c))
        near[c].update((a,b))
    nodes = {77240}
    for _ in range(14):
        nodes.update(set.union(*(near[v] for v in nodes)))
    return nodes


def check_transfer(program, spheres, ld, maps, source, forward=False):
    stages = []
    current = source
    for table in maps:
        current = {i for i,v in enumerate(table) if v in current}
        stages.append(current)
    command = [program,*spheres,'--ld',str(ld)]
    lines = ''.join(f'{v}\n' for v in sorted(source))
    if forward:
        actual = check_output(command, input=lines, text=True).splitlines()
        assert list(map(int, actual)) == sorted(stages[1])
    result = run([*command, '--round-trip'], input=lines, text=True, check=True,
                 capture_output=True)
    assert list(map(int, result.stdout.splitlines())) == sorted(current)
    kept = len(source & current)
    missed, added = len(source-current), len(current-source)
    expected = 'Empty ROI'
    if source:
        recovery = 100 * kept / len(source)
        dice = 2 * kept / (len(source)+len(current))
        expected = (f'Recovered {kept}, missed {missed}, added {added}. '
                    f'Recovery {recovery:.1f}%, Dice {dice:.3f}')
    assert expected in result.stderr, result.stderr
    print(program.name, 'LD', ld, expected)
    return (*map(len,stages),kept,missed,added)


def check_examples(program, spheres, ld, maps, sample):
    assert check_transfer(program,spheres,ld,maps,sample,True) == REFERENCE[ld]
    assert check_transfer(program,spheres,ld,maps,set()) == (0,)*7
    if ld == 60:
        assert check_transfer(program,spheres,ld,maps,{0})[-3:] == (0,1,0)
        assert check_transfer(program,spheres,ld,maps,{1811})[-3:] == (1,0,2)


def differences(rust, c, sample):
    # Compose both chains back to original A IDs. The page can then flag
    # exactly the labels affected by this drawing, including indirect changes.
    r = s = range(N_A)
    changes = []
    for table, other in zip(rust,c):
        r = [r[v] for v in table]
        s = [s[v] for v in other]
        diff = [(i,x,y) for i,(x,y) in enumerate(zip(r,s)) if x != y]
        assert all((x in sample) == (y in sample) for _,x,y in diff)
        changes.append(diff)
    counts = [sum(x!=y for x,y in zip(a,b)) for a,b in zip(rust,c)]
    print('Direct lookup differences', counts, 'composed', list(map(len,changes)))
    # A large change would invalidate the sparse comparison and needs review.
    assert max(counts) < 10, counts
    return changes


def delta(values):
    # Delta coding keeps the regular face strips small. Indices at LD 120
    # and 141 exceed 65535, so all decoded IDs use 32 bits.
    previous = 0
    buf = array('i')
    for value in values:
        buf.append(value-previous)
        previous = value
    assert buf.itemsize == 4
    if sys.byteorder != 'little':
        buf.byteswap()
    return buf.tobytes()


def geometry(ld):
    program = SITE/'target/release/examples/map_icosahedron'
    lines = iter(check_output([program,DATA,str(ld),'--target'],text=True).splitlines())
    next(lines)
    n,nf = map(int,next(lines).split())
    assert (n,nf) == (10*ld*ld+2,20*ld*ld)
    # Only display geometry is rounded. The lookups use full precision.
    xyz = [[round(1000*float(x)) for x in next(lines).split()[:3]] for _ in range(n)]
    coords = b''.join(delta(row[k] for row in xyz) for k in range(3))
    faces = delta(int(v) for line in lines for v in line.split()[:3])
    assert len(faces) == 12*nf
    return encode(coords+faces)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('n27', type=Path)
    parser.add_argument('--compare', type=Path, metavar='MAP_ROI_C')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    spheres = [d/'lh.sphere.reg.gii' for d in (DATA, args.n27.resolve())]
    rust = SITE/'target/release/examples/map_roi'
    sample = example_roi()
    data = {ext:(SITE/f'examples/map_roi.{ext}').read_text() for ext in ('c','rs')}
    data['functional'] = {ext:(SITE/f'examples/functional_141.{ext}').read_text()
                          for ext in ('c','rs')}
    data['levels'] = []
    data['weights'] = {}
    for ld in REFERENCE:
        maps = lookups(rust,spheres,ld)
        check_examples(rust,spheres,ld,maps,sample)
        entry = dict(ld=ld,maps=encode(b''.join(map(delta,maps))))
        if ld != 60:
            entry['geometry'] = geometry(ld)
        if args.compare:
            c = args.compare.resolve()
            other = lookups(c,spheres,ld)
            entry['differences'] = differences(maps,other,sample)
            check_examples(c,spheres,ld,other,sample)
        data['levels'].append(entry)
    prefix = '// Generated by tools/roi.py\nconst roiData='
    path = SITE/'subjects-roi.js'
    if args.check:
        saved = json.loads(path.read_text().removeprefix(prefix).removesuffix(';\n'))
        if not args.compare:
            for entry in saved['levels']:
                entry.pop('differences',None)
        assert saved == json.loads(json.dumps(data)), 'refresh subjects-roi.js'
    else:
        path.write_text(prefix+json.dumps(data)+';\n')


if __name__=='__main__':
    main()
