//! Live comparison with AFNI's `3dAutomask` when it is installed.

use std::fs;
use std::process::Command;

use afni_core::automask::{automask_2d, automask_frames, AutomaskOptions, FrameCombination};

fn put_i16(bytes: &mut [u8], offset: usize, value: i16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_i32(bytes: &mut [u8], offset: usize, value: i32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_f32(bytes: &mut [u8], offset: usize, value: f32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_nifti(path: &std::path::Path, dims: [usize; 3], values: &[f32]) {
    let mut bytes = vec![0_u8; 352 + 4 * values.len()];
    put_i32(&mut bytes, 0, 348);
    put_i16(&mut bytes, 40, 3);
    for (axis, &size) in dims.iter().enumerate() {
        put_i16(&mut bytes, 42 + 2 * axis, size as i16);
    }
    put_i16(&mut bytes, 48, 1);
    put_i16(&mut bytes, 70, 16); // DT_FLOAT32
    put_i16(&mut bytes, 72, 32);
    put_f32(&mut bytes, 76, 1.0);
    put_f32(&mut bytes, 80, 1.0);
    put_f32(&mut bytes, 84, 1.0);
    put_f32(&mut bytes, 88, 1.0);
    put_f32(&mut bytes, 108, 352.0);
    bytes[344..348].copy_from_slice(b"n+1\0");
    for (index, value) in values.iter().enumerate() {
        let offset = 352 + 4 * index;
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn default_3d_automask_matches_live_afni() {
    if Command::new("3dAutomask").arg("-help").output().is_err() {
        eprintln!("skipping live automask comparison: 3dAutomask is not installed");
        return;
    }

    let dims = [24, 22, 20];
    let mut values = Vec::with_capacity(dims.into_iter().product());
    for k in 0..dims[2] {
        for j in 0..dims[1] {
            for i in 0..dims[0] {
                let x = (i as f32 - 11.5) / 8.0;
                let y = (j as f32 - 10.5) / 7.0;
                let z = (k as f32 - 9.5) / 6.0;
                let radius = x * x + y * y + z * z;
                let background = 0.02 * ((13 * i + 7 * j + 3 * k) % 17) as f32;
                let mut value = if radius < 1.0 {
                    80.0 + 8.0 * x - 5.0 * y + 3.0 * z
                } else {
                    background
                };
                // A thin attachment and a separate bright island exercise
                // peel/restore and largest-component behavior.
                if (18..=21).contains(&i) && j == 11 && k == 10 {
                    value = 70.0;
                }
                if (2..=4).contains(&i) && (2..=4).contains(&j) && (2..=4).contains(&k) {
                    value = 65.0;
                }
                // An internal dark pocket exercises the exterior-background pass.
                if (10..=11).contains(&i) && (10..=11).contains(&j) && (9..=10).contains(&k) {
                    value = 0.0;
                }
                values.push(value);
            }
        }
    }

    let tag = format!("afni-core-automask-{}", std::process::id());
    let input = std::env::temp_dir().join(format!("{tag}-input.nii"));
    write_nifti(&input, dims, &values);
    let widened: Vec<f64> = values.iter().map(|&value| value as f64).collect();

    let cases: [(&str, &[&str], AutomaskOptions); 5] = [
        ("default", &[], AutomaskOptions::default()),
        (
            "fixed",
            &["-nograd"],
            AutomaskOptions {
                gradual: false,
                ..AutomaskOptions::default()
            },
        ),
        (
            "clip-peel",
            &["-clfrac", "0.35", "-peels", "2", "-nbhrs", "12"],
            AutomaskOptions {
                clip_fraction: 0.35,
                peel_count: 2,
                peel_threshold: 12,
                ..AutomaskOptions::default()
            },
        ),
        (
            "exterior",
            &["-eclip"],
            AutomaskOptions {
                exterior_clip: true,
                ..AutomaskOptions::default()
            },
        ),
        (
            "no-peel",
            &["-peels", "0"],
            AutomaskOptions {
                peel_count: 0,
                ..AutomaskOptions::default()
            },
        ),
    ];

    for (name, arguments, options) in cases {
        let output = std::env::temp_dir().join(format!("{tag}-{name}-mask.nii"));
        let mut command = Command::new("3dAutomask");
        command
            .arg("-q")
            .args(arguments)
            .arg("-prefix")
            .arg(&output)
            .arg(&input);
        assert!(command.status().unwrap().success());
        let dump = Command::new("3dmaskdump")
            .arg("-noijk")
            .arg(&output)
            .output()
            .unwrap();
        assert!(dump.status.success());
        let expected: Vec<bool> = String::from_utf8(dump.stdout)
            .unwrap()
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| line.trim().parse::<f64>().unwrap() != 0.0)
            .collect();

        let actual =
            automask_frames(&[&widened], dims, FrameCombination::MeanAbsolute, options).unwrap();
        assert_eq!(expected.len(), actual.mask.len());
        let differences = expected
            .iter()
            .zip(&actual.mask)
            .filter(|(left, right)| left != right)
            .count();
        let _ = fs::remove_file(output);
        assert_eq!(differences, 0, "Rust and AFNI differ for {name}");
    }

    let _ = fs::remove_file(input);
}

#[test]
fn two_dimensional_automask_matches_live_afni() {
    if Command::new("3dAutomask").arg("-help").output().is_err() {
        eprintln!("skipping live 2D comparison: 3dAutomask is not installed");
        return;
    }
    let dims = [32, 30, 1];
    let mut values = Vec::with_capacity(dims.into_iter().product());
    for j in 0..dims[1] {
        for i in 0..dims[0] {
            let x = (i as f32 - 15.5) / 11.0;
            let y = (j as f32 - 14.5) / 9.0;
            let mut value = if x * x + y * y < 1.0 {
                50.0 + 3.0 * x - 2.0 * y
            } else {
                0.01 * ((7 * i + 3 * j) % 13) as f32
            };
            if (2..=4).contains(&i) && (2..=4).contains(&j) {
                value = -45.0;
            }
            values.push(value);
        }
    }
    let tag = format!("afni-core-automask-2d-{}", std::process::id());
    let input = std::env::temp_dir().join(format!("{tag}-input.nii"));
    let output = std::env::temp_dir().join(format!("{tag}-mask.nii"));
    write_nifti(&input, dims, &values);
    assert!(Command::new("3dAutomask")
        .args(["-q", "-prefix"])
        .arg(&output)
        .arg(&input)
        .status()
        .unwrap()
        .success());
    let dump = Command::new("3dmaskdump")
        .arg("-noijk")
        .arg(&output)
        .output()
        .unwrap();
    assert!(dump.status.success());
    let expected: Vec<bool> = String::from_utf8(dump.stdout)
        .unwrap()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.trim().parse::<f64>().unwrap() != 0.0)
        .collect();
    let widened: Vec<f64> = values.iter().map(|&value| value as f64).collect();
    let actual = automask_2d(&widened, [dims[0], dims[1]], 0.5).unwrap();
    let differences = expected
        .iter()
        .zip(&actual.mask)
        .filter(|(left, right)| left != right)
        .count();
    let _ = fs::remove_file(input);
    let _ = fs::remove_file(output);
    assert_eq!(differences, 0, "Rust and AFNI 2D automasks differ");
}
