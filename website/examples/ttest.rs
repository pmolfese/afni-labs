use afni_core::stat::{StatKind, StatSpec};
use afni_core::stats::{critical_value, p_value, Tail};
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let df = args.next().ok_or("supply degrees of freedom")?.parse()?;
    let t = args.next().ok_or("supply a t statistic")?.parse()?;
    let spec = StatSpec::new(StatKind::Ttest, &[df], 0.0);
    let p = p_value(&spec, t, Tail::TwoSided)?.p();
    let cutoff = critical_value(&spec, 0.01, Tail::TwoSided)?;
    println!("{p:.12} {cutoff:.8}");
    Ok(())
}
