use afni_io::prelude::*;

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let name = args.next().ok_or("supply a dataset path")?;
    let threshold = args.next().ok_or("supply a threshold")?.parse::<f64>()?;
    let ds = DatasetReader::open(name)?.load()?;
    for iv in 0..ds.nvals() {
        let col = ds.dataset().column_at(iv)?;
        let q = col.q_for_threshold(threshold).transpose()?;
        match q {
            Some(value) => println!("{} {:.8}", col.label(), value.get()),
            None => println!("{} missing", col.label()),
        }
    }
    Ok(())
}
