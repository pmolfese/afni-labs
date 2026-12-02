use crate::volume::Volume;
use glam::{DMat4, DVec3};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Fixed,
    Moving,
}
impl Role {
    pub fn index(self) -> usize {
        if self == Self::Fixed { 0 } else { 1 }
    }
    pub fn label(self) -> &'static str {
        if self == Self::Fixed {
            "Fixed anatomy"
        } else {
            "Moving EPI"
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub shift: [f64; 3],
    /// Degrees about fixed RAS axes, applied X then Y then Z.
    pub angles: [f64; 3],
}
impl Pose {
    pub fn from_matrix(matrix: DMat4, pivot: DVec3) -> anyhow::Result<Self> {
        anyhow::ensure!(matrix.is_finite(), "Nonfinite refinement matrix");
        let r = glam::DMat3::from_mat4(matrix);
        anyhow::ensure!(
            (r.determinant() - 1.0).abs() < 1e-4
                && (r.transpose() * r - glam::DMat3::IDENTITY)
                    .to_cols_array()
                    .iter()
                    .all(|v| v.abs() < 1e-4),
            "Refinement returned a non-rigid matrix"
        );
        let (z, y, x) = glam::DQuat::from_mat3(&r)
            .normalize()
            .to_euler(glam::EulerRot::ZYX);
        Ok(Self {
            shift: (matrix.transform_point3(pivot) - pivot).to_array(),
            angles: [x.to_degrees(), y.to_degrees(), z.to_degrees()],
        })
    }

    pub fn matrix(self, pivot: DVec3) -> DMat4 {
        DMat4::from_translation(pivot + DVec3::from_array(self.shift))
            * DMat4::from_rotation_z(self.angles[2].to_radians())
            * DMat4::from_rotation_y(self.angles[1].to_radians())
            * DMat4::from_rotation_x(self.angles[0].to_radians())
            * DMat4::from_translation(-pivot)
    }
}

#[derive(Clone)]
pub struct Dataset {
    pub path: PathBuf,
    pub frame: usize,
    pub frame_count: usize,
    pub volume: Arc<Volume>,
    pub affine: DMat4,
    pub range: [f32; 2],
}
impl Dataset {
    pub fn read(path: PathBuf, frame: usize) -> anyhow::Result<Self> {
        let (volume, frame_count) = Volume::read_frame_with_count(&path, frame)?;
        let mut dataset = Self::new(path, frame, volume);
        dataset.frame_count = frame_count;
        Ok(dataset)
    }

