use afni_core::icosahedron::{linear_icosahedron, map_surface};
use afni_io::adapt::surface_to_core;
use afni_io::array::TypedArray;
use afni_io::dset::{DatasetReader, NimlDataset};
use afni_io::surface::Surface;
use afni_io::surface_io::read_surface;
use std::error::Error;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().ok_or("supply the SUMA directory")?);
    let ld: usize = args.next().ok_or("supply linear depth")?.parse()?;
    let mut mode = args.next();
    let labels = mode.as_deref() == Some("--labels");
    if labels {
        mode = args.next();
    }
    if args.next().is_some() {
        return Err("unexpected arguments".into());
    }
    if mode.as_deref() == Some("--label-table") {
        let ds = NimlDataset::read(dir.join("lh.aparc.a2009s.annot.niml.dset"))?;
        for entry in ds.label_table.ok_or("missing label table")?.entries {
            if let Some([r, g, b, _]) = entry.rgba {
                println!("{} {r} {g} {b} {}", entry.key, entry.name);
            }
        }
        return Ok(());
    }
    let target = linear_icosahedron(ld)?;
    if mode.as_deref() == Some("--target") {
        print!(
            "{}",
            Surface::from_geometry(target.points, target.faces).to_asc_string()
        );
        return Ok(());
    }
    let sphere = read_surface(dir.join("lh.sphere.reg.gii"))?;
    let wm = read_surface(dir.join("lh.smoothwm.gii"))?;
    let n = sphere.n_vertices();
    if wm.faces != sphere.faces || wm.n_vertices() != n {
        return Err("expected shared native topology".into());
    }
    let rows = map_surface(&target, &surface_to_core(&sphere)?)?;
    if mode.as_deref() == Some("--smoothwm") {
        let mapped = rows
            .iter()
            .map(|r| r.position_to_std(&wm.vertices).map(|p| p.map(|x| x as f32)))
            .collect::<afni_core::Result<Vec<_>>>()?;
        print!(
            "{}",
            Surface::from_geometry(mapped, target.faces).to_asc_string()
        );
        return Ok(());
    }
    let selected = mode.map(|s| s.parse::<usize>()).transpose()?;
    if selected.is_some_and(|v| v >= rows.len()) {
        return Err("invalid target ID".into());
    }
    // This fixture stores dense values in native vertex order.
    let column = if labels {
        let ds = NimlDataset::read(dir.join("lh.aparc.a2009s.annot.niml.dset"))?;
        if ds.rows() != n || (0..n).any(|i| ds.node_for_row(i) != Some(i as u32)) {
            return Err("expected one label per node in node order".into());
        }
        ds.data
            .columns
            .into_iter()
            .next()
            .ok_or("missing parcel column")?
    } else {
        let ds = DatasetReader::open(dir.join("lh.thickness.gii.dset"))?.load()?;
        if (0..n).any(|i| ds.dataset().sample_for_row(i) != Some(i as u32)) {
            return Err("expected thickness in node order".into());
        }
        TypedArray::Float32(ds.extract_float_brick(0)?)
    };
    for (id, row) in rows.iter().enumerate() {
        if selected.is_some_and(|v| id != v) {
            continue;
        }
        let [a, b, c] = row.nodes();
        let [u, v, w] = row.weights();
        let [x, y, z] = row.position_to_std(&wm.vertices)?;
        print!("{id} {a} {b} {c} {u:.8} {v:.8} {w:.8} {x:.7} {y:.7} {z:.7}");
        match &column {
            TypedArray::Int32(keys) if labels => {
                let key = row.nearest_to_std(keys)?;
                let [ka, kb, kc] = row.nodes().map(|i| keys[i as usize]);
                println!(" {key} {} {ka} {kb} {kc}", row.nearest_node());
            }
            TypedArray::Float32(values) if !labels => {
                println!(" {:.7}", row.interpolate_to_std(values)?)
            }
            _ => return Err("expected Int32 parcel keys".into()),
        }
    }
    Ok(())
}
