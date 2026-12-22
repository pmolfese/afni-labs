use afni_core::signal::Detrend;
use afni_io::dset::{DatasetReadOptions, DatasetReader};
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let name = args.next().ok_or("supply ts_groups.niml.dset")?;
    let row = args.next().ok_or("stored row")?.parse()?;
    let trend = match args.next().as_deref() {
        Some("0") => Detrend::Mean,
        Some("1") => Detrend::Linear,
        Some("2") => Detrend::Quadratic,
        Some("3") => Detrend::Cubic,
        _ => return Err("degree must be 0 through 3".into()),
    };
    let drift = match args.next().as_deref() {
        Some("1") => true,
        Some("0") => false,
        _ => return Err("drift must be 0 or 1".into()),
    };
    let opts = DatasetReadOptions {
        node_count: Some(42),
    };
    let ds = DatasetReader::open_with_options(name, opts)?.load()?;
    let mut y = ds.dataset().time_series()?.copy_series(row)?;
    if y.len() != 40 {
        return Err("expected 40 time points".into());
    }
    if drift {
        for (t, value) in y.iter_mut().enumerate() {
            let u = (t as f64 - 20.0) / 20.0;
            *value += 6.0 * u + 8.0 * u * u;
        }
    }
    trend.apply(&mut y);
    for value in y {
        println!("{value:.9}");
    }
    Ok(())
}
