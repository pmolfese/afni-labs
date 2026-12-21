use afni_core::sampling::VolumeSampler;

const DATA: [f32; 8] = [0., 1., 10., 11., 100., 101., 110., 111.];

#[test]
fn fractional_weights_ties_and_last_center() {
    let s = VolumeSampler::new([2; 3], &DATA).unwrap();
    let q = [0.25, 0.5, 0.75];
    assert_eq!(s.nearest_ijk(q).unwrap(), Some([0, 1, 1]));
    assert_eq!(s.nearest_neighbor(q).unwrap(), 110.);
    assert_eq!(s.trilinear(q).unwrap(), 80.25);
    let corners = s.trilinear_corners(q).unwrap();
    assert_eq!(corners.map(|r| r.value), DATA);
    assert_eq!(corners[6].ijk, [0, 1, 1]);
    assert_eq!(corners[6].weight, 0.75 * 0.5 * 0.75);
    assert_eq!(corners.iter().map(|r| r.weight).sum::<f64>(), 1.0);
    assert_eq!(
        s.trilinear_corners([0.5; 3]).unwrap().map(|r| r.weight),
        [0.125; 8]
    );
    assert_eq!(s.trilinear_corners([1.; 3]).unwrap()[7].weight, 1.);
    assert_eq!(s.trilinear([1.; 3]).unwrap(), 111.);
}

#[test]
fn afni_edge_margin_and_singleton_axes() {
    let s = VolumeSampler::new([2, 1, 1], &[5., 10.]).unwrap();
    let custom = s.with_outside_value(-999.);
    for (x, expected) in [(-0.499, 5.), (0.5, 7.5), (2.0 - 0.501, 10.)] {
        assert_eq!(s.trilinear([x, 0., 0.]).unwrap(), expected);
    }
    for q in [[-0.5, 0., 0.], [1.5, 0., 0.], [0., 0.5, 0.], [0., 0., -0.5]] {
        assert_eq!(s.nearest_ijk(q).unwrap(), None);
        assert_eq!(s.nearest_neighbor(q).unwrap(), 0.);
        assert_eq!(custom.nearest_neighbor(q).unwrap(), -999.);
        assert_eq!(custom.trilinear(q).unwrap(), -999.);
        assert!(custom.trilinear_corners(q).is_err());
    }
}

#[test]
fn reject_bad_shapes_and_nonfinite_indices() {
    for dims in [[0, 1, 1], [2, 2, 3], [usize::MAX, 2, 1]] {
        assert!(VolumeSampler::new(dims, &DATA).is_err());
    }
    let s = VolumeSampler::new([2; 3], &DATA).unwrap();
    for q in [
        [f32::NAN, 0., 0.],
        [0., f32::INFINITY, 0.],
        [100., 0., f32::NEG_INFINITY],
    ] {
        assert!(s.nearest_neighbor(q).is_err());
        assert!(s.trilinear(q).is_err());
        assert!(s.trilinear_corners(q).is_err());
    }
}

/// Set AFNI_GA_PROBE to tests/data/ga_sampling.c compiled with AFNI's libmri.
#[test]
#[ignore = "requires the AFNI C probe"]
fn compare_live_ga() {
    let probe = std::env::var_os("AFNI_GA_PROBE").expect("set AFNI_GA_PROBE");
    let output = std::process::Command::new(probe).output().unwrap();
    assert!(output.status.success());
    let data: Vec<_> = (0..105).map(|n| (73 * n % 251 - 125) as f32).collect();
    let mut max_error = 0.0_f32;
    let mut different = 0;
    assert_eq!(output.stdout.len(), 2 * (32768 + 72) * 32);
    for row in output.stdout.chunks_exact(32) {
        let floats: [f32; 8] =
            std::array::from_fn(|i| f32::from_ne_bytes(row[4 * i..4 * i + 4].try_into().unwrap()));
        let [nx, ny, nz, i, j, k, nn, linear] = floats;
        let dims = [nx as usize, ny as usize, nz as usize];
        let s = VolumeSampler::new(dims, &data[..dims.iter().product()])
            .unwrap()
            .with_outside_value(-999.);
        let q = [i, j, k];
        assert_eq!(s.nearest_neighbor(q).unwrap(), nn, "{dims:?} at {q:?}");
        let value = s.trilinear(q).unwrap();
        let err = (value - linear).abs();
        max_error = max_error.max(err);
        different += usize::from(err != 0.);
        assert!(err <= 3e-5, "{dims:?} at {q:?}: {value} vs {linear}");
    }
    println!(
        "{} samples, {different} trilinear differences, max absolute error {max_error:e}",
        output.stdout.len() / 32
    );
}
