use afni_core::icosahedron::{linear_icosahedron, map_surface};
use afni_io::adapt::surface_to_core;
use afni_io::array::TypedArray;
use afni_io::dset::{DatasetReader, NimlDataset};
use afni_io::surface_io::read_surface;
use std::error::Error;
use std::path::Path;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().collect();
    if !(4..=5).contains(&args.len()) || !matches!(args[3].as_str(), "sphere" | "sphere.reg") {
        return Err("usage: map_subjects DIR_A DIR_B sphere.reg|sphere [ID]".into());
    }
    let selected = args.get(4).map(|s| s.parse::<usize>()).transpose()?;

    // One target, two independent maps. Both registrations must refer
    // to the same hemisphere and atlas. Plain sphere is a control.
    let target = linear_icosahedron(60)?;
    if selected.is_some_and(|id| id >= target.points.len()) {
        return Err("invalid target ID".into());
    }
    for (subject, dir) in args[1..3].iter().enumerate() {
        let dir = Path::new(dir);
        let sphere = read_surface(dir.join(format!("lh.{}.gii", args[3])))?;
        let wm = read_surface(dir.join("lh.smoothwm.gii"))?;
        let n = sphere.n_vertices();
        if wm.n_vertices() != n || wm.faces != sphere.faces {
            return Err("check topology within this subject".into());
        }

        let sulc = DatasetReader::open(dir.join("lh.sulc.gii.dset"))?.load()?;
        let depth = sulc.extract_float_brick(0)?;
        let annot = NimlDataset::read(dir.join("lh.aparc.a2009s.annot.niml.dset"))?;
        let Some(TypedArray::Int32(keys)) = annot.data.columns.first() else {
            return Err("expected integer labels".into());
        };
        if depth.len() != n
            || keys.len() != n
            || (0..n).any(|i| {
                annot.node_for_row(i) != Some(i as u32)
                    || sulc.dataset().sample_for_row(i) != Some(i as u32)
            })
        {
            return Err("expected dense data in native node order".into());
        }

        let rows = map_surface(&target, &surface_to_core(&sphere)?)?;
        for (id, row) in rows.iter().enumerate() {
            if selected.is_some_and(|v| v != id) {
                continue;
            }
            // Pair A and B by id. Each row indexes only its own subject.
            let [x, y, z] = row.position_to_std(&wm.vertices)?;
            let value = row.interpolate_to_std(&depth)?;
            let key = row.nearest_to_std(keys)?;
            let [a, b, c] = row.nodes();
            let [u, v, w] = row.weights();
            println!("{subject} {id} {a} {b} {c} {u:.8} {v:.8} {w:.8} {x:.7} {y:.7} {z:.7} {value:.7} {key}");
        }
    }
    Ok(())
}
