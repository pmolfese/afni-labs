use afni_io::geometry::{dicom_to_ras, flip_xy};
use afni_io::volume::{GridSpec, VolumeReader};
use std::{env, error::Error};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().collect();
    let [_, path, i, j, k, mode, space @ ..] = args.as_slice() else {
        return Err(
            "usage: coordinates FILE+orig.HEAD A B C real|card|PITCH_DEG [dicom|ras]".into(),
        );
    };
    let reader = VolumeReader::open(path)?;
    let header = reader.afni_header().ok_or("Expected a HEAD/BRIK dataset")?;
    let (m, pitch) = match mode.as_str() {
        "real" => (
            header.ijk_to_dicom_real().ok_or("Missing real affine")?,
            0.0,
        ),
        "card" => (header.ijk_to_dicom_cardinal()?, 0.0),
        value => {
            let deg = value.parse::<f64>()?;
            if !(-40.0..=40.0).contains(&deg) {
                return Err("Expected pitch in [-40, 40] degrees".into());
            }
            (header.ijk_to_dicom_cardinal()?, deg)
        }
    };
    let grid = GridSpec::new(reader.dimensions(), dicom_to_ras(&m))?;
    let (s, c) = pitch.to_radians().sin_cos();
    if !space.is_empty() {
        let point = [i.parse::<f64>()?, j.parse()?, k.parse()?];
        let [x, y, z] = match space {
            [name] if name == "dicom" => flip_xy(point),
            [name] if name == "ras" => point,
            _ => return Err("Expected dicom or ras".into()),
        };
        // Undo any extra pitch in RAS, then invert the header transform.
        let q = grid.world_to_ijk([x, c * y + s * z, c * z - s * y])?;
        if !q.iter().all(|v| v.is_finite()) {
            return Err("Expected finite coordinates".into());
        }
        let [i, j, k] = q.map(|v| (v + 0.5).floor() as i64);
        grid.linear_index(i, j, k)?;
        println!("Fractional {:.6} {:.6} {:.6}", q[0], q[1], q[2]);
        println!("IJK {i} {j} {k}");
        return Ok(());
    }
    let ijk = [i.parse::<i64>()?, j.parse()?, k.parse()?];
    grid.linear_index(ijk[0], ijk[1], ijk[2])?;
    let ras = grid.ijk_to_world(ijk.map(|v| v as f64))?;
    let [x, y, z] = flip_xy(ras);
    // The DICOM origin is the center of this teaching volume.
    let (y, z) = (c * y + s * z, c * z - s * y);
    let ras = flip_xy([x, y, z]);
    println!("DICOM {x:.6} {y:.6} {z:.6}");
    println!("RAS {:.6} {:.6} {:.6}", ras[0], ras[1], ras[2]);
    Ok(())
}
