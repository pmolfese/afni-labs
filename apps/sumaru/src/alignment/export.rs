//! AFNI matrices include native plumb geometry, so raw oblique inputs work too.
use super::session::{Dataset, Session};
use anyhow::{Context, Result, ensure};
use glam::DMat4;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Copy)]
pub enum Format {
    Allineate,
    PreMatrix,
}
impl Format {
    pub fn filename(self) -> &'static str {
        match self {
            Self::Allineate => "epi_to_anat.aff12.1D",
            Self::PreMatrix => "anat_to_epi_pre.1D",
        }
    }
}
fn attribute_tool() -> Result<PathBuf> {
    let mut dirs: Vec<_> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join("abin"));
    }
    dirs.into_iter().map(|d|d.join("3dAttribute")).find(|p|p.is_file()).context("AFNI matrix export needs 3dAttribute on PATH or in ~/abin to resolve native oblique geometry")
}
fn attribute(tool: &Path, name: &str, dataset: &Dataset) -> Result<DMat4> {
    let out = Command::new(tool)
        .args([name])
        .arg(&dataset.path)
        .output()?;
    ensure!(
        out.status.success(),
        "Unable to read {name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let values: Vec<f64> = String::from_utf8(out.stdout)?
        .split_whitespace()
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()?;
    ensure!(
        values.len() == 12 && values.iter().all(|v| v.is_finite()),
        "Invalid AFNI geometry for {}",
        dataset.path.display()
    );
    let v = values;
    let matrix = DMat4::from_cols_array(&[
        v[0], v[4], v[8], 0., v[1], v[5], v[9], 0., v[2], v[6], v[10], 0., v[3], v[7], v[11], 1.,
    ]);
    ensure!(matrix.determinant().abs() > 1e-12, "Singular AFNI geometry");
    Ok(matrix)
}
/// Fixed AFNI plumb/DICOM -> moving AFNI plumb/DICOM, accounting for both real affines.
pub fn allineate_matrix(
    t: DMat4,
    fixed_real: DMat4,
    moving_real: DMat4,
    fixed_plumb: DMat4,
    moving_plumb: DMat4,
) -> DMat4 {
    moving_plumb * moving_real.inverse() * t.inverse() * fixed_real * fixed_plumb.inverse()
}
pub fn save(session: &Session, path: &Path, format: Format) -> Result<()> {
    let fixed = session.datasets[0].as_ref().context("Load anatomy first")?;
    let moving = session.datasets[1].as_ref().context("Load EPI first")?;
    let tool = attribute_tool()?;
    let fixed_plumb = attribute(&tool, "IJK_TO_DICOM", fixed)?;
    let moving_plumb = attribute(&tool, "IJK_TO_DICOM", moving)?;
    let c = DMat4::from_scale(glam::DVec3::new(-1., -1., 1.));
    for d in [fixed, moving] {
        let real = attribute(&tool, "IJK_TO_DICOM_REAL", d)?;
        ensure!(
            (real - c * d.affine)
                .to_cols_array()
                .iter()
                .all(|v| v.abs() < 0.002),
            "Input geometry changed since loading: {}. Reload it before exporting.",
            d.path.display()
        );
    }
    // Always export the accepted/manual transform, never a comparison preview.
    let m = allineate_matrix(
        session.pose.matrix(session.pivot),
        fixed.affine,
        moving.affine,
        fixed_plumb,
        moving_plumb,
    );
    ensure!(m.is_finite(), "Nonfinite export matrix");
    let mut text =
        String::from("# sumaru: accepted transform; native AFNI plumb/DICOM geometry included\n");
    text.push_str(match format {
        Format::Allineate=>"# 3dAllineate -source EPI -base ANATOMY -master ANATOMY -1Dmatrix_apply THIS_FILE\n# Maps base anatomy coordinates to source EPI coordinates (AFNI pull matrix).\n",
        Format::PreMatrix=>"# align_epi_anat.py -anat ANATOMY -epi EPI -pre_matrix THIS_FILE\n# Maps anatomy to EPI for 3dWarp -matvec_in2out; replaces AEA obliquity initialization.\n",
    });
    for (name, d) in [("anatomy", fixed), ("EPI", moving)] {
        text.push_str(&format!(
            "# {name}: {} [frame {}]\n",
            d.path.display().to_string().replace(['\n', '\r'], " "),
            d.frame
        ));
    }
    let rows: Vec<String> = (0..3)
        .map(|r| {
            (0..4)
                .map(|c| format!("{:.15}", m.col(c)[r]))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    text.push_str(&rows.join(match format {
        Format::Allineate => " ",
        Format::PreMatrix => "\n",
    }));
    text.push('\n');
    std::fs::write(path, text)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;
    #[test]
    fn oblique_afni_matrix_maps_matching_voxels_in_both_spaces() {
        let f = DMat4::from_translation(DVec3::new(40., -12., 11.)) * DMat4::from_rotation_y(0.3);
        let m = DMat4::from_translation(DVec3::new(-9., 32., 2.))
            * DMat4::from_rotation_z(-0.4)
            * DMat4::from_scale(DVec3::new(1., 1., 2.));
        let fp = DMat4::from_translation(DVec3::new(-40., 12., 11.))
            * DMat4::from_scale(DVec3::new(-1., -1., 1.));
        let mp = DMat4::from_translation(DVec3::new(9., -32., 2.))
            * DMat4::from_scale(DVec3::new(-1., -1., 2.));
        let t = DMat4::from_translation(DVec3::new(3., -2., 1.)) * DMat4::from_rotation_x(0.1);
        let a = allineate_matrix(t, f, m, fp, mp);
        let fixed_voxel = DVec3::new(7., 12., 9.);
        let expected = m.inverse().transform_point3(
            t.inverse()
                .transform_point3(f.transform_point3(fixed_voxel)),
        );
        let actual = mp
            .inverse()
            .transform_point3(a.transform_point3(fp.transform_point3(fixed_voxel)));
        assert!(actual.distance(expected) < 1e-10);
    }
    #[test]
    #[ignore = "requires AFNI 3dAllineate, 3dWarp and 3dAttribute"]
    fn actual_afni_application_and_aea_pre_matrix_match_cpu_oblique_sampling() {
        use crate::alignment::{
            refinement::tests::{request, stage_original},
            session::{Pose, Role, sample},
        };
        let r = request(false);
        let dir = std::env::temp_dir().join(format!("sumaru-afni-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut fixed = r.fixed;
        let mut moving = r.moving;
        fixed.path = dir.join("fixed.nii");
        moving.path = dir.join("moving.nii");
        stage_original(&fixed, &fixed.path);
        stage_original(&moving, &moving.path);
        let mut s = Session::default();
        s.set_dataset(Role::Fixed, fixed);
        s.set_dataset(Role::Moving, moving);
        s.pose = Pose {
            shift: [0.7, -0.8, 0.3],
            angles: [0.4, -0.5, 0.3],
        };
        let matrix = dir.join("apply.aff12.1D");
        let pre = dir.join("pre.1D");
        save(&s, &matrix, Format::Allineate).unwrap();
        save(&s, &pre, Format::PreMatrix).unwrap();
        let fixed = s.datasets[0].as_ref().unwrap();
        let moving = s.datasets[1].as_ref().unwrap();
        let afni = attribute_tool().unwrap().parent().unwrap().to_path_buf();
        let out = dir.join("epi_al.nii");
        let result = Command::new(afni.join("3dAllineate"))
            .args(["-overwrite", "-source"])
            .arg(&moving.path)
            .arg("-master")
            .arg(&fixed.path)
            .arg("-1Dmatrix_apply")
            .arg(&matrix)
            .args(["-final", "linear", "-prefix"])
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let aligned = crate::volume::Volume::read_frame(&out, 0).unwrap();
        let map = moving.affine.inverse() * s.pose.matrix(s.pivot).inverse() * fixed.affine;
        let mut error = 0.0;
        let mut count = 0;
        for z in 2..fixed.volume.dimensions[2] - 2 {
            for y in 2..fixed.volume.dimensions[1] - 2 {
                for x in 2..fixed.volume.dimensions[0] - 2 {
                    let p = map.transform_point3(DVec3::new(x as f64, y as f64, z as f64));
                    if (0..3).all(|a| p[a] > 1.0 && p[a] < (moving.volume.dimensions[a] - 2) as f64)
                    {
                        let expected = sample(&moving.volume, p).unwrap();
                        let actual = aligned.sample(x, y, z).unwrap();
                        error += (actual - expected).abs() as f64;
                        count += 1;
                    }
                }
            }
        }
        assert!(count > 1000);
        assert!(
            error / (count as f64) < 0.01,
            "direct export error {}",
            error / count as f64
        );
        let out = dir.join("anat_pre.nii");
        let result = Command::new(afni.join("3dWarp"))
            .args(["-overwrite", "-linear", "-matvec_in2out"])
            .arg(&pre)
            .arg("-gridset")
            .arg(&moving.path)
            .arg("-prefix")
            .arg(&out)
            .arg(&fixed.path)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let aligned = crate::volume::Volume::read_frame(&out, 0).unwrap();
        assert_eq!(aligned.dimensions, moving.volume.dimensions);
        let map = fixed.affine.inverse() * s.pose.matrix(s.pivot) * moving.affine;
        let mut error = 0.;
        let mut count = 0;
        for z in 2..moving.volume.dimensions[2] - 2 {
            for y in 2..moving.volume.dimensions[1] - 2 {
                for x in 2..moving.volume.dimensions[0] - 2 {
                    let p = map.transform_point3(DVec3::new(x as f64, y as f64, z as f64));
                    let expected = sample(&fixed.volume, p).unwrap();
                    let actual = aligned.sample(x, y, z).unwrap();
                    error += (actual - expected).abs() as f64;
                    count += 1;
                }
            }
        }
        assert!(
            error / (count as f64) < 0.01,
            "AEA pre-matrix error {}",
            error / count as f64
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
