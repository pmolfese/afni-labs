use afni_io::adapt::surface_to_core;
use afni_io::surface_io::read_surface;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mesh = surface_to_core(&read_surface(args.next().ok_or("supply a GIfTI mesh")?)?)?;
    let mode = args.next().ok_or("choose rings or mm")?;
    let limit: u32 = args.next().ok_or("supply a limit")?.parse()?;
    let mut search = mesh.searcher();
    let seeds = match args.next() {
        Some(arg) => {
            let id: u32 = arg.parse()?;
            if id as usize >= mesh.vertices().len() {
                return Err("invalid seed".into());
            }
            id..id + 1
        }
        None => 0..mesh.vertices().len() as u32,
    };
    for seed in seeds {
        let mut ids = match mode.as_str() {
            "rings" if (1..=10).contains(&limit) => {
                mesh.topology().within_rings(seed, limit as usize)?
            }
            "mm" if (1..=100).contains(&limit) => search
                .within_distance(seed, f64::from(limit))?
                .into_iter()
                .map(|(v, _)| v)
                .collect(),
            _ => return Err("use rings 1–10 or mm 1–100".into()),
        };
        ids.sort_unstable();
        print!("{seed}");
        for id in ids {
            print!(" {id}");
        }
        println!();
    }
    Ok(())
}
