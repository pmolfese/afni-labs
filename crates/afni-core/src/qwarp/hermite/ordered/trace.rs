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

/// Separate Powell's model arithmetic from the choice of scorer. Feed
/// each cost stream back through the same optimizer, then change only
/// the initial 14 scores to quantify the effect on the 15th proposal.
#[test]
#[ignore = "requires a level-3 C trace and --trace-restart --newuoa-through 3"]
fn replay_restart_model() -> Result<()> {
    let c = fs::read_to_string(std::env::var_os("QWARP_C_FIRST").unwrap()).unwrap();
    let rust = fs::read_to_string(std::env::var_os("QWARP_RESTART").unwrap()).unwrap();
    let mut lines = c.lines();
    let geom: Vec<usize> = lines
        .next()
        .unwrap()
        .split_whitespace()
        .take(9)
        .map(|s| s.parse().unwrap())
        .collect();
    let patch = LocalPatch {
        level: 3,
        lower: geom[3..6].try_into().unwrap(),
        widths: std::array::from_fn(|a| 1 + geom[6 + a] - geom[3 + a]),
    };
    let grid = patch.grid();
    let mut cref = vec![];
    for line in lines {
        let f: Vec<f64> = line
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        let xyz = std::array::from_fn::<_, 12, _>(|k| {
            f[2 + 4 * (k % 3) + k / 3] as f32 * grid.radii[k % 3]
        });
        cref.push((f[0], f[1], xyz));
    }
    let commit = cref.pop().unwrap().2;
    cref.truncate(cref.len() - 2); // post-search stress probes
    let mut gpu = vec![];
    let mut winner = None;
    for line in rust.lines().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        let xyz = std::array::from_fn::<f32, 12, _>(|k| fields[k + 11].parse().unwrap());
        if fields[0] == "commit" {
            winner = Some(xyz);
            break;
        }
        gpu.push((
            fields[9].parse::<f64>().unwrap(),
            fields[10].parse::<f64>().unwrap(),
            xyz,
        ));
    }
    let distance = |x: &[f32], y: &[f32]| {
        x.iter()
            .zip(y)
            .map(|(a, b)| (a - b).abs())
            .fold(0., f32::max)
    };
    for (label, rows, selected) in [("C", &cref, commit), ("GPU", &gpu, winner.unwrap())] {
        let mut i = 0;
        let mut max_diff = 0f32;
        let result = grid.newuoa(|c| {
            Ok(c.as_chunks::<12>()
                .0
                .iter()
                .map(|x| {
                    let (cost, _, expected) = rows[i];
                    max_diff = max_diff.max(distance(x, &expected));
                    i += 1;
                    cost
                })
                .collect())
        })?;
        println!(
            "{label} costs, {i} calls, maximum coefficient error {max_diff:e}, commit error {:e}",
            distance(&result, &selected)
        );
        assert_eq!(i, rows.len());
        assert!(max_diff < 1e-5 && distance(&result, &selected) < 1e-5);
    }
    let proposal = |costs: Vec<f64>| {
        let mut point = [0.; 12];
        // Stop after inspecting the first dependent evaluation. Later
        // recorded scores would refer to different parameter vectors.
        let _ = grid.newuoa(|c| {
            if c.len() == 14 * 12 {
                return Ok(costs.clone());
            }
            point.copy_from_slice(c);
            Err(invalid("end of one-step replay"))
        });
        point
    };
    assert!(cref[..14].iter().zip(&gpu).all(|(a, b)| a.2 == b.2));
    let adjust = |i: usize| (gpu[i].0 - gpu[0].0) - (cref[i].0 - cref[0].0);
    for (name, img, pen) in [
        ("image", true, false),
        ("strain", false, true),
        ("both", true, true),
    ] {
        let costs = (0..14)
            .map(|i| {
                let dp = (gpu[i].1 - gpu[0].1) - (cref[i].1 - cref[0].1);
                let di = adjust(i) - dp;
                cref[i].0 + if img { di } else { 0. } + if pen { dp } else { 0. }
            })
            .collect();
        let point = proposal(costs);
        println!(
            "swapped {name} differences, trial 15 delta from C {:e}, from GPU {:e}",
            distance(&point, &cref[14].2),
            distance(&point, &gpu[14].2)
        );
    }
    for i in 1..14 {
        let mut scores: Vec<_> = cref.iter().take(14).map(|r| r.0).collect();
        scores[i] += adjust(i);
        println!(
            "trial {} relative error {:e} alone moves trial 15 by {:e}",
            i + 1,
            adjust(i),
            distance(&proposal(scores), &cref[14].2)
        );
    }
    Ok(())
}
