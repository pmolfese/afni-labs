use afni_core::icosahedron::{linear_icosahedron, map_surface, Icosahedron, MapRow};
use afni_io::adapt::surface_to_core;
use afni_io::surface::Surface;
use afni_io::surface_io::read_surface;
use std::error::Error;
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

// Each geometry needs its own registered sphere in matching node order.
fn resample(
    dir: &Path,
    prefix: &str,
    state: &str,
    target: &Icosahedron,
) -> Result<(Surface, Vec<MapRow>)> {
    let sphere = read_surface(dir.join(format!("{prefix}sphere.reg.gii")))?;
    let mesh = read_surface(dir.join(format!("{prefix}{state}.gii")))?;
    if sphere.n_vertices() != mesh.n_vertices() || sphere.faces != mesh.faces {
        return Err("geometry and sphere must share topology".into());
    }

    let rows = map_surface(target, &surface_to_core(&sphere)?)?;
    let xyz = rows
        .iter()
        .map(|row| {
            row.position_to_std(&mesh.vertices)
                .map(|p| p.map(|v| v as f32))
        })
        .collect::<afni_core::Result<Vec<_>>>()?;
    let mapped = Surface::from_geometry(xyz, target.faces.clone());
    Ok((mapped, rows))
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().ok_or("supply SUMA directory")?);
    let ld = args.next().ok_or("supply linear depth")?.parse()?;
    let selected = args.next().map(|s| s.parse::<usize>()).transpose()?;
    let target = linear_icosahedron(ld)?;
    let (a, map_a) = resample(&dir, "lh.", "smoothwm", &target)?;
    let (b, map_b) = resample(&dir, "std.141.lh.", "inflated", &target)?;

    // Both outputs use target.faces. Pair by standard ID.
    if selected.is_some_and(|id| id >= target.points.len()) {
        return Err("invalid standard ID".into());
    }
    for id in 0..target.points.len() {
        if selected.is_some_and(|v| id != v) {
            continue;
        }
        print!("{id}");
        for (mesh, row) in [(&a, &map_a[id]), (&b, &map_b[id])] {
            let [i, j, k] = row.nodes();
            let [u, v, w] = row.weights();
            let [x, y, z] = mesh.vertices[id];
            print!(" {i} {j} {k} {u:.8} {v:.8} {w:.8} {x:.7} {y:.7} {z:.7}");
        }
        println!();
    }
    Ok(())
}
