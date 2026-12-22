// Place the teaching subject's cortex on the functional dataset's registered grid.
use afni_core::icosahedron::{map_surface, suma_sphere_center, Icosahedron};
use afni_io::adapt::surface_to_core;
use afni_io::surface_io::read_surface;
use std::error::Error;
use std::io::{self, Write};

fn main() -> Result<(), Box<dyn Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("supply fsaverage5.lh.sphere.reg.gii")?;
    let atlas = read_surface(path)?;
    let reference = read_surface("../apps/sumaru/testing/fs_lowres_std-lh.gii")?;
    let native = read_surface("fixtures/SUMA/lh.sphere.reg.gii")?;
    let wm = read_surface("fixtures/SUMA/lh.smoothwm.gii")?;
    if native.faces != wm.faces
        || native.n_vertices() != wm.n_vertices()
        || atlas.faces != reference.faces
        || atlas.n_vertices() != reference.n_vertices()
    {
        return Err("inconsistent topology".into());
    }
    let center = suma_sphere_center(&surface_to_core(&atlas)?)?;
    let target = Icosahedron {
        points: atlas
            .vertices
            .iter()
            .map(|p| std::array::from_fn(|a| (f64::from(p[a]) - center[a]) as f32))
            .collect(),
        faces: atlas.faces,
    };
    let rows = map_surface(&target, &surface_to_core(&native)?)?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    for row in rows {
        for x in row.position_to_std(&wm.vertices)? {
            out.write_all(&(x as f32).to_le_bytes())?;
        }
    }
    Ok(())
}
