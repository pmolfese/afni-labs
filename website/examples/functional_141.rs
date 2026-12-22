use afni_core::column::ColumnData;
use afni_core::icosahedron::{
    extrema_sphere_center, linear_icosahedron, map_surface_with_center, suma_sphere_center, MapRows,
};
use afni_io::adapt::surface_to_core;
use afni_io::dset::DatasetReader;
use afni_io::surface::Surface;
use afni_io::surface_io::read_surface;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1).peekable();
    let use_extrema = args.peek().is_some_and(|flag| flag == "--extrema");
    let mut override_ras = None;
    if use_extrema || args.peek().is_some_and(|flag| flag == "--suma") {
        args.next();
    } else if args.peek().is_some_and(|flag| flag == "--center") {
        args.next();
        let mut xyz = [0.0; 3];
        for value in &mut xyz {
            *value = args.next().ok_or("expected --center X Y Z")?.parse()?;
        }
        override_ras = Some(xyz);
    }
    let path = args.next().ok_or("supply fsaverage5.lh.sphere.reg.gii")?;
    let parcels = args.next();
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let sphere = read_surface(path)?;
    let starter = read_surface("fixtures/SUMA/starter.lh.smoothwm.gii")?;
    if sphere.faces != starter.faces || sphere.n_vertices() != starter.n_vertices() {
        return Err("starter and sphere must share topology".into());
    }

    // 1. Build LD 141 and place its vertices on the starter cortex.
    let grid = linear_icosahedron(141)?;
    let sphere = surface_to_core(&sphere)?;
    // map_surface(&grid, &sphere)? uses the SUMA fit. Compute the center
    // explicitly here so the inspector can report it and compare fits.
    let center = match override_ras {
        Some(xyz) => xyz, // --center X Y Z in GIfTI RAS mm
        None if use_extrema => extrema_sphere_center(&sphere)?,
        None => suma_sphere_center(&sphere)?,
    };
    let rows = map_surface_with_center(&grid, &sphere, center)?;
    eprintln!("center_ras {} {} {}", center[0], center[1], center[2]);
    let xyz = rows.positions_to_std(&starter.vertices)?;
    let mesh = Surface::from_geometry(xyz, grid.faces);

    // 2. Copy parcel keys or interpolate continuous values.
    let path = parcels.as_deref().unwrap_or("../apps/sumaru/testing/ISC_lh_theta_neg.niml.dset");
    let data = DatasetReader::open(path)?.load()?;
    let mapped = if parcels.is_some() {
        rows.nearest_dataset_to_std(data.dataset())?
    } else {
        rows.interpolate_dataset_to_std(data.dataset())?
    };

    // Report the target ID, winning source ID and exact atlas key.
    if parcels.is_some() {
        let ColumnData::Int32(keys) = mapped.column_at(0)?.values() else {
            return Err("expected Int32 aparc keys".into());
        };
        for (id, row) in rows.iter().enumerate() {
            let [a, b, c] = row.nodes();
            let [u, v, w] = row.weights();
            println!(
                "{id} {} {} {a} {b} {c} {u} {v} {w}",
                row.nearest_node(),
                keys[id]
            );
        }
        return Ok(());
    }

    for (id, point) in mesh.vertices.iter().enumerate() {
        let [x, y, z] = *point;
        print!("{id} {x} {y} {z}");
        for column in mapped.columns() {
            let value = column.values().get_f64(id).ok_or("missing mapped value")?;
            print!(" {value:.10}");
        }
        println!();
    }
    Ok(())
}
