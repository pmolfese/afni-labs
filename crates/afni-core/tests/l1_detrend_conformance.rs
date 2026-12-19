// PUBLIC DOMAIN NOTICE
//
// This file is part of afni-core, a United States Government Work (17 U.S.C.
// 105). It is in the public domain in the United States; outside the US,
// rights are waived under CC0 1.0. See LICENSE.

//! Conformance of `detrend_l1` against AFNI's `THD_generic_detrend_L1` path.

mod common;

use afni_core::signal::detrend_l1;

#[derive(Debug)]
struct Case {
    name: String,
    polynomial_degree: Option<usize>,
    input: Vec<f64>,
    orts: Vec<Vec<f64>>,
    coefficients: Vec<f64>,
    output: Vec<f64>,
}

fn numbers(text: &str) -> Vec<f64> {
    text.split_whitespace()
        .map(|value| value.parse().unwrap())
        .collect()
}

fn cases() -> Vec<Case> {
    let contents = std::fs::read_to_string(common::data("conformance/l1_detrend.ref")).unwrap();
    let mut cases = Vec::new();
    let mut current = None;
    for line in contents.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "case" => {
                current = Some(Case {
                    name: rest.into(),
                    polynomial_degree: None,
                    input: Vec::new(),
                    orts: Vec::new(),
                    coefficients: Vec::new(),
                    output: Vec::new(),
                });
            }
            "params" => {
                let parameters: Vec<isize> = rest
                    .split_whitespace()
                    .map(|value| value.parse().unwrap())
                    .collect();
                current.as_mut().unwrap().polynomial_degree =
                    (parameters[1] >= 0).then_some(parameters[1] as usize);
            }
            "in" => current.as_mut().unwrap().input = numbers(rest),
            "ort" => current.as_mut().unwrap().orts.push(numbers(rest)),
            "fit" => current.as_mut().unwrap().coefficients = numbers(rest),
            "out" => current.as_mut().unwrap().output = numbers(rest),
            "end" => cases.push(current.take().unwrap()),
            other => panic!("unknown fixture field {other}"),
        }
    }
    cases
}

#[test]
fn matches_afni_cl1_detrending() {
    let cases = cases();
    assert_eq!(cases.len(), 7);
    for case in cases {
        let mut actual = case.input.clone();
        let report = detrend_l1(&mut actual, case.polynomial_degree, &case.orts).unwrap();
        for (index, (ours, afni)) in report
            .coefficients
            .iter()
            .zip(&case.coefficients)
            .enumerate()
        {
            assert!(
                (ours - afni).abs() <= 2e-5,
                "{} coefficient {index}: Rust {ours}, AFNI {afni}",
                case.name
            );
        }
        for (index, (ours, afni)) in actual.iter().zip(&case.output).enumerate() {
            assert!(
                (ours - afni).abs() <= 2e-5,
                "{} sample {index}: Rust {ours}, AFNI {afni}",
                case.name
            );
        }
        let expected_error: f64 = case.output.iter().map(|value| value.abs()).sum();
        assert!(
            (report.absolute_error - expected_error).abs() <= 5e-5,
            "{} absolute error: Rust {}, AFNI residual sum {expected_error}",
            case.name,
            report.absolute_error
        );
    }
}

#[test]
fn live_harness_agrees_with_committed_cases() {
    if !common::live_enabled() {
        eprintln!("skipping: set AFNI_CORE_LIVE=1 to rebuild the AFNI L1 fixture");
        return;
    }
    let committed = std::fs::read_to_string(common::data("conformance/l1_detrend.ref")).unwrap();
    let generated =
        std::env::temp_dir().join(format!("afni-core-l1-detrend-{}.ref", std::process::id()));
    let output = std::process::Command::new("bash")
        .arg(common::data("regenerate_l1_detrend_refs.sh"))
        .env("REGEN_OUT", &generated)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let regenerated = std::fs::read_to_string(&generated).unwrap();
    let _ = std::fs::remove_file(generated);
    let without_version = |text: &str| {
        text.lines()
            .filter(|line| !line.starts_with("# afni_version"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(without_version(&regenerated), without_version(&committed));
}
