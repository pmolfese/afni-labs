"""Replay the three near ties from the reverse mapping audit, using only Python 3."""
import csv
from itertools import groupby
from math import sqrt
from pathlib import Path
from struct import Struct

FLOAT = Struct('f')


def f32(x):
    return FLOAT.unpack(FLOAT.pack(x))[0]


def sub(a, b):
    return [x - y for x, y in zip(a, b)]


def dot(a, b, cast=float):
    x, y, z = [cast(i*j) for i, j in zip(a, b)]
    return cast(cast(x+y)+z)


def cross(a, b, cast=float):
    return [cast(cast(a[j]*b[k]) - cast(a[k]*b[j]))
            for j, k in ((1, 2), (2, 0), (0, 1))]


def project(p, cast):
    length = cast(sqrt(dot(p, p, cast)))
    if cast is f32:
        return [f32(100 * f32(x/length)) for x in p]
    return [f32(100*x/length) for x in p]


def weights(tri, ray, round_hit=False, cast=float):
    # Independent ray-plane intersection. SUMA stores the hit in a float[3].
    a, b, c = tri
    normal = cross(sub(b, a), sub(c, a))
    scale = dot(normal, a)/dot(normal, ray)
    hit = [f32(scale*x) if round_hit else scale*x for x in ray]
    areas = []
    for u, v in ((b, c), (a, c), (a, b)):
        n = cross(sub(u, hit), sub(v, hit), cast)
        areas.append(cast(sqrt(dot(n, n, cast))) * 0.5)
    total = cast(cast(areas[0]+areas[1])+areas[2])
    return [cast(area/total) for area in areas]


def replay(rows):
    def xyz(row, prefix):
        return [float(row[prefix+'_'+axis]) for axis in 'xyz']
    ray = sub(xyz(rows[0], 'native'), xyz(rows[0], 'center'))
    centered = list(map(f32, ray))
    ratio = f32(100/f32(sqrt(dot(centered, centered))))
    scaled = [f32(ratio*x) for x in centered]
    flat = [xyz(row, 'flat') for row in rows]
    rust_grid = [project(p, float) for p in flat]
    suma_grid = [project(p, f32) for p in flat]
    start = [float(row['rust_weight']) for row in rows]
    end = [float(row['suma_weight']) for row in rows]
    assert max(map(abs, sub(weights(rust_grid, ray), start))) < 1e-12
    assert weights(suma_grid, scaled, True, f32) == end
    stages = [start, list(map(f32, start)), weights(suma_grid, ray),
              weights(suma_grid, scaled), weights(suma_grid, scaled, True), end]

    def winner(w):
        return rows[w.index(max(w))]['standard_id']
    winners = list(map(winner, stages))
    for column, chosen in [('rust_winner', winners[0]), ('suma_winner', winners[-1])]:
        assert [r['standard_id'] for r in rows if r[column]=='1'] == [chosen]
    return winners


def main():
    path = Path(__file__).resolve().parents[1] / 'reverse-lookups.csv'
    results = []
    print('LD subject native | Rust  final-f32  grid  ray  hit  SUMA')
    with path.open(newline='') as f:
        def target(row):
            return row['ld'], row['subject'], row['native_id']
        for key, group in groupby(csv.DictReader(f), target):
            rows = list(group)
            assert [r['corner'] for r in rows] == ['0','1','2']
            winners = replay(rows)
            print(*key, '|', *winners)
            results.append(winners)
    counts = [sum(w != row[-1] for w, row in zip(stage, results))
              for stage in zip(*results)]
    print('Different from SUMA among these three rows', counts)
    assert counts == [3, 3, 2, 2, 0, 0]


if __name__ == '__main__':
    main()
