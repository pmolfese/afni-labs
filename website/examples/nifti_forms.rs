//! Write a volume, then inspect each coded transform independently.
use afni_io::prelude::*;
use std::env;

fn main() -> Result<()> {
    let args: Vec<_> = env::args().collect();
    if args.len() < 3
        || args[3..]
            .iter()
            .any(|s| !matches!(s.as_str(), "--stream" | "--nifti2"))
    {
        eprintln!("usage: nifti_forms INPUT OUTPUT.nii[.gz] [--stream] [--nifti2]");
        std::process::exit(2);
    }
    let (input, output) = (&args[1], &args[2]);
    let options = VolumeWriteOptions {
        overwrite: false,
        nifti_version: if args[3..].iter().any(|s| s == "--nifti2") {
            NiftiVersion::Nifti2
        } else {
            NiftiVersion::Nifti1
        },
        ..Default::default()
    };
    if args[3..].iter().any(|s| s == "--stream") {
        let mut reader = VolumeReader::open(input)?;
        let spec = VolumeWriteSpec::like_reader(&reader)?;
        let mut writer = VolumeFrameWriter::create(output, spec, options)?;
        for index in 0..reader.nvols() {
            writer.write_frame(&reader.frame(index)?)?;
        }
        writer.finish()?;
    } else {
        let data = VolumeDataset::open(input)?;
        data.write_with_options(output, &options)?;
    }

    let file = NiftiReader::open(output)?;
    let h = file.header();
    println!("qform {} {:?}", h.qform_code, h.qform_affine());
    println!("sform {} {:?}", h.sform_code, h.sform_affine());
    Ok(())
}
