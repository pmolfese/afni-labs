// Export the inputs and full-precision triangle rows for the LD 141 inspector.
// Run via tools/functional.py. The teaching example is examples/functional_141.rs.
use afni_core::column::ColumnData;
use afni_core::icosahedron::{linear_icosahedron, map_surface};
use afni_io::adapt::surface_to_core;
use afni_io::dset::DatasetReader;
use afni_io::surface_io::read_surface;
use std::error::Error;
use std::io::{self, Write};

fn main() -> Result<(), Box<dyn Error>> {
    let sphere = read_surface(std::env::args().nth(1).ok_or("missing sphere.reg.gii")?)?;
    let starter = read_surface("fixtures/SUMA/starter.lh.smoothwm.gii")?;
    let data = DatasetReader::open("../apps/sumaru/testing/ISC_lh_theta_neg.niml.dset")?.load()?;
    assert_eq!(sphere.faces, starter.faces);
    assert_eq!(sphere.n_vertices(), starter.n_vertices());
    assert_eq!(data.nvox(), starter.n_vertices());
    assert!((0..data.nvox()).all(|i| data.dataset().sample_for_row(i) == Some(i as u32)));

    let grid = linear_icosahedron(141)?;
    let rows = map_surface(&grid, &surface_to_core(&sphere)?)?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    let columns = data.dataset().columns();
    writeln!(out, "{}", columns.len())?;
    for column in columns {
        writeln!(out, "{}\t{}", column.stat().is_some(), column.label())?;
    }
    for x in starter.vertices.iter().flatten() {
        out.write_all(&x.to_le_bytes())?;
    }
    for column in columns {
        let ColumnData::Float32(values) = column.values() else {
            return Err("expected f32 columns in this fixture".into());
        };
        for x in values {
            out.write_all(&x.to_le_bytes())?;
        }
    }
    for id in starter
        .faces
        .iter()
        .flatten()
        .copied()
        .chain(rows.iter().flat_map(|r| r.nodes()))
    {
        out.write_all(&u16::try_from(id)?.to_le_bytes())?;
    }
    for w in rows.iter().flat_map(|r| r.weights()) {
        out.write_all(&w.to_le_bytes())?;
    }
    out.flush()?;
    Ok(())
}