    pub fn new(path: PathBuf, frame: usize, volume: Volume) -> Self {
        let affine =
            glam::Mat4::from_cols_array_2d(&volume.space.voxel_to_world.to_matrix()).as_dmat4();
        // Bounded percentile sample, ignoring invalid samples and zero background.
        let stride = (volume.data.len() / 100_000).max(1);
        let mut values: Vec<f32> = volume
            .data
            .iter()
            .step_by(stride)
            .copied()
            .filter(|v| v.is_finite() && *v != 0.0)
            .collect();
        values.sort_unstable_by(f32::total_cmp);
        let range = if values.is_empty() {
            [0.0, 1.0]
        } else {
            let low = values[values.len() / 100];
            let high = values[(values.len() * 99 / 100).min(values.len() - 1)];
            [low.min(0.0), high.max(low + 1.0)]
        };
        Self {
            path,
            frame,
            frame_count: frame + 1,
            volume: Arc::new(volume),
            affine,
            range,
        }
    }
    pub fn center(&self) -> DVec3 {
        self.affine.transform_point3(DVec3::from_array(
            self.volume.dimensions.map(|n| (n as f64 - 1.0) * 0.5),
        ))
    }
    pub fn corners(&self, transform: DMat4) -> [DVec3; 8] {
        std::array::from_fn(|i| {
            let p = DVec3::from_array(std::array::from_fn(|a| {
                if i & (1 << a) == 0 {
                    -0.5
                } else {
                    self.volume.dimensions[a] as f64 - 0.5
                }
            }));
            (transform * self.affine).transform_point3(p)
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Navigate,
    Translate,
    Rotate,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Display {
    Blend,
    Edges,
    Checkerboard,
}
#[derive(Clone, Copy, Debug)]
pub enum Plane {
    Axial,
    Sagittal,
    Coronal,
}
impl Plane {
    pub const ALL: [Self; 3] = [Self::Axial, Self::Sagittal, Self::Coronal];
    pub fn label(self) -> &'static str {
        match self {
            Self::Axial => "Axial",
            Self::Sagittal => "Sagittal",
            Self::Coronal => "Coronal",
        }
    }
    /// Screen right, screen up and scroll normal in RAS: radiological display.
    pub fn axes(self) -> (DVec3, DVec3, DVec3) {
        match self {
            Self::Axial => (-DVec3::X, DVec3::Y, DVec3::Z),
            Self::Sagittal => (-DVec3::Y, DVec3::Z, DVec3::X),
            Self::Coronal => (-DVec3::X, DVec3::Z, DVec3::Y),
        }
    }
    pub fn labels(self) -> [&'static str; 4] {
        match self {
            Self::Axial => ["R", "L", "A", "P"],
            Self::Sagittal => ["A", "P", "S", "I"],
            Self::Coronal => ["R", "L", "S", "I"],
        }
    }
}

pub struct Movement {
    pub center: DVec3,
    pub degrees: f64,
    pub max_corner: f64,
}
pub struct Session {
    pub datasets: [Option<Dataset>; 2],
    pub pose: Pose,
    pub pivot: DVec3,
    pub crosshair: DVec3,
    pub tool: Tool,
    /// Optional fixed RAS axis constraint for translation/rotation.
    pub axis: Option<usize>,
    pub display: Display,
    pub opacity: [f32; 2],
    pub threshold: [f32; 2],
    pub visible: [bool; 2],
    pub blend: f32,
    pub bounds_visible: bool,
    pub status: String,
    pub undo: Vec<Pose>,
    redo: Vec<Pose>,
    pending: Option<Pose>,
    pub revision: u64,
    pub refinement: super::refinement::State,
    pub accepted_refinement: Option<serde_json::Value>,
    pub history: super::history::History,
    pub history_comparison: Option<super::history::Comparison>,
}
impl Default for Session {
    fn default() -> Self {
        Self {
            datasets: [None, None],
            pose: Pose::default(),
            pivot: DVec3::ZERO,
            crosshair: DVec3::ZERO,
            tool: Tool::Navigate,
            axis: None,
            display: Display::Blend,
            opacity: [0.35, 0.7],
            threshold: [0.13, 0.13],
            visible: [true, true],
            blend: 0.5,
            bounds_visible: true,
            status: "Load fixed anatomy and moving EPI to begin.".into(),
            undo: Vec::new(),
            redo: Vec::new(),
            pending: None,
            revision: 0,
            refinement: super::refinement::State::default(),
            accepted_refinement: None,
            history: Default::default(),
            history_comparison: None,
        }
    }
}
impl Session {
    /// Record only current results; evaluation does not replace a visual comparison.
    pub fn receive_refinement(&mut self, result: super::refinement::Outcome) {
        if result.revision != self.revision {
            return;
        }
        self.history.record(&result);
        if result.evaluate_only {
            self.refinement.message =
                "Current alignment evaluated. See Evaluation history for cost changes.".into();
            if self.comparison_after().is_none() {
                self.refinement.outcome = Some(result);
            }
        } else {
            self.refinement.message =
                "Candidate ready. Compare Before (cyan) and After (orange) before accepting."
                    .into();
            self.refinement.outcome = Some(result);
            self.compare_refinement(true);
        }
    }
    pub fn select_history(&mut self, id: u64, before: bool) -> bool {
        let Some(entry) = self.history.entries.iter().find(|e| e.id == id) else {
            return false;
        };
        let selected = if before { entry.seed } else { entry.pose };
        let label = format!(
            "History #{id} · {}",
            if entry.evaluation {
                "evaluated"
            } else if before {
                "before refinement"
            } else {
                "refined result"
            }
        );
        let current = self
            .history_comparison
            .as_ref()
            .map_or_else(|| self.transform(), |c| c.current);
        self.finish_edit();
        self.history_comparison = Some(super::history::Comparison {
            id,
            before,
            label,
            selected,
            current,
            show_current: false,
        });
        self.tool = Tool::Navigate;
        true
    }
    pub fn close_history_comparison(&mut self) {
        self.history_comparison = None;
    }
    pub fn restore_history(&mut self) -> bool {
        if self.refinement.running {
            return false;
        }
        let Some(comparison) = self.history_comparison.take() else {
            return false;
        };
        self.finish_edit();
        self.discard_candidate();
        self.accepted_refinement = None;
        self.change_pose(comparison.selected);
        self.finish_edit();
        self.status = format!(
            "Restored {}. Undo returns to the previous working alignment.",
            comparison.label
        );
        self.refinement.message = self.status.clone();
        true
    }
    pub fn resume_manual_editing(&mut self) {
        self.finish_edit();
        self.close_history_comparison();
        self.refinement.preview = false;
        self.refinement.show_before = false;
        self.tool = Tool::Navigate;
        self.status = "Manual editing of the working alignment. Pending refinement remains available for comparison.".into();
    }
    /// Clicking an active manipulation tool returns to navigation.
    pub fn activate_tool(&mut self, tool: Tool) {
        self.finish_edit();
        self.tool = if self.tool == tool {
            Tool::Navigate
        } else {
            tool
        };
    }
    pub fn transform(&self) -> DMat4 {
        if let Some(comparison) = &self.history_comparison {
            return if comparison.show_current {
                comparison.current
            } else {
                comparison.selected.matrix(self.pivot)
            };
        }
        if let Some(result) = &self.refinement.outcome
            && result.revision == self.revision
        {
            if self.refinement.show_before {
                return result.seed.matrix(self.pivot);
            }
            if self.refinement.preview {
                return result.pose.matrix(self.pivot);
            }
        }
        self.pose.matrix(self.pivot)
    }
    /// A comparison exists only for a current, non-evaluation refinement result.
    pub fn comparison_after(&self) -> Option<bool> {
        let result = self.refinement.outcome.as_ref()?;
        (result.revision == self.revision && !result.evaluate_only).then_some(
            !self.refinement.show_before && (self.refinement.preview || self.refinement.accepted),
        )
    }
    pub fn epi_color(&self) -> [f32; 3] {
        if self.history_comparison.as_ref().map_or_else(
            || self.comparison_after() == Some(false),
            |c| !c.show_current,
        ) {
            [0.18, 0.8, 1.0]
        } else {
            [1.0, 0.65, 0.18]
        }
    }
    pub fn comparing(&self) -> bool {
        self.history_comparison.is_some() || self.refinement.preview || self.refinement.show_before
    }
    pub fn compare_refinement(&mut self, after: bool) {
        if self.comparison_after().is_none() {
            return;
        }
        self.finish_edit();
        self.close_history_comparison();
        self.refinement.show_before = !after;
        self.refinement.preview = after;
        self.tool = Tool::Navigate;
    }
    pub fn movement(&self) -> Option<Movement> {
        let r = self.refinement.outcome.as_ref()?;
        if r.revision != self.revision || r.evaluate_only {
            return None;
        }
        let before = r.seed.matrix(self.pivot);
        let after = r.pose.matrix(self.pivot);
        let delta = after * before.inverse();
        let center = after.transform_point3(self.pivot) - before.transform_point3(self.pivot);
        let rotation = glam::DQuat::from_mat3(&glam::DMat3::from_mat4(delta)).normalize();
        let degrees = (2.0 * rotation.w.abs().clamp(0.0, 1.0).acos()).to_degrees();
        let max_corner = self.datasets[1].as_ref().map_or(center.length(), |d| {
            d.corners(DMat4::IDENTITY)
                .iter()
                .map(|&p| {
                    before
                        .transform_point3(p)
                        .distance(after.transform_point3(p))
                })
                .fold(0.0, f64::max)
        });
        Some(Movement {
            center,
            degrees,
            max_corner,
        })
    }
    pub fn discard_candidate(&mut self) {
        self.close_history_comparison();
        self.refinement.outcome = None;
        self.refinement.preview = false;
        self.refinement.show_before = false;
        self.refinement.accepted = false;
    }
    pub fn accept_candidate(&mut self) -> bool {
        if self.history_comparison.is_some() {
            return false;
        }
        let movement=self.movement().map(|m|serde_json::json!({"center_delta_ras_mm":m.center.to_array(),"center_distance_mm":m.center.length(),"rotation_change_degrees":m.degrees,"maximum_corner_displacement_mm":m.max_corner}));
        let Some(mut result) = self.refinement.outcome.take() else {
            return false;
        };
        self.refinement.preview = false;
        self.refinement.show_before = false;
        if result.revision != self.revision || result.evaluate_only {
            return false;
        }
        self.finish_edit();
        self.change_pose(result.pose);
        self.finish_edit();
        self.accepted_refinement = Some(serde_json::json!({
            "movement_since_seed":movement,"backend":result.settings.backend.label(), "version":result.version,"metric":result.settings.metric.code(),
            "seed_shift_mm":result.seed.shift,"seed_angles_degrees":result.seed.angles,
            "seed_cost":result.seed_cost,"candidate_cost":result.candidate_cost,
            "seed_overlap":result.seed_overlap,"candidate_overlap":result.candidate_overlap,
            "shift_bound_mm":result.settings.shift_mm,"rotation_bound_degrees":result.settings.rotation_deg,
            "signal_cutoff_fraction":result.settings.cutoff,"working_grid_mm":result.settings.resolution_mm,"overlap_warning_fraction":result.settings.min_overlap,
            "overlap_loss_warning_fraction":result.settings.max_overlap_loss
        }));
        result.revision = self.revision;
        self.refinement.outcome = Some(result);
        self.refinement.accepted = true;
        self.refinement.message =
            "Refinement accepted. Before/After remains available; Undo restores the seed.".into();
        true
    }
    pub fn moving_ready(&self) -> bool {
        self.datasets[1].is_some()
    }
    pub fn set_dataset(&mut self, role: Role, dataset: Dataset) {
        self.finish_edit();
        self.discard_candidate();
        self.accepted_refinement = None;
        self.history = Default::default();
        self.datasets[role.index()] = Some(dataset);
        self.pose = Pose::default();
        self.undo.clear();
        self.redo.clear();
        self.pivot = self.datasets[1]
            .as_ref()
            .map_or(DVec3::ZERO, Dataset::center);
        self.crosshair = self.datasets[1]
            .as_ref()
            .or(self.datasets[0].as_ref())
            .map_or(DVec3::ZERO, Dataset::center);
        self.revision += 1;
        self.status = format!(
            "{} loaded. Header placement; manual transform reset.",
            role.label()
        );
    }
    pub fn bounds(&self) -> (DVec3, DVec3) {
        let mut lo = DVec3::splat(f64::INFINITY);
        let mut hi = DVec3::splat(f64::NEG_INFINITY);
        for (i, d) in self.datasets.iter().enumerate() {
            if let Some(d) = d {
                for p in d.corners(if i == 0 {
                    DMat4::IDENTITY
                } else {
                    self.transform()
                }) {
                    lo = lo.min(p);
                    hi = hi.max(p);
                }
            }
        }
        if !lo.is_finite() {
            (DVec3::splat(-100.0), DVec3::splat(100.0))
        } else {
            (lo, hi)
        }
    }
    pub fn begin_edit(&mut self) {
        if self.pending.is_none() {
            self.pending = Some(self.pose);
        }
    }
    pub fn change_pose(&mut self, pose: Pose) {
        if pose
            .shift
            .iter()
            .chain(pose.angles.iter())
            .all(|v| v.is_finite())
            && self.pose != pose
        {
            self.begin_edit();
            self.discard_candidate();
            self.accepted_refinement = None;
            self.pose = pose;
            self.revision += 1;
        }
    }
    pub fn finish_edit(&mut self) {
        if let Some(old) = self.pending.take()
            && old != self.pose
        {
            self.undo.push(old);
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }
    pub fn undo(&mut self) {
        self.finish_edit();
        if let Some(p) = self.undo.pop() {
            self.redo.push(self.pose);
            self.discard_candidate();
            self.accepted_refinement = None;
            self.pose = p;
            self.revision += 1;
        }
    }
    pub fn redo(&mut self) {
        self.finish_edit();
        if let Some(p) = self.redo.pop() {
            self.undo.push(self.pose);
            self.discard_candidate();
            self.accepted_refinement = None;
            self.pose = p;
            self.revision += 1;
        }
    }
    pub fn save_transform(&self, path: &std::path::Path) -> anyhow::Result<()> {
        let t = self.pose.matrix(self.pivot);
        let rows: Vec<Vec<f64>> = (0..4)
            .map(|r| (0..4).map(|c| t.col(c)[r]).collect())
            .collect();
        let inputs:Vec<_>=self.datasets.iter().map(|d|d.as_ref().map(|d|serde_json::json!({"path":d.path,"frame":d.frame,"voxel_to_ras_columns":d.affine.to_cols_array_2d()}))).collect();
        let doc = serde_json::json!({"schema":"sumaru-alignment-transform-v1","coordinate_convention":"RAS millimeters","direction":"moving world to fixed world","matrix_rows":rows,"fixed":inputs[0],"moving":inputs[1],"pivot_ras_mm":self.pivot.to_array(),"rotation_order":"X then Y then Z about original moving center","method":if self.accepted_refinement.is_some() {"cost-function rigid refinement"} else {"manual rigid alignment"},"refinement":self.accepted_refinement});
        std::fs::write(path, serde_json::to_string_pretty(&doc)?)?;
        Ok(())
    }
}

/// Trilinear reference sampler. Half-voxel support, constant edge extension,
/// and invalid corner rejection match the GPU sampler. No zero padding.
pub fn sample(volume: &Volume, p: DVec3) -> Option<f32> {
    let dims = volume.dimensions;
    if !p.is_finite() || (0..3).any(|a| p[a] < -0.5 || p[a] > dims[a] as f64 - 0.5) {
        return None;
    }
    let p = p
        .max(DVec3::ZERO)
        .min(DVec3::from_array(dims.map(|n| n as f64 - 1.0)));
    let base = p.floor();
    let f = p - base;
    let b = base.as_uvec3().to_array();
    let mut value = 0.0;
    for corner in 0..8 {
        let mut q = [0; 3];
        let mut weight = 1.0;
        for a in 0..3 {
            let upper = corner & (1 << a) != 0;
            q[a] = (b[a] as usize + usize::from(upper)).min(dims[a] - 1);
            weight *= if upper { f[a] } else { 1.0 - f[a] };
        }
        if weight == 0.0 {
            continue;
        }
        let v = volume.sample(q[0], q[1], q[2])?;
        if !v.is_finite() {
            return None;
        }
        value += weight * v as f64;
    }
    Some(value as f32)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::surface::{SurfaceTransform, VolumeSpace};
    pub fn ramp() -> Volume {
        Volume {
            dimensions: [3, 3, 3],
            data: (0..27)
                .map(|i| (i % 3 + 10 * (i / 3 % 3) + 100 * (i / 9)) as f32)
                .collect(),
            space: VolumeSpace::new([3, 3, 3], SurfaceTransform::identity()).unwrap(),
            min_value: 0.0,
            max_value: 222.0,
        }
    }
    #[test]
    fn exported_matrix_maps_moving_to_fixed_and_records_the_frame() {
        let mut session = Session::default();
        session.set_dataset(Role::Moving, Dataset::new("moving.nii".into(), 3, ramp()));
        session.pose = Pose {
            shift: [10.0, -3.0, 2.0],
            angles: [7.0, 0.0, 15.0],
        };
        let path = std::env::temp_dir().join(format!(
            "sumaru-transform-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        session.refinement.outcome = Some(candidate(&session));
        session.refinement.preview = true;
        session.save_transform(&path).unwrap();
        let doc: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(doc["direction"], "moving world to fixed world");
        assert_eq!(doc["moving"]["frame"], 3);
        let point = DVec3::new(4.0, 5.0, 6.0);
        let expected = session.pose.matrix(session.pivot).transform_point3(point);
        for row in 0..3 {
            let actual = (0..4)
                .map(|col| {
                    doc["matrix_rows"][row][col].as_f64().unwrap()
                        * if col == 3 { 1.0 } else { point[col] }
                })
                .sum::<f64>();
            assert!((actual - expected[row]).abs() < 1e-10);
        }
    }

    #[test]
    fn sampling_is_trilinear_and_never_zero_pads() {
        let mut v = ramp();
        assert_eq!(sample(&v, DVec3::splat(0.5)), Some(55.5));
        assert_eq!(sample(&v, DVec3::new(-0.6, 1.0, 1.0)), None);
        assert_eq!(sample(&v, DVec3::new(-0.4, 1.0, 1.0)), Some(110.0));
        v.data[0] = f32::NAN;
        assert!(sample(&v, DVec3::splat(0.5)).is_none());
    }
    #[test]
    fn pivot_rotation_and_inverse_preserve_world_meaning() {
        let pivot = DVec3::new(40.0, -20.0, 15.0);
        let pose = Pose {
            shift: [3.0, 4.0, 5.0],
            angles: [0.0, 0.0, 90.0],
        };
        let t = pose.matrix(pivot);
        let p = pivot + DVec3::X * 10.0;
        assert!((t.transform_point3(p) - (pivot + DVec3::new(3.0, 14.0, 5.0))).length() < 1e-10);
        assert!((t.inverse().transform_point3(t.transform_point3(p)) - p).length() < 1e-10);
    }
    #[test]
    fn drag_is_one_undo_and_redo_transaction() {
        let mut s = Session::default();
        for x in 1..20 {
            s.change_pose(Pose {
                shift: [x as f64, 0.0, 0.0],
                ..Default::default()
            });
        }
        s.finish_edit();
        assert_eq!(s.undo.len(), 1);
        s.undo();
        assert_eq!(s.pose, Pose::default());
        s.redo();
        assert_eq!(s.pose.shift[0], 19.0);
    }
    pub(in crate::alignment) fn candidate(s: &Session) -> super::super::refinement::Outcome {
        super::super::refinement::Outcome {
            seed: s.pose,
            pose: Pose {
                shift: [1., 2., 3.],
                angles: [2., -1., 4.],
            },
            revision: s.revision,
            settings: Default::default(),
            seed_cost: 0.8,
            candidate_cost: 0.6,
            seed_overlap: 0.99,
            candidate_overlap: 0.98,
            eligible: 1000,
            elapsed: 1.,
            evaluate_only: false,
            version: "AFNI test".into(),
            log: String::new(),
        }
    }
    #[test]
    fn candidate_preview_accept_reject_and_undo_preserve_seed() {
        let mut s = Session {
            pose: Pose {
                shift: [10., 0., 0.],
                ..Default::default()
            },
            pivot: DVec3::new(30., -12., 20.),
            ..Default::default()
        };
        let seed = s.pose;
        s.refinement.outcome = Some(candidate(&s));
        s.refinement.preview = true;
        let preview = s.transform();
        assert_ne!(preview, seed.matrix(s.pivot));
        assert_eq!(s.pose, seed);
        s.discard_candidate();
        assert_eq!(s.transform(), seed.matrix(s.pivot));
        assert!(s.undo.is_empty());
        s.refinement.outcome = Some(candidate(&s));
        s.refinement.preview = true;
        assert!(s.accept_candidate());
        assert_eq!(s.transform(), preview);
        assert_eq!(s.undo.len(), 1);
        assert!(s.accepted_refinement.is_some());
        assert!(
            s.accepted_refinement.as_ref().unwrap()["movement_since_seed"]["center_distance_mm"]
                .as_f64()
                .unwrap()
                > 0.0
        );
        let accepted = s.pose;
        s.compare_refinement(false);
        assert_eq!(s.transform(), seed.matrix(s.pivot));
        assert_eq!(s.pose, accepted);
        s.compare_refinement(true);
        assert_eq!(s.transform(), preview);
        s.undo();
        assert_eq!(s.pose, seed);
        s.redo();
        assert_eq!(s.transform(), preview);
    }
    #[test]
    fn returning_to_manual_editing_keeps_working_pose_and_pending_refinement() {
        let mut s = Session::default();
        let seed = s.pose;
        let result = candidate(&s);
        let refined = result.pose;
        s.receive_refinement(result);
        assert!(s.comparing());
        s.resume_manual_editing();
        assert!(!s.comparing());
        assert_eq!(s.pose, seed);
        assert_eq!(s.transform(), seed.matrix(s.pivot));
        assert_eq!(s.refinement.outcome.as_ref().unwrap().pose, refined);
        assert!(s.undo.is_empty());
        s.activate_tool(Tool::Rotate);
        assert_eq!(s.tool, Tool::Rotate);
        s.compare_refinement(true);
        assert_eq!(s.transform(), refined.matrix(s.pivot));
    }
    #[test]
    fn history_survives_manual_edits_and_evaluation_preserves_comparison() {
        let mut s = Session::default();
        let mut evaluation = candidate(&s);
        evaluation.evaluate_only = true;
        evaluation.pose = s.pose;
        s.receive_refinement(evaluation);
        assert_eq!(s.history.entries.len(), 1);
        s.change_pose(Pose {
            shift: [2., 0., 0.],
            ..Default::default()
        });
        s.finish_edit();
        s.undo();
        assert_eq!(s.history.entries.len(), 1);
        s.receive_refinement(candidate(&s));
        let after = s.transform();
        s.compare_refinement(false);
        let before = s.transform();
        let mut evaluation = candidate(&s);
        evaluation.evaluate_only = true;
        evaluation.seed = s.pose;
        evaluation.pose = s.pose;
        s.receive_refinement(evaluation);
        assert_eq!(s.transform(), before);
        assert_eq!(s.comparison_after(), Some(false));
        s.compare_refinement(true);
        assert_eq!(s.transform(), after);
        assert!(s.accept_candidate());
        assert_eq!(s.history.entries.len(), 3);
        let mut stale = candidate(&s);
        stale.revision = s.revision + 1;
        s.receive_refinement(stale);
        assert_eq!(s.history.entries.len(), 3);
        s.set_dataset(Role::Moving, Dataset::new("new.nii".into(), 0, ramp()));
        assert!(s.history.entries.is_empty());
    }

    #[test]
    fn history_comparison_freezes_current_preview_and_does_not_change_exports() {
        let mut s = Session::default();
        s.pose.shift = [7., 0., 0.];
        s.receive_refinement(candidate(&s));
        let current = s.transform();
        let working = s.pose;
        assert!(s.select_history(1, true));
        assert_eq!(s.transform(), working.matrix(s.pivot));
        assert_eq!(s.epi_color(), [0.18, 0.8, 1.]);
        assert!(s.comparing());
        s.history_comparison.as_mut().unwrap().show_current = true;
        assert_eq!(s.transform(), current);
        assert_eq!(s.epi_color(), [1., 0.65, 0.18]);
        s.history_comparison.as_mut().unwrap().show_current = false;
        let mut r = candidate(&s);
        r.evaluate_only = true;
        r.pose.shift = [11., 2., 0.];
        s.receive_refinement(r);
        assert!(s.select_history(2, false));
        assert_eq!(s.history_comparison.as_ref().unwrap().current, current);
        assert_eq!(s.pose, working);
        assert!(s.undo.is_empty());
        let path =
            std::env::temp_dir().join(format!("sumaru-history-export-{}.json", std::process::id()));
        s.save_transform(&path).unwrap();
        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(json["matrix_rows"][0][3], 7.);
        std::fs::remove_file(path).unwrap();
        assert!(
            !s.accept_candidate(),
            "history preview must not accept another refinement"
        );
        s.close_history_comparison();
        assert_eq!(s.transform(), current);
        assert!(
            s.refinement
                .outcome
                .as_ref()
                .is_some_and(|r| !r.evaluate_only)
        );
    }
    #[test]
    fn history_restore_is_one_undo_step_and_input_changes_clear_comparison() {
        let mut s = Session::default();
        let mut r = candidate(&s);
        r.evaluate_only = true;
        r.pose.shift = [3., 0., 0.];
        s.receive_refinement(r);
        s.change_pose(Pose {
            shift: [12., 0., 0.],
            ..Default::default()
        });
        s.finish_edit();
        let previous = s.pose;
        let undo_len = s.undo.len();
        assert!(s.select_history(1, false));
        s.refinement.running = true;
        assert!(!s.restore_history());
        s.refinement.running = false;
        assert!(s.restore_history());
        assert_eq!(s.pose.shift, [3., 0., 0.]);
        assert_eq!(s.undo.len(), undo_len + 1);
        assert!(s.history_comparison.is_none());
        assert_eq!(s.history.entries.len(), 1);
        s.undo();
        assert_eq!(s.pose, previous);
        s.redo();
        assert_eq!(s.pose.shift, [3., 0., 0.]);
        assert!(s.select_history(1, false));
        s.set_dataset(Role::Moving, Dataset::new("new-input".into(), 0, ramp()));
        assert!(s.history_comparison.is_none());
        assert!(s.history.entries.is_empty());
        assert!(!s.select_history(1, false));
    }

    #[test]
    fn stale_or_evaluation_results_cannot_be_accepted() {
        let mut s = Session::default();
        s.refinement.outcome = Some(candidate(&s));
        s.refinement.preview = true;
        s.revision += 1;
        assert_eq!(s.transform(), DMat4::IDENTITY);
        assert!(!s.accept_candidate());
        let mut outcome = candidate(&s);
        outcome.evaluate_only = true;
        s.refinement.outcome = Some(outcome);
        assert!(!s.accept_candidate());
        assert_eq!(s.pose, Pose::default());
        s.refinement.outcome = Some(candidate(&s));
        s.change_pose(Pose {
            shift: [1., 0., 0.],
            ..Default::default()
        });
        assert!(s.refinement.outcome.is_none());
    }
    #[test]
    fn movement_reports_physical_delta_not_total_pose_or_euler_difference() {
        let mut s = Session {
            pivot: DVec3::new(30., -20., 10.),
            ..Default::default()
        };
        s.pose = Pose {
            shift: [10., -5., 2.],
            angles: [0., 0., 20.],
        };
        let mut r = candidate(&s);
        r.pose = Pose {
            shift: [13., -1., 2.],
            angles: [0., 0., 30.],
        };
        s.refinement.outcome = Some(r);
        let m = s.movement().unwrap();
        assert!(m.center.distance(DVec3::new(3., 4., 0.)) < 1e-10);
        assert!((m.degrees - 10.).abs() < 1e-10);
    }
    #[test]
    fn rigid_matrix_conversion_preserves_nonzero_pivot() {
        let pivot = DVec3::new(51., -33., 19.);
        for angles in [[4., -7., 10.], [15., 90., -5.], [-25., -89., 130.]] {
            let p = Pose {
                shift: [2., -4., 3.],
                angles,
            };
            let m = p.matrix(pivot);
            let recovered = Pose::from_matrix(m, pivot).unwrap().matrix(pivot);
            assert!(
                (m - recovered)
                    .to_cols_array()
                    .iter()
                    .all(|v| v.abs() < 1e-8)
            );
        }
        assert!(Pose::from_matrix(DMat4::from_scale(DVec3::splat(2.)), pivot).is_err());
    }
    #[test]
    fn radiological_planes_are_consistent() {
        for p in Plane::ALL {
            let (r, u, n) = p.axes();
            assert_eq!(r.dot(u), 0.0);
            assert_eq!(r.dot(n), 0.0);
            assert_eq!(u.dot(n), 0.0);
        }
        assert_eq!(Plane::Axial.axes().0, -DVec3::X);
    }
}
