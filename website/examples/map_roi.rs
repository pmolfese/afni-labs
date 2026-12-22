use afni_core::icosahedron::{
    interpolate_from_std, linear_icosahedron, map_surface, nearest_from_std, Icosahedron,
};
use afni_core::mesh::SurfaceMesh;
use afni_io::adapt::surface_to_core;
use afni_io::surface_io::read_surface;
use std::error::Error;
use std::io::{self, BufRead};

// Sample the source onto the grid, then the grid onto the destination.
fn transfer(
    grid: &Icosahedron,
    source: &SurfaceMesh,
    target: &SurfaceMesh,
    roi: &[f32],
    barycentric: bool,
) -> afni_core::Result<Vec<f32>> {
    let rows = map_surface(grid, source)?;
    if barycentric {
        let standard = rows
            .iter()
            .map(|r| r.interpolate_to_std(roi).map(|v| v as f32))
            .collect::<afni_core::Result<Vec<_>>>()?;
        interpolate_from_std(grid, target, &standard)
    } else {
        let standard = rows
            .iter()
            .map(|r| r.nearest_to_std(roi))
            .collect::<afni_core::Result<Vec<_>>>()?;
        nearest_from_std(grid, target, &standard)
    }
}

fn report(original: &[f32], returned: &[f32], threshold: f64) {
    let mut kept = 0;
    let mut missed = 0;
    let mut added = 0;
    for (&before, &after) in original.iter().zip(returned) {
        match (before > 0.0, f64::from(after) >= threshold) {
            (true, true) => kept += 1,
            (true, false) => missed += 1,
            (false, true) => added += 1,
            _ => {}
        }
    }
    if kept + missed == 0 {
        eprintln!("Empty ROI");
        return;
    }
    let recovery = 100.0 * kept as f64 / (kept + missed) as f64;
    let dice = 2.0 * kept as f64 / (2 * kept + missed + added) as f64;
    eprintln!(
        "Recovered {kept}, missed {missed}, added {added}. Recovery {recovery:.1}%, Dice {dice:.3}"
    );
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().collect();
    let usage =
        "map_roi A.gii B.gii [--ld N] [--barycentric] [--threshold T] [--round-trip|--lookup]";
    let (mut ld, mut threshold) = (60, 0.5_f64);
    let (mut barycentric, mut round_trip, mut lookup) = (false, false, false);
    let mut options = args.iter().skip(3);
    while let Some(flag) = options.next() {
        match flag.as_str() {
            "--ld" => ld = options.next().ok_or(usage)?.parse()?,
            "--threshold" => threshold = options.next().ok_or(usage)?.parse()?,
            "--barycentric" => barycentric = true,
            "--round-trip" => round_trip = true,
            "--lookup" => lookup = true,
            _ => return Err(usage.into()),
        }
    }
    if args.len() < 3
        || !(threshold > 0.0 && threshold <= 1.0)
        || (lookup && (round_trip || barycentric))
    {
        return Err(usage.into());
    }
    let grid = linear_icosahedron(ld)?;
    // Same hemisphere and atlas, independent native vertex orders.
    let a = surface_to_core(&read_surface(&args[1])?)?;
    let b = surface_to_core(&read_surface(&args[2])?)?;

    // The browser caches both directions by running this again with B first.
    if lookup {
        let rows = map_surface(&grid, &a)?;
        for row in &rows {
            println!("{}", row.nearest_node());
        }
        let ids: Vec<_> = (0..rows.len()).collect();
        for id in nearest_from_std(&grid, &b, &ids)? {
            println!("{id}");
        }
        return Ok(());
    }

    // Read zero-based native A IDs, one per line.
    let mut roi_a = vec![0.0; a.vertices().len()];
    for line in io::stdin().lock().lines() {
        let node = line?.trim().parse::<usize>()?;
        *roi_a.get_mut(node).ok_or("invalid A node")? = 1.0;
    }
    let roi_b = transfer(&grid, &a, &b, &roi_a, barycentric)?;
    let output = if round_trip {
        // Keep fractional values at B. Threshold only the final output.
        let returned = transfer(&grid, &b, &a, &roi_b, barycentric)?;
        report(&roi_a, &returned, threshold);
        returned
    } else {
        roi_b
    };
    for (node, inside) in output.iter().enumerate() {
        if f64::from(*inside) >= threshold {
            println!("{node}");
        }
    }
    Ok(())
}
