//! Replay private trace_qwarp.py --strain boxes after the CPU control.
//! The unmodified C field is shared by every trial, including overlapping boxes.
use super::*;
use afni_core::registration::Frame;
use std::{fs, io::Write, path::Path};

#[test]
#[ignore = "requires a GPU and private level-three 3dQwarp traces"]
fn replay_strain_gpu() -> Result<()> {
    let root = std::env::var_os("QWARP_TRACE").unwrap();
    for i in [1, 2, 27, 28] {
        replay(&Path::new(&root).join(format!("patch{i}")))?;
    }
    Ok(())
}

fn replay(prefix: &Path) -> Result<()> {
    let input = fs::read_to_string(prefix.with_extension("txt"))?;
    let mut lines = input.lines();
    let shape: Vec<usize> = lines
        .next()
        .unwrap()
        .split_whitespace()
        .take(9)
        .map(|v| v.parse().unwrap())
        .collect();
    let dims: [usize; 3] = shape[..3].try_into().unwrap();
    let p = LocalPatch {
        level: 3,
        lower: shape[3..6].try_into().unwrap(),
        widths: std::array::from_fn(|i| shape[6 + i] + 1 - shape[3 + i]),
    };
    let grid = p.grid();
    let rows: Vec<Vec<f64>> = lines
        .map(|line| {
            line.split_whitespace()
                .map(|x| x.parse().unwrap())
                .collect()
        })
        .collect();
    assert!(rows.iter().all(|r| r.len() == 14));
    let context: Vec<f64> = fs::read_to_string(prefix.with_extension("context"))?
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    let clips: Vec<f32> = context[..8].iter().map(|&v| v as f32).collect();
    let outside: [f64; 7] = context[8..].try_into().unwrap();
    let bytes = fs::read(prefix.with_extension("bin"))?;
    let n: usize = dims.iter().product();
    assert_eq!(bytes.len(), 7 * n * 4);
    let data: &[f32] = bytemuck::cast_slice(&bytes);
    let mut images = data.chunks_exact(n);
    let [dx, dy, dz, base, src, wt] = std::array::from_fn(|_| images.next().unwrap());
    let field: Vec<_> = (0..n).map(|i| [dx[i], dy[i], dz[i], 0.]).collect();
    let id = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    let pair = Registration {
        base: Frame::new(dims, base, id)?,
        source: Frame::new(dims, src, id)?,
    };
    let gpu = GpuRegistration::new(&pair)?;
    gpu.setup(&[[[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]]], 1);
    gpu.queue
        .write_buffer(&gpu.config, 48, bytemuck::cast_slice(&clips));
    let dev = &gpu.device;
    let upload = |contents: &[u8]| {
        dev.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("C replay"),
            contents,
            usage: Usage::STORAGE | Usage::COPY_DST | Usage::COPY_SRC,
        })
    };
    let wt = upload(bytemuck::cast_slice(wt));
    let field = upload(bytemuck::cast_slice(&field));
    let count = tile_count(&p);
    let tiles = storage(
        dev,
        "trial moments",
        14 * 32 * u64::from(count),
        Usage::empty(),
    );
    let pending = storage(dev, "unused", 16, Usage::empty());
    let mut words = vec![0u32; HEADER + RECORD];
    for (k, v) in outside.iter().enumerate() {
        words[4 + k] = (*v as f32).to_bits();
    }
    words[HEADER..HEADER + 3].copy_from_slice(&p.lower.map(|v| v as u32));
    words[HEADER + 4..HEADER + 7].copy_from_slice(&p.widths.map(|v| v as u32));
    words[HEADER + 7] = grid.penalty.to_bits();
    let state = upload(bytemuck::cast_slice(&words));
    let make = |entry, buffers: &[(u32, &Buffer)]| {
        let pipe = kernel(dev, &gpu.shader, entry);
        let group = bindings(dev, &pipe, buffers);
        (pipe, group)
    };
    let trial = make(
        "dense_patch",
        &[
            (0, &gpu.config),
            (1, &gpu.base),
            (2, &gpu.src),
            (3, &gpu.matrices),
            (15, &field),
            (16, &pending),
            (17, &wt),
            (18, &state),
            (20, &tiles),
        ],
    );
    let reduce = make("local_reduce", &[(18, &state), (20, &tiles)]);
    let compare = make("dense_compare", &[(18, &state)]);
    let size = HEADER as u64 * 4;
    let stage = staging(dev, size);
    // Replay the same points through the old GPU scorer. Its changes
    // start at the same whole-image zero as the dense scorer.
    let samples = p.side().pow(3) as u32;
    let groups = samples.div_ceil(1024);
    let cache = storage(
        dev,
        "stratified sites",
        u64::from(samples) * 128,
        Usage::empty(),
    );
    let candidates = storage(dev, "sampled probes", 14 * 12 * 4, Usage::COPY_DST);
    let prepare = make(
        "local_sites",
        &[
            (0, &gpu.config),
            (1, &gpu.base),
            (15, &field),
            (17, &wt),
            (18, &state),
            (19, &cache),
        ],
    );
    let sampled = make(
        "local_trials",
        &[
            (0, &gpu.config),
            (2, &gpu.src),
            (3, &gpu.matrices),
            (14, &candidates),
            (18, &state),
            (19, &cache),
            (20, &tiles),
        ],
    );
    let probes: Vec<[f32; 12]> = rows
        .iter()
        .map(|row| std::array::from_fn(|k| row[2 + (k % 3) * 4 + k / 3] as f32 * grid.radii[k % 3]))
        .collect();
    gpu.queue.write_buffer(
        &state,
        ((HEADER + 3) * 4) as u64,
        bytemuck::bytes_of(&(p.side() as u32)),
    );
    let mut old = vec![];
    for chunk in probes.chunks(14) {
        gpu.queue
            .write_buffer(&candidates, 0, bytemuck::cast_slice(chunk));
        let mut enc = dev.create_command_encoder(&Default::default());
        if old.is_empty() {
            dispatch(
                &mut enc,
                &prepare.0,
                &prepare.1,
                [samples.div_ceil(128), 1, 1],
            );
        }
        dispatch(&mut enc, &sampled.0, &sampled.1, [14, groups, 1]);
        if groups > 1 {
            dispatch(&mut enc, &reduce.0, &reduce.1, [14, 1, 1]);
        }
        let values = gpu.read(enc, &state, &stage, size)?;
        for part in values[36..].as_chunks::<8>().0.iter().take(chunk.len()) {
            old.push(<[f32; 7]>::try_from(&part[..7]).unwrap());
        }
    }
    gpu.queue
        .write_buffer(&state, ((HEADER + 3) * 4) as u64, bytemuck::bytes_of(&0u32));
    let mut baseline = [0.; 7];
    let mut file = fs::File::create_new(prefix.with_extension("gpu.csv"))?;
    writeln!(
        file,
        "evaluation,kind,c_cost,c_penalty,gpu_cost,gpu_penalty,gpu_delta,sampled_cost"
    )?;
    let mut max_error = 0f64;
    let mut max_penalty = 0f64;
    let mut zero = 0.;
    let timer = std::time::Instant::now();
    for (batch, chunk) in rows.chunks(14).enumerate() {
        let first = batch * 14;
        gpu.queue.write_buffer(
            &state,
            (PROBES * 4) as u64,
            bytemuck::cast_slice(&probes[first..first + chunk.len()]),
        );
        let mut enc = dev.create_command_encoder(&Default::default());
        dispatch(&mut enc, &trial.0, &trial.1, [14, count, 1]);
        dispatch(&mut enc, &reduce.0, &reduce.1, [14, 1, 1]);
        dispatch(&mut enc, &compare.0, &compare.1, [1; 3]);
        let values = gpu.read(enc, &state, &stage, size)?;
        for (j, row) in chunk.iter().enumerate() {
            let index = batch * 14 + j;
            let start = 36 + 8 * j;
            let stats = std::array::from_fn(|k| outside[k] + f64::from(values[start + k]));
            let score = grid.cost(stats);
            let penalty = f64::from(grid.penalty) * stats[6].sqrt().sqrt();
            let delta = f64::from(values[start + 7]);
            if index == 0 {
                zero = row[0];
                baseline = stats.map(|v| v as f32);
            }
            let sampled_score = p.trial_cost(baseline, old[0], old[index]);
            let kind = match rows.len() - index {
                1 => "commit",
                2 => "twist",
                3 => "compression",
                _ => "trial",
            };
            writeln!(
                file,
                "{},{kind},{},{},{score},{penalty},{delta},{sampled_score}",
                index + 1,
                row[0],
                row[1]
            )?;
            max_error = max_error
                .max((score - row[0]).abs())
                .max((delta + zero - row[0]).abs());
            max_penalty = max_penalty.max((penalty - row[1]).abs());
            assert!(score.is_finite() && delta.is_finite() && penalty.is_finite());
        }
    }
    println!(
        "{}: {} rows, max cost/delta error {max_error:e}, penalty {max_penalty:e}",
        prefix.display(),
        rows.len()
    );
    println!(
        "{} GPU scoring {:.6} s",
        prefix.display(),
        timer.elapsed().as_secs_f64()
    );
    assert!(max_error < 1e-5 && max_penalty < 1e-5);
    Ok(())
}
