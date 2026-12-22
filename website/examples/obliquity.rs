use afni_io::geometry::{dicom_to_ras, oblique_angle};
use afni_io::volume::{GridSpec, VolumeReader};
use std::env;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().collect();
    let [_, i, j, k] = args.as_slice() else {
        return Err("usage: obliquity I J K".into());
    };
    let index = [i.parse::<usize>()?, j.parse()?, k.parse()?];
    if index.iter().any(|&v| v >= 193) {
        return Err("Outside teaching grid".into());
    }
    let ijk = index.map(|v| v as f64);

    let head = "fixtures/tilt+orig.HEAD";
    let nii = "fixtures/tilt.nii.gz";
    let source = VolumeReader::open(head)?;
    let header = source.afni_header().ok_or("Missing HEAD")?;
    let card = header.ijk_to_dicom_cardinal()?;

    for path in [head, nii] {
        let reader = VolumeReader::open(path)?;
        let real = reader.ijk_to_ras();
        let mut axes = dicom_to_ras(&card);
        if path == nii {
            // Model AFNI's NIfTI import for this pair.
            // Same LPI steps, origin from the sform.
            for r in 0..3 {
                axes[r][3] = real[r][3];
            }
        }

        println!("{path} {:.4} deg", oblique_angle(&real));
        for (name, m) in [("Card", axes), ("Real", real)] {
            let grid = GridSpec::new(reader.dimensions(), m)?;
            let [x, y, z] = grid.ijk_to_world(ijk)?;
            println!("{name} RAS {x:.6} {y:.6} {z:.6}");
        }
    }
    Ok(())
}
