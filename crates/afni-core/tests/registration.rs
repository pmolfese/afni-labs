//! Deterministic, synthetic registration tests. No files or GPU required.
use afni_core::{
    affine::{AffineTransform, CoordinateConvention::AfniDICOM},
    registration::{Frame, Model, Registration},
    registration_cost::{CostOptions, CostSpec},
};

fn identity() -> [[f64; 4]; 4] {
    *AffineTransform::identity(AfniDICOM).matrix()
}

fn phantom(shift: isize) -> Vec<f32> {
    (0..24isize.pow(3))
        .map(|p| {
            let (x, y, z) = (p % 24 - shift, p / 24 % 24, p / 576);
            if (x - 9).pow(2) + 2 * (y - 10).pow(2) + 3 * (z - 13).pow(2) < 49 {
                (x + 3 * y + z) as f32
            } else {
                0.
            }
        })
        .collect()
}

#[test]
fn translation_dicom_direction_and_cost() {
    let (x, y) = (phantom(0), phantom(2));
    let mut grid = identity();
    grid[0] = [0., -1., 0., 8.];
    grid[1] = [2., 0., 0., -4.];
    let pair = Registration {
        base: Frame::new([24; 3], &x, grid).unwrap(),
        source: Frame::new([24; 3], &y, grid).unwrap(),
    };
    let cost = "ls"
        .parse::<CostSpec>()
        .unwrap()
        .evaluate(&y, &x, &CostOptions::default())
        .unwrap();
    let fit = pair.allineate(Model::Translation).unwrap();
    assert!((fit.initial_cost - cost).abs() < 0.0002);
    assert!(fit.cost < 1e-8);
    let mapped = fit.base_to_source.apply_point([0.; 3]).unwrap();
    for (a, b) in mapped.into_iter().zip([0., 4., 0.]) {
        assert!((a - b).abs() < 1e-6);
    }
    let pull = pair.pull(&fit.base_to_source).unwrap();
    assert_eq!(pair.resample(&pull).unwrap(), x);
}

#[test]
fn multiscale_identity_and_bad_inputs() {
    let x = phantom(0);
    assert!(Frame::new([24; 3], &x[..10], identity()).is_err());
    assert!(Frame::new([1; 3], &[0.], identity()).is_err());
    assert!(Frame::new([2, 1, 1], &[1., f32::NAN], identity()).is_err());
    let f = Frame::new([24; 3], &x, identity()).unwrap();
    let p = Registration {
        base: f.clone(),
        source: f,
    };
    for model in [
        Model::Translation,
        Model::Rigid,
        Model::ShiftRotateScale,
        Model::Affine,
    ] {
        let fit = p.allineate(model).unwrap();
        assert_eq!(fit.base_to_source.matrix(), &identity());
    }
    assert!(p.allineate_with(Model::Affine, |_, _| Ok(vec![])).is_err());
    assert!(p
        .allineate_with(Model::Rigid, |b, _| Ok(vec![f64::NAN; b.len()]))
        .is_err());
    assert!(p.score(&[], 0).is_err());
}

#[test]
fn nonlinear_refinement_moves_toward_target_and_preserves_orientation() {
    let (x, y) = (phantom(0), phantom(1));
    let p = Registration {
        base: Frame::new([24; 3], &x, identity()).unwrap(),
        source: Frame::new([24; 3], &y, identity()).unwrap(),
    };
    let m = p.pull(&AffineTransform::identity(AfniDICOM)).unwrap();
    let warp = p.qwarp(m).unwrap();
    let output = p.deform(&warp).unwrap();
    let mse =
        |b: &[f32]| x.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f32>() / x.len() as f32;
    assert!(mse(&output.image) < mse(&y));
    for z in 1..23 {
        for j in 1..23 {
            for i in 1..23 {
                let q = [i as f32, j as f32, z as f32];
                let roundtrip = warp.base_ijk(warp.source_ijk(q));
                assert!(roundtrip
                    .into_iter()
                    .zip(q)
                    .all(|(a, b)| (a - b).abs() < 1e-4));
                let mut d = [[0.; 3]; 3];
                for axis in 0..3 {
                    let mut a = q;
                    let mut b = q;
                    a[axis] += 0.5;
                    b[axis] -= 0.5;
                    let (u, v) = (warp.source_ijk(a), warp.source_ijk(b));
                    d[axis] = std::array::from_fn(|t| u[t] - v[t]);
                }
                let [a, b, c] = d;
                let det = a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                    + a[2] * (b[0] * c[1] - b[1] * c[0]);
                assert!(det > 0.);
            }
        }
    }
}
