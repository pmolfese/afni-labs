//! Single-threaded WebAssembly adapter for the offline, cubic Lesson 14 fixture.
use afni_core::sampling::VolumeSampler;
use std::cell::RefCell;

#[derive(Default)]
struct Viewer {
    size: usize,
    frame: Vec<f32>,
    result: Vec<f64>,
}

thread_local! {
    static VIEWER: RefCell<Viewer> = RefCell::new(Viewer::default());
}

/// JS copies the decoded byte intensities into this float buffer once.
#[no_mangle]
pub extern "C" fn init(size: usize) -> *mut f32 {
    VIEWER.with(|state| {
        let mut view = state.borrow_mut();
        view.size = size;
        view.frame.resize(size.pow(3), 0.0);
        view.result.resize(5 + 8 * 5, 0.0);
        view.frame.as_mut_ptr()
    })
}

/// The returned buffer holds NN, linear, nearest IJK, then eight (i,j,k,value,weight) rows.
/// JS reads it synchronously before the next call.
#[no_mangle]
pub extern "C" fn sample(i: f32, j: f32, k: f32) -> *const f64 {
    VIEWER.with(|state| {
        let mut view = state.borrow_mut();
        let Viewer {
            size,
            frame,
            result,
        } = &mut *view;
        let sampler = VolumeSampler::new([*size; 3], frame).unwrap();
        let q = [i, j, k];
        let Ok(Some(ijk)) = sampler.nearest_ijk(q) else {
            return std::ptr::null();
        };
        result[0] = f64::from(sampler.nearest_neighbor(q).unwrap());
        result[1] = f64::from(sampler.trilinear(q).unwrap());
        result[2..5].copy_from_slice(&ijk.map(|v| v as f64));
        for (row, corner) in result[5..]
            .chunks_exact_mut(5)
            .zip(sampler.trilinear_corners(q).unwrap())
        {
            let [i, j, k] = corner.ijk;
            row.copy_from_slice(&[
                i as f64,
                j as f64,
                k as f64,
                f64::from(corner.value),
                corner.weight,
            ]);
        }
        result.as_ptr()
    })
}
