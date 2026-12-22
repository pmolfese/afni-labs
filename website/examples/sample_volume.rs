use afni_core::sampling::VolumeSampler;
use afni_io::volume::VolumeReader;
use std::env;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().collect();
    let [_, path, i, j, k] = args.as_slice() else {
        return Err("usage: sample_volume FILE I J K".into());
    };
    let q = [i.parse::<f32>()?, j.parse()?, k.parse()?];

    let mut reader = VolumeReader::open(path)?;
    let dims = reader.dimensions();
    if (0..3).any(|a| q[a] < 0.0 || q[a] > (dims[a] - 1) as f32) {
        return Err("Outside lesson grid".into());
    }
    let frame = reader.frame(0)?;
    let sampler = VolumeSampler::new(dims, &frame)?;

    let nn = sampler.nearest_neighbor(q)?;
    let linear = sampler.trilinear(q)?;

    for corner in sampler.trilinear_corners(q)? {
        let [i, j, k] = corner.ijk;
        let (w, v) = (corner.weight, corner.value);
        println!("{i} {j} {k} {w:.8} {v:.6}");
    }
    println!("Nearest {nn:.6}\nLinear {linear:.6}");
    Ok(())
}
