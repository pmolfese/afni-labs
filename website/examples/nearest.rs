use afni_io::surface_io::read_surface;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mesh = read_surface(args.next().ok_or("supply ico.asc")?)?;
    let mut point = [0.0_f32; 3];
    for x in &mut point {
        *x = args.next().ok_or("supply x y z")?.parse()?;
        if !(-60.0..=60.0).contains(x) {
            return Err("coordinate outside lesson bounds".into());
        }
    }
    let distance = |p: &[f32; 3]| {
        (0..3)
            .map(|k| f64::from(point[k] - p[k]).powi(2))
            .sum::<f64>()
            .sqrt() as f32
    };
    let (v, d) = mesh
        .vertices
        .iter()
        .map(distance)
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .ok_or("empty mesh")?;
    println!("{v} {d:.6}");
    Ok(())
}
