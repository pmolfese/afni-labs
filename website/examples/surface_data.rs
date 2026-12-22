use afni_io::dset::{DatasetReadOptions, DatasetReader};
use afni_io::surface_io::read_surface;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mesh = read_surface(args.next().ok_or("supply ico_ascii.gii")?)?;
    let n = mesh.n_vertices();
    let options = DatasetReadOptions {
        node_count: Some(n),
    };
    let ds =
        DatasetReader::open_with_options(args.next().ok_or("supply a node dataset")?, options)?
            .load()?;
    println!("{n} {} {} {}", mesh.n_faces(), ds.nvox(), ds.nvals());
    let data = ds.dataset();
    for (v, row) in data.map().row_lookup(n).into_iter().enumerate() {
        match row {
            Some(r) => {
                print!("{v} {r}");
                for column in data.columns() {
                    let value = column
                        .values()
                        .get_f64(r)
                        .ok_or("expected a numeric column")?;
                    print!(" {value:.6}");
                }
                println!();
            }
            None => println!("{v} -1"),
        }
    }
    Ok(())
}
