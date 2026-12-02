// PUBLIC DOMAIN NOTICE: United States Government work; see LICENSE.
mod common;
use afni_core::registration_cost::*;

// Float accumulation/transcendentals vary by platform. 3e-6 absolute + 3e-6
// relative is several float ulps at these scales, not an algorithmic tolerance.
fn close(got: f64, want: f64, context: &str) {
    assert!(
        (got - want).abs() <= 3e-6 + 3e-6 * want.abs(),
        "{context}: got {got:.12}, C {want:.12}, delta {}",
        (got - want).abs()
    );
}
fn nums(s: &str) -> Vec<f32> {
    s.split_whitespace().map(|v| v.parse().unwrap()).collect()
}
fn verify(text: &str) {
    let (mut source, mut base, mut weights) = (vec![], vec![], vec![]);
    let mut options = CostOptions::default();
    let mut blocks = vec![];
    let mut name = String::new();
    let mut geometry = None;
    let mut edges = None;
    let (mut cases, mut scores, mut geometries) = (0, 0, 0);
    for line in text
        .lines()
        .filter(|s| !s.starts_with('#') && !s.is_empty())
    {
        let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "case" => {
                name = rest.into();
                source.clear();
                base.clear();
                weights.clear();
                blocks.clear();
                options = CostOptions::default();
                geometry = None;
                edges = None;
                cases += 1;
            }
            "source" => source = nums(rest),
            "base" => base = nums(rest),
            "weights" => weights = nums(rest),
            "ranges" => {
                let n = nums(rest);
                options.histogram.ranges = (n[0] < n[1]).then_some([(n[0], n[1]), (n[2], n[3])]);
            }
            "hist" => {
                let n: Vec<_> = rest.split_whitespace().collect();
                let bins = n[0].parse().unwrap();
                options.histogram.bins = (bins > 0).then_some(bins);
                options.histogram.power = n[1].parse().unwrap();
            }
            "source_edges" => edges = Some(nums(rest)),
            "base_edges" => {
                options.histogram.boundaries = Some([edges.take().unwrap(), nums(rest)])
            }
            "clips" => {
                let v = nums(rest);
                options.histogram.clips = Some([(v[0], v[1]), (v[2], v[3])]);
            }
            "prepare" => {
                let prepared = if rest == "clipped" {
                    HistogramOptions::clipped(&source, &base).unwrap()
                } else {
                    HistogramOptions::equal_population(&source, &base, 9).unwrap()
                };
                if let Some(expected) = options.histogram.clips {
                    let got = prepared.clips.unwrap();
                    for i in 0..2 {
                        close(got[i].0 as f64, expected[i].0 as f64, "clip bottom");
                        close(got[i].1 as f64, expected[i].1 as f64, "clip top");
                    }
                }
                if let Some(expected) = &options.histogram.boundaries {
                    let got = prepared.boundaries.as_ref().unwrap();
                    for i in 0..2 {
                        assert_eq!(got[i].len(), expected[i].len());
                        for (g, e) in got[i].iter().zip(&expected[i]) {
                            close(*g as f64, *e as f64, "equal population boundary");
                        }
                    }
                }
                options.histogram.clips = prepared.clips;
                options.histogram.boundaries = prepared.boundaries;
            }
            "local_flags" => {
                let v = nums(rest);
                options.local.unweighted_blocks = v[0] != 0.0;
                options.local.old_weight_sum = v[1] != 0.0;
            }
            "power" => options.local.power = rest.parse().unwrap(),
            "overlap" => options.overlap_fraction = Some(rest.parse().unwrap()),
            "block" => blocks.push(
                rest.split_whitespace()
                    .map(|v| v.parse().unwrap())
                    .collect(),
            ),
            "geometry" => {
                let n: Vec<usize> = rest
                    .split_whitespace()
                    .map(|v| v.parse().unwrap())
                    .collect();
                geometry = Some((n[0], n[1]));
                blocks.clear();
            }
            "cost" => {
                let (alias, value) = rest.split_once(' ').unwrap();
                let want: f64 = value.parse().unwrap();
                let b = LocalBlocks::from_indices(source.len(), blocks.clone()).unwrap();
                let o = CostOptions {
                    weights: (!weights.is_empty()).then_some(weights.as_slice()),
                    blocks: Some(&b),
                    ..options.clone()
                };
                let spec: CostSpec = alias.parse().unwrap();
                let got = spec.evaluate(&source, &base, &o);
                if want.is_nan() {
                    assert!(got.is_err(), "{name}/{alias}: C NaN should be a Rust error");
                } else {
                    close(
                        got.unwrap_or_else(|e| panic!("{name}/{alias}: {e}; C={want}")),
                        want,
                        &format!("{name}/{alias}"),
                    );
                }
                scores += 1;
            }
            "end" => {
                if let Some((shape, sparse)) = geometry.take() {
                    let shapes = [
                        BlockShape::Ball,
                        BlockShape::Cube,
                        BlockShape::RhombicDodecahedron,
                        BlockShape::TruncatedOctahedron,
                    ];
                    let points: Vec<_> = (0..11 * 10 * 7)
                        .step_by(4)
                        .map(|i| [i % 11, (i / 11) % 10, i / 110])
                        .collect();
                    let got = if sparse == 3 {
                        LocalBlocks::for_volume([11, 10, 7], [1.0, 1.5, 2.0], None, 2.0).unwrap()
                    } else {
                        LocalBlocks::from_grid(
                            [11, 10, if sparse == 2 { 1 } else { 7 }],
                            [1.0, 1.5, 2.0],
                            (sparse == 1).then_some(points.as_slice()),
                            shapes[shape],
                            4.3,
                            0,
                        )
                        .unwrap()
                    };
                    assert_eq!(
                        got.indices(),
                        blocks,
                        "C geometry shape={shape} sparse={sparse}"
                    );
                    geometries += 1;
                }
            }
            other => panic!("unknown fixture key {other}"),
        }
    }
    assert_eq!(cases, 19);
    assert_eq!(scores, 19 * 13);
    assert_eq!(geometries, 13);
}
#[test]
fn all_costs_and_geometries_match_afni_c() {
    verify(&std::fs::read_to_string(common::data("conformance/registration_cost.ref")).unwrap());
}
#[test]
fn live_c_conformance() {
    if !common::live_enabled() {
        return;
    }
    let path = std::env::temp_dir().join(format!("afni_cost_{}.ref", std::process::id()));
    let output = std::process::Command::new("bash")
        .arg(common::data("regenerate_registration_cost_refs.sh"))
        .env("REGEN_OUT", &path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(path);
    // Compare Rust directly against the newly built C results, not merely two
    // fixture files. This catches drift when the AFNI checkout changes.
    verify(&data);
}
#[test]
fn aliases_modifiers_and_final_pass() {
    for c in CostFunction::ALL {
        let (a, b) = c.names();
        for name in [
            a.to_owned(),
            b.to_owned(),
            a.to_uppercase(),
            format!("-{a}"),
            format!("-{b}"),
        ] {
            assert_eq!(name.parse::<CostFunction>().unwrap(), c);
            assert_eq!(name.parse::<CostSpec>().unwrap().function, c);
        }
    }
    assert_eq!(CostFunction::default(), CostFunction::Hellinger);
    for bad in [
        "",
        "corrati",
        "localPc",
        "-cost mi",
        "lpc+wat:2",
        "lpc+hel:NaN",
        "lpc+hel:",
        "lpc+ZZ+",
    ] {
        assert!(bad.parse::<CostSpec>().is_err(), "accepted {bad}");
    }
    let a: CostSpec = "lpa+".parse().unwrap();
    assert_eq!(a.composite.mutual_information, 0.2);
    let a: CostSpec = "lpa+ZZ".parse().unwrap();
    assert_eq!(a.composite.mutual_information, 0.0);
    let a: CostSpec = "lpa+OLD+ZZ".parse().unwrap();
    assert_eq!(a.composite.mutual_information, 0.2);
    let a: CostSpec = "-LPC+hel*5e-1+nmi:2e+0+ZZ".parse().unwrap();
    assert_eq!(a.composite.hellinger, 0.5);
    assert_eq!(a.composite.normalized_mutual_information, 2.0);
    let x: Vec<f32> = (0..20).map(|i| (i * i % 17) as f32).collect();
    let y: Vec<_> = x.iter().map(|v| -v).collect();
    let blocks = LocalBlocks::from_indices(20, vec![(0..20).collect()]).unwrap();
    let options = CostOptions {
        blocks: Some(&blocks),
        final_pass: true,
        ..Default::default()
    };
    assert_eq!(
        a.evaluate(&x, &y, &options).unwrap(),
        CostSpec::from(CostFunction::LocalPearsonSigned)
            .evaluate(&x, &y, &options)
            .unwrap()
    );
}
#[test]
fn validation_and_degenerate_inputs() {
    let x = vec![1.0; 20];
    let y: Vec<_> = (0..20).map(|v| v as f32).collect();
    let blocks = LocalBlocks::from_indices(20, vec![(0..20).collect()]).unwrap();
    for c in CostFunction::ALL {
        let spec = CostSpec::from(c);
        assert!(spec
            .evaluate(&x, &y[..19], &CostOptions::default())
            .is_err());
        assert!(spec
            .evaluate(
                &x,
                &y,
                &CostOptions {
                    weights: Some(&[0.0; 20]),
                    ..Default::default()
                }
            )
            .is_err());
        assert!(spec
            .evaluate(
                &x,
                &y,
                &CostOptions {
                    weights: Some(&[-1.0; 20]),
                    ..Default::default()
                }
            )
            .is_err());
        assert!(spec
            .evaluate(&[f32::NAN; 20], &y, &CostOptions::default())
            .is_err());
        if c.is_local() {
            assert!(spec.evaluate(&x, &y, &CostOptions::default()).is_err());
            assert_eq!(
                spec.evaluate(
                    &x,
                    &y,
                    &CostOptions {
                        blocks: Some(&blocks),
                        ..Default::default()
                    }
                )
                .unwrap(),
                1e38
            );
        }
    }
    assert!(LocalBlocks::from_indices(20, vec![vec![20]]).is_err());
    assert!(LocalBlocks::from_indices(20, vec![vec![1, 1]]).is_err());
    assert!(LocalBlocks::from_grid([3, 3, 1], [1.0; 3], None, BlockShape::Cube, 0.0, 0).is_err());
    let spec = CostSpec::from(CostFunction::Hellinger);
    for hist in [
        HistogramOptions {
            bins: Some(2),
            ..Default::default()
        },
        HistogramOptions {
            ranges: Some([(0.0, 0.0), (0.0, 1.0)]),
            ..Default::default()
        },
        HistogramOptions {
            boundaries: Some(std::array::from_fn(|_| vec![0.0, 1.0, 1.0, 2.0])),
            ..Default::default()
        },
    ] {
        assert!(spec
            .evaluate(
                &x,
                &y,
                &CostOptions {
                    histogram: hist,
                    ..Default::default()
                }
            )
            .is_err());
    }
}
