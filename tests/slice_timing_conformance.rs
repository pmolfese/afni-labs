//! Live comparison with every public AFNI `3dTshift` interpolation path.

use std::fs;
use std::process::Command;

use afni_core::slice_timing::{
    slice_time_correct_frames, SliceTimeInterpolation, SliceTimeOptions, SliceTimeReference,
};

fn put_i16(bytes: &mut [u8], offset: usize, value: i16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_i32(bytes: &mut [u8], offset: usize, value: i32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_f32(bytes: &mut [u8], offset: usize, value: f32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_slice_timed_nifti(path: &std::path::Path, dims: [usize; 3], tr: f32, frames: &[Vec<f32>]) {
    let voxels: usize = dims.into_iter().product();
    let mut bytes = vec![0_u8; 352 + 4 * voxels * frames.len()];
    put_i32(&mut bytes, 0, 348);
    put_i16(&mut bytes, 40, 4);
    for (axis, &size) in dims.iter().enumerate() {
        put_i16(&mut bytes, 42 + 2 * axis, size as i16);
    }
    put_i16(&mut bytes, 48, frames.len() as i16);
    put_i16(&mut bytes, 70, 16); // DT_FLOAT32
    put_i16(&mut bytes, 72, 32);
    put_i16(&mut bytes, 74, 0); // slice_start
    put_f32(&mut bytes, 80, 1.0);
    put_f32(&mut bytes, 84, 1.0);
    put_f32(&mut bytes, 88, 1.0);
    put_f32(&mut bytes, 92, tr);
    put_f32(&mut bytes, 108, 352.0);
    put_i16(&mut bytes, 120, dims[2] as i16 - 1); // slice_end
    bytes[122] = 1; // NIFTI_SLICE_SEQ_INC
    bytes[123] = 10; // millimetres | seconds
    put_f32(&mut bytes, 132, tr / dims[2] as f32);
    bytes[344..348].copy_from_slice(b"n+1\0");
    let mut at = 352;
    for frame in frames {
        assert_eq!(frame.len(), voxels);
        for value in frame {
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            at += 4;
        }
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn slice_time_interpolation_modes_match_live_afni() {
    if Command::new("3dTshift").arg("-help").output().is_err() {
        eprintln!("skipping live slice-time comparison: 3dTshift is not installed");
        return;
    }
    let dims = [3, 2, 4];
    let tr = 2.0_f32;
    let offsets = [0.0, 0.5, 1.0, 1.5];
    let frame_count = 18;
    let voxels: usize = dims.into_iter().product();
    let frames: Vec<Vec<f32>> = (0..frame_count)
        .map(|time| {
            (0..voxels)
                .map(|voxel| {
                    let slice = voxel / (dims[0] * dims[1]);
                    40.0 + 0.17 * time as f32
                        + (0.51 * time as f32 + 0.13 * voxel as f32).sin()
                        + 0.2 * (0.21 * time as f32 - 0.3 * slice as f32).cos()
                })
                .collect()
        })
        .collect();

    let tag = format!("afni-core-tshift-{}", std::process::id());
    let input = std::env::temp_dir().join(format!("{tag}-input.nii"));
    write_slice_timed_nifti(&input, dims, tr, &frames);
    let cases = vec![
        ("fourier", vec!["-Fourier"], SliceTimeOptions::default()),
        (
            "linear",
            vec!["-linear"],
            SliceTimeOptions {
                interpolation: SliceTimeInterpolation::Linear,
                ..SliceTimeOptions::default()
            },
        ),
        (
            "cubic",
            vec!["-cubic"],
            SliceTimeOptions {
                interpolation: SliceTimeInterpolation::Cubic,
                ..SliceTimeOptions::default()
            },
        ),
        (
            "quintic",
            vec!["-quintic"],
            SliceTimeOptions {
                interpolation: SliceTimeInterpolation::Quintic,
                ..SliceTimeOptions::default()
            },
        ),
        (
            "heptic",
            vec!["-heptic"],
            SliceTimeOptions {
                interpolation: SliceTimeInterpolation::Heptic,
                ..SliceTimeOptions::default()
            },
        ),
        (
            "wsinc5",
            vec!["-wsinc5"],
            SliceTimeOptions {
                interpolation: SliceTimeInterpolation::WeightedSinc5,
                ..SliceTimeOptions::default()
            },
        ),
        (
            "wsinc9",
            vec!["-wsinc9"],
            SliceTimeOptions {
                interpolation: SliceTimeInterpolation::WeightedSinc9,
                ..SliceTimeOptions::default()
            },
        ),
        (
            "reference-ignore",
            vec!["-Fourier", "-tzero", "0.5", "-ignore", "2"],
            SliceTimeOptions {
                ignore: 2,
                reference: SliceTimeReference::Offset(0.5),
                ..SliceTimeOptions::default()
            },
        ),
    ];

    for (name, arguments, options) in cases {
        let output = std::env::temp_dir().join(format!("{tag}-{name}.nii"));
        let status = Command::new("3dTshift")
            .args(["-tpattern", "seq+z", "-prefix"])
            .arg(&output)
            .args(arguments)
            .arg(&input)
            .status()
            .unwrap();
        assert!(status.success());
        let dump = Command::new("3dmaskdump")
            .arg("-noijk")
            .arg(&output)
            .output()
            .unwrap();
        assert!(dump.status.success());
        let expected_rows: Vec<Vec<f64>> = String::from_utf8(dump.stdout)
            .unwrap()
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                line.split_whitespace()
                    .map(|value| value.parse().unwrap())
                    .collect()
            })
            .collect();
        assert_eq!(expected_rows.len(), voxels);
        assert!(expected_rows.iter().all(|row| row.len() == frame_count));

        let mut actual: Vec<Vec<f64>> = frames
            .iter()
            .map(|frame| frame.iter().map(|&value| f64::from(value)).collect())
            .collect();
        slice_time_correct_frames(&mut actual, dims, f64::from(tr), &offsets, options).unwrap();
        let mut largest_difference = 0.0_f64;
        for voxel in 0..voxels {
            for time in 0..frame_count {
                largest_difference = largest_difference
                    .max((actual[time][voxel] - expected_rows[voxel][time]).abs());
            }
        }
        let _ = fs::remove_file(output);
        assert!(
            largest_difference < 2.0e-5,
            "Rust and AFNI differ by {largest_difference} for {name}"
        );
    }
    let _ = fs::remove_file(input);
}
