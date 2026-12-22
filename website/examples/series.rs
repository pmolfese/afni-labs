use afni_core::correlation::{pearson, spearman};
use afni_core::instacorr::prepare_dataset;
use afni_io::dset::{DatasetReadOptions, DatasetReader};
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let name = args.next().ok_or("supply ts_groups.niml.dset")?;
    let row = args.next().ok_or("supply a row in 0..42")?.parse()?;
    let opts = DatasetReadOptions {
        node_count: Some(42),
    };
    let ds = DatasetReader::open_with_options(name, opts)?.load()?;
    let time = ds.dataset().time_series()?;
    let x = time.copy_series(5)?;
    let y = time.copy_series(row)?;
    // Preparation preserves shape. Compare the original series below.
    let prepared = prepare_dataset(ds.dataset(), &Default::default())?;
    println!("{} {}", prepared.row_count(), prepared.time_point_count());
    for (a, b) in x.iter().zip(&y) {
        println!("{a:.7} {b:.7}");
    }
    println!("{:.8} {:.8}", pearson(&x, &y)?, spearman(&x, &y)?);
    Ok(())
}
