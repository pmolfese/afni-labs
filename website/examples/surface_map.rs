use afni_io::spec::Spec;
use afni_io::surface_io::read_surface;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let path = std::env::args().nth(1).ok_or("supply ico_states.spec")?;
    let states = Spec::read(&path)?.resolve(&path)?;
    let [source, target] = states.as_slice() else {
        return Err("expected two states".into());
    };
    let parent = source.file().ok_or("missing parent mesh")?;
    if target.local_domain_parent.as_deref() != Some(parent) {
        return Err("expected a shared local domain".into());
    }
    let a = read_surface(parent)?;
    let b = read_surface(target.file().ok_or("missing target")?)?;
    if a.n_vertices() != b.n_vertices() || a.faces != b.faces {
        return Err("expected identical indexed triangles for this fixture".into());
    }
    for (v, p) in a.vertices.iter().enumerate() {
        let q = b.vertices[v];
        let d2 = |xyz: &[f32; 3]| (0..3).map(|k| (xyz[k] - p[k]).powi(2)).sum::<f32>();
        let (near, _) = b
            .vertices
            .iter()
            .enumerate()
            .min_by(|a, b| d2(a.1).total_cmp(&d2(b.1)))
            .ok_or("empty mesh")?;
        println!(
            "{v} {:.6} {:.6} {:.6} {:.6} {:.6} {:.6} {near}",
            p[0], p[1], p[2], q[0], q[1], q[2]
        );
    }
    Ok(())
}
