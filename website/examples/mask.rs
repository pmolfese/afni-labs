use afni_io::volume::{VolumeMask, VolumeReader};
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("supply phantom.nii")?;
    let lo: f32 = args.next().ok_or("lower bound")?.parse()?;
    let hi: f32 = args.next().ok_or("upper bound")?.parse()?;
    if !lo.is_finite() || !hi.is_finite() {
        return Err("expected finite bounds".into());
    }
    // The fixture is an unscaled float volume. AFNI treats lo > hi as unbounded.
    let mask = if lo > hi {
        VolumeMask::read(path)?
    } else {
        let mut reader = VolumeReader::open(path)?;
        let keep = reader
            .frame(0)?
            .into_iter()
            .map(|v| v != 0.0 && (lo..=hi).contains(&v))
            .collect();
        VolumeMask::new(reader.grid(), keep)?
    };
    println!("{}", mask.count());
    println!(
        "{}",
        mask.values()
            .iter()
            .map(|&v| if v { '1' } else { '0' })
            .collect::<String>()
    );
    Ok(())
}
