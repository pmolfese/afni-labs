use afni_io::volume::VolumeReader;
use std::env;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().collect();
    let [_, input, refit, warp, mode, i, j, k] = args.as_slice() else {
        return Err("usage: deoblique INPUT REFIT WARP ras|ijk I J K".into());
    };
    let hold_ras = match mode.as_str() {
        "ras" => true,
        "ijk" => false,
        _ => return Err("Choose ras or ijk".into()),
    };
    let index = [i.parse::<usize>()?, j.parse()?, k.parse()?];
    if index.iter().any(|&v| v >= 193) {
        return Err("Outside teaching grid".into());
    }
    let source = index.map(|v| v as f64);
    let mut target = [0.0; 3];

    for (f, path) in [input, refit, warp].iter().enumerate() {
        let mut reader = VolumeReader::open(path)?;
        let grid = reader.grid();
        let mut q = source;
        if f == 0 {
            target = grid.ijk_to_world(source)?;
        } else if hold_ras {
            q = grid.world_to_ijk(target)?;
        }

        // Inspect the nearest stored voxel, including half-step ties.
        let ijk = q.map(|v| (v + 0.5).floor() as i64);
        let [i, j, k] = ijk;
        let Ok(offset) = grid.linear_index(i, j, k) else {
            println!("{path} outside");
            continue;
        };

        let value = reader.frame(0)?[offset];
        let [x, y, z] = grid.ijk_to_world(ijk.map(|v| v as f64))?;
        println!("{path} {i} {j} {k} RAS {x:.6} {y:.6} {z:.6} value {value}");
    }
    Ok(())
}
