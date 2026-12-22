use afni_io::prelude::*;

fn main() -> Result<()> {
    let name = std::env::args().nth(1).expect("supply a dataset path");
    let reader = DatasetReader::open_with_options(
        name,
        DatasetReadOptions {
            node_count: std::env::args()
                .nth(2)
                .map(|s| s.parse().expect("node count")),
        },
    )?;
    let dset = reader.load()?;
    println!("{} bricks, {} rows", dset.nvals(), dset.nvox());
    for iv in 0..dset.nvals() {
        let brick = dset.extract_float_brick(iv)?;
        println!("{} {:.6}", dset.brick_label(iv).unwrap(), brick[0]);
    }
    Ok(())
}
