use afni_io::dset::{DatasetReadOptions, DatasetReader};
use afni_io::spec::Spec;
use afni_io::surface_io::read_surface;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let spec = args
        .next()
        .ok_or("supply the std.60 left hemisphere spec")?;
    let data = args.next().ok_or("supply a matching NIML dataset")?;
    let states = Spec::read(&spec)?.resolve(&spec)?;
    let state = |name: &str| {
        states
            .iter()
            .find(|s| s.state == name)
            .ok_or("missing state")
    };
    let src = state("std.smoothwm")?;
    let dst = state("std.inflated")?;
    let parent = src.file().ok_or("missing smoothwm")?;
    if dst.local_domain_parent.as_deref() != Some(parent) {
        return Err("different domain".into());
    }
    let a = read_surface(parent)?;
    let b = read_surface(dst.file().ok_or("missing inflated")?)?;
    let n = a.n_vertices();
    if n != b.n_vertices() || a.faces != b.faces {
        return Err("different indexed triangles".into());
    }
    let opts = DatasetReadOptions {
        node_count: Some(n),
    };
    let ds = DatasetReader::open_with_options(data, opts)?.load()?;
    if ds.nvox() != n || ds.nvals() != 1 {
        return Err("expected one dense scalar column".into());
    }
    let values = ds.extract_float_brick(0)?;
    for (id, row) in ds.dataset().map().row_lookup(n).into_iter().enumerate() {
        let row = row.ok_or("missing vertex")?;
        let [x, y, z] = a.vertices[id];
        let [u, v, w] = b.vertices[id];
        println!("{id} {row} {} {x} {y} {z} {u} {v} {w}", values[row]);
    }
    Ok(())
}
