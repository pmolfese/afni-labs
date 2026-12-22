use afni_core::automask::{automask_frames, AutomaskOptions, FrameCombination};
use afni_io::volume::VolumeReader;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mut reader = VolumeReader::open(args.next().ok_or("supply phantom.nii")?)?;
    if reader.nvols() != 1 {
        return Err("expected a single frame".into());
    }
    let options = AutomaskOptions {
        clip_fraction: args.next().ok_or("clip fraction")?.parse()?,
        gradual: match args.next().as_deref() {
            Some("1") => true,
            Some("0") => false,
            _ => return Err("gradual must be 0 or 1".into()),
        },
        ..Default::default()
    };
    let values: Vec<f64> = reader.frame(0)?.into_iter().map(f64::from).collect();
    let result = automask_frames(
        &[&values],
        reader.dimensions(),
        FrameCombination::MeanAbsolute,
        options,
    )?;
    println!("{}", result.mask.iter().filter(|&&v| v).count());
    println!(
        "{}",
        result
            .mask
            .iter()
            .map(|&v| if v { '1' } else { '0' })
            .collect::<String>()
    );
    println!(
        "{} {} {} {}",
        result.clip_level,
        result.initial_voxels,
        result.threshold_range.0,
        result.threshold_range.1
    );
    Ok(())
}
