// Offline browser data for the ROI lesson. The teaching example is map_roi.rs.
use afni_core::icosahedron::{linear_icosahedron, map_from_std, map_surface, MapRow};
use afni_io::adapt::surface_to_core;
use afni_io::surface_io::read_surface;
use std::error::Error;
use std::io::{self, Write};

fn write_rows(out: &mut impl Write, rows: Vec<MapRow>) -> io::Result<()> {
    for row in rows {
        for id in row.nodes() {
            out.write_all(&id.to_le_bytes())?;
        }
        for w in row.weights() {
            out.write_all(&w.to_le_bytes())?;
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 4 {
        return Err("usage: roi_weights A.gii B.gii LD".into());
    }
    let a = surface_to_core(&read_surface(&args[1])?)?;
    let b = surface_to_core(&read_surface(&args[2])?)?;
    let grid = linear_icosahedron(args[3].parse()?)?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    for (source, target) in [(&a, &b), (&b, &a)] {
        write_rows(&mut out, map_surface(&grid, source)?)?;
        write_rows(&mut out, map_from_std(&grid, target)?)?;
    }
    out.flush()?;
    Ok(())
}
