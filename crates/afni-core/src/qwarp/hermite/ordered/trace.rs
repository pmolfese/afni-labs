//! Optional diagnostic using tools/trace_qwarp.py. No participant data in fixtures.
use super::*;
use crate::qwarp::global::clip;
use std::{fs, io::Write, path::Path};

#[test]
#[ignore = "requires private level-one 3dQwarp traces"]
fn replay_newuoa() -> Result<()> {
    let root =
        std::env::var_os("QWARP_TRACE").expect("set QWARP_TRACE to a fresh probe output directory");
    for i in 1..=2 {
        replay(&Path::new(&root).join(format!("patch{i}")))?;
    }
    Ok(())
}

#[test]
#[ignore = "requires private level-three 3dQwarp traces"]
fn replay_strain_cpu() -> Result<()> {
    let root = std::env::var_os("QWARP_TRACE").unwrap();
    for i in [1, 2, 27, 28] {
        replay_level(&Path::new(&root).join(format!("patch{i}")), 3)?;
    }
    Ok(())
}

fn replay(prefix: &Path) -> Result<()> {
    replay_level(prefix, 1)
}

fn replay_level(prefix: &Path, level: usize) -> Result<()> {
    let input = fs::read_to_string(prefix.with_extension("txt")).unwrap();
    let mut lines = input.lines();
    let mut header = lines.next().unwrap().split_whitespace();
    let shape: Vec<usize> = header
        .by_ref()
        .take(9)
        .map(|x| x.parse().unwrap())
        .collect();
    let dims: Dims = shape[..3].try_into().unwrap();
    let [nx, ny, _] = dims;
    let patch = LocalPatch {
        level,
        lower: shape[3..6].try_into().unwrap(),
        widths: std::array::from_fn(|i| shape[6 + i] + 1 - shape[3 + i]),
    };
    let grid = patch.grid();
    let mut rows: Vec<Vec<f64>> = lines
        .map(|s| s.split_whitespace().map(|v| v.parse().unwrap()).collect())
        .collect();
    let mut penalties = vec![];
    if level == 3 {
        let factor: f64 = header.next().unwrap().parse().unwrap();
        assert!((factor - f64::from(grid.penalty)).abs() < 1e-8);
        penalties = rows.iter_mut().map(|row| row.remove(1)).collect();
    }
    assert!(rows.iter().all(|r| r.len() == 13));
    let n: usize = dims.iter().product();
    let bytes = fs::read(prefix.with_extension("bin")).unwrap();
    assert_eq!(bytes.len(), 7 * n * 4);
    let mut images = bytes.chunks_exact(n * 4).map(|b| {
        b.chunks_exact(4)
            .map(|v| f32::from_ne_bytes(v.try_into().unwrap()))
            .collect::<Vec<_>>()
    });
    let [dx, dy, dz, base, source, weights, incoming] =
        std::array::from_fn(|_| images.next().unwrap());
    let field: Vec<V> = (0..n).map(|i| [dx[i], dy[i], dz[i]]).collect();
    drop((bytes, dx, dy, dz));
    let limits = |data: &[f32]| {
        clip(
            (0..n)
                .filter(|&i| weights[i] > 0.)
                .map(|i| data[i])
                .collect(),
        )
    };
    let clips = limits(&base).zip(limits(&source)).map(|(x, y)| [x, y]);
    let fit = GlobalFit {
        weights,
        images: [base, source],
        clips,
        lower: patch.lower,
        widths: patch.widths,
    };
    let src = VolumeSampler::new(dims, &fit.images[1])?;
    let accumulate = |sum: &mut [f64; 7], i: usize, b: f32| {
        for (s, v) in sum.iter_mut().zip(moments(&fit, i, b)) {
            *s += v;
        }
    };
    let mut total = [0.; 7];
    let mut outside = [0.; 7];
    let mut sites = vec![];
    let side = patch.side();
    let keep: [Vec<bool>; 3] = patch.widths.map(|w| {
        let mut flags = vec![false; w];
        for i in 0..side {
            flags[(2 * i + 1) * w / (2 * side)] = true;
        }
        flags
    });
    for i in 0..n {
        if fit.weights[i] == 0. {
            continue;
        }
        accumulate(&mut total, i, incoming[i]);
        let p = [i % nx, i / nx % ny, i / (nx * ny)];
        if !(0..3).all(|j| (patch.lower[j]..patch.lower[j] + patch.widths[j]).contains(&p[j])) {
            accumulate(&mut outside, i, incoming[i]);
            continue;
        }
        if level == 3 {
            continue;
        }
        let selected = (0..3).all(|j| keep[j][p[j] - patch.lower[j]]);
        let p = p.map(|x| x as f32);
        let t = std::array::from_fn(|j| (p[j] - grid.origin[j]) / grid.radii[j]);
        let mut terms = CubicLite.products(t, grid.radii);
        let f: [f32; 4] = std::array::from_fn(|_| terms.next().unwrap()[0]);
        sites.push((i, p, f, selected));
    }
    let displacement = |c: &[f32], b: [f32; 4]| {
        std::array::from_fn(|a| (0..4).map(|k| c[3 * k + a] * b[k]).sum::<f32>())
    };
    let physical = |row: &[f64]| {
        std::array::from_fn::<_, 12, _>(|i| row[1 + (i % 3) * 4 + i / 3] as f32 * grid.radii[i % 3])
    };
    if level == 3 {
        outside[6] = header.next().unwrap().parse().unwrap();
        let mut context = fs::File::create_new(prefix.with_extension("context")).unwrap();
        for x in clips.unwrap_or_default().into_iter().flatten() {
            write!(context, "{x} ").unwrap();
        }
        for x in outside {
            write!(context, "{x} ").unwrap();
        }
        let mut file = fs::File::create_new(prefix.with_extension("cpu.csv")).unwrap();
        writeln!(file, "evaluation,c_cost,c_penalty,cpu_cost,cpu_penalty").unwrap();
        let [sx, sy, sz] = patch.widths;
        let mut disp = vec![[0.; 3]; sx * sy * sz];
        let ijk = |i: usize| [i % sx, i / sx % sy, i / (sx * sy)];
        let coords: Vec<_> = (0..disp.len())
            .map(|i| {
                let xyz = ijk(i);
                let [x, y, z] = std::array::from_fn(|a| xyz[a] + patch.lower[a]);
                let p = [x, y, z].map(|v| v as f32);
                let t = std::array::from_fn(|a| (p[a] - grid.origin[a]) / grid.radii[a]);
                let mut terms = CubicLite.products(t, grid.radii);
                let b: [f32; 4] = std::array::from_fn(|_| terms.next().unwrap()[0]);
                (x + nx * (y + ny * z), p, b)
            })
            .collect();
        let start = std::time::Instant::now();
        for (idx, row) in rows.iter().enumerate() {
            let c = physical(row);
            let mut stats = outside;
            for (out, &(i, p, b)) in disp.iter_mut().zip(&coords) {
                let d = displacement(&c, b);
                *out = add(d, sample(&field, dims, add(p, d)).0);
                if fit.weights[i] > 0. {
                    accumulate(&mut stats, i, src.trilinear(add(p, *out))?);
                }
            }
            for i in 0..disp.len() {
                let [x, y, z] = ijk(i);
                let dx = usize::from(x + 1 < sx);
                let dy = usize::from(y + 1 < sy) * sx;
                let dz = usize::from(z + 1 < sz) * sx * sy;
                let corners =
                    [0, dx, dy, dy + dx, dz, dz + dx, dz + dy, dz + dy + dx].map(|j| disp[i + j]);
                stats[6] += f64::from(hexahedron_energy(corners));
            }
            let cost = grid.cost(stats);
            let pen = f64::from(grid.penalty) * stats[6].sqrt().sqrt();
            assert!((cost - row[0]).abs() < 1e-5 && (pen - penalties[idx]).abs() < 1e-5);
            writeln!(
                file,
                "{},{},{},{cost},{pen}",
                idx + 1,
                row[0],
                penalties[idx]
            )
            .unwrap();
        }
        println!(
            "{} CPU scoring {:.6} s",
            prefix.display(),
            start.elapsed().as_secs_f64()
        );
        return Ok(());
    }
    let sample_sites: Vec<_> = sites
        .iter()
        .filter(|v| v.3)
        .map(|&(i, p, b, _)| (i, add(p, field[i]), b, gradient(&field, i, dims)))
        .collect();
    let sampled = |c: &[f32]| -> Result<[f32; 7]> {
        let mut sums = [0.; 7];
        for &(i, q, b, j) in &sample_sites {
            let v = src.trilinear(add(q, mul(j, displacement(c, b))))?;
            accumulate(&mut sums, i, v);
        }
        Ok(sums.map(|v| v as f32))
    };
    let zero = sampled(&[0.; 12])?;
    let scale = patch.widths.iter().product::<usize>() as f64 / side.pow(3) as f64;
    let trial = |c: &[f32]| -> Result<f64> {
        let sums = sampled(c)?;
        Ok(objective(
            std::array::from_fn(|i| total[i] + scale * (f64::from(sums[i]) - f64::from(zero[i]))),
            0.,
        ))
    };
    let mut count = 0;
    let expected = grid.newuoa(|c| {
        Ok(c.chunks_exact(12)
            .map(|v| {
                let row = &rows[count];
                count += 1;
                assert!(v
                    .iter()
                    .zip(physical(row))
                    .all(|(a, b)| (a - b).abs() < 1e-5));
                row[0]
            })
            .collect())
    })?;
    assert_eq!(count, rows.len() - 1);
    assert!(expected
        .iter()
        .zip(physical(rows.last().unwrap()))
        .all(|(a, b)| (a - b).abs() < 1e-5));
    let mut proposals = vec![];
    let selected = grid.newuoa(|c| {
        c.chunks_exact(12)
            .map(|v| {
                proposals.push(v.to_vec());
                trial(v)
            })
            .collect()
    })?;
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(prefix.with_extension("csv"))
        .unwrap();
    writeln!(
        file,
        "evaluation,c_cost,dense,sampled_exact,sampled_linear,c_xyz_voxels,rust_xyz_voxels"
    )
    .unwrap();
    for (idx, row) in rows.iter().enumerate() {
        let c = physical(row);
        let mut dense = outside;
        let mut exact = [0.; 7];
        let mut prior = [0.; 7];
        for &(i, p, b, keep) in &sites {
            let d = displacement(&c, b);
            let v = src.trilinear(add(p, add(d, sample(&field, dims, add(p, d)).0)))?;
            accumulate(&mut dense, i, v);
            if keep {
                accumulate(&mut exact, i, v);
                accumulate(&mut prior, i, incoming[i]);
            }
        }
        let exact = objective(
            std::array::from_fn(|i| total[i] + scale * (exact[i] - prior[i])),
            0.,
        );
        let other = if idx == count {
            selected.as_slice()
        } else {
            proposals.get(idx).map_or(&[][..], Vec::as_slice)
        };
        writeln!(
            file,
            "{idx},{},{},{},{},\"{:?}\",\"{:?}\"",
            row[0],
            objective(dense, 0.),
            exact,
            trial(&c)?,
            c,
            other
        )
        .unwrap();
    }
    println!(
        "{}: matched {count} C proposals, independent sampled search took {} calls",
        prefix.display(),
        proposals.len()
    );
    Ok(())
}
