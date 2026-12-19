//! Screen picking and physical rotation for the manual EPI rotation rings.
use super::{gpu::View, session::Pose};
use glam::{DMat4, DVec3};
const STEPS: usize = 96;
fn basis(axis: usize) -> (DVec3, DVec3, DVec3) {
    match axis {
        0 => (DVec3::Y, DVec3::Z, DVec3::X),
        1 => (DVec3::Z, DVec3::X, DVec3::Y),
        _ => (DVec3::X, DVec3::Y, DVec3::Z),
    }
}
fn screen(view: View, rect: egui::Rect, point: DVec3) -> egui::Pos2 {
    let uv = view.project(point);
    rect.center()
        + egui::vec2(
            uv[0] as f32 * rect.width() * 0.5,
            -uv[1] as f32 * rect.height() * 0.5,
        )
}
pub fn rings(view: View, rect: egui::Rect, center: DVec3) -> [Vec<egui::Pos2>; 3] {
    let radius = view.half_height * 0.32;
    std::array::from_fn(|axis| {
        let (u, v, _) = basis(axis);
        (0..=STEPS)
            .map(|i| {
                let angle = i as f64 * std::f64::consts::TAU / STEPS as f64;
                screen(
                    view,
                    rect,
                    center + radius * (u * angle.cos() + v * angle.sin()),
                )
            })
            .collect()
    })
}
pub fn hit(rings: &[Vec<egui::Pos2>; 3], pointer: egui::Pos2) -> Option<usize> {
    let mut best = (8.0_f32, None);
    for (axis, points) in rings.iter().enumerate() {
        for pair in points.windows(2) {
            let d = pair[1] - pair[0];
            let t = ((pointer - pair[0]).dot(d) / d.length_sq().max(1e-6)).clamp(0., 1.);
            let distance = pointer.distance(pair[0] + t * d);
            if distance < best.0 {
                best = (distance, Some(axis));
            }
        }
    }
    best.1
}
fn angle(
    view: View,
    rect: egui::Rect,
    center: DVec3,
    axis: usize,
    pointer: egui::Pos2,
) -> Option<f64> {
    let (u, v, normal) = basis(axis);
    let denominator = view.forward.dot(normal);
    if denominator.abs() < 0.15 {
        return None;
    } // nearly edge-on: use horizontal drag
    let origin = view.point([
        (pointer.x - rect.center().x) as f64 * 2. / rect.width() as f64,
        -(pointer.y - rect.center().y) as f64 * 2. / rect.height() as f64,
    ]);
    let relative = origin + view.forward * ((center - origin).dot(normal) / denominator) - center;
    (relative.length_squared() > 1e-12).then(|| relative.dot(v).atan2(relative.dot(u)))
}
pub struct RotationDrag {
    pub axis: usize,
    seed: Pose,
    pivot: DVec3,
    center: DVec3,
    previous: egui::Pos2,
    previous_angle: Option<f64>,
    radians: f64,
}
impl RotationDrag {
    pub fn new(
        axis: usize,
        seed: Pose,
        pivot: DVec3,
        view: View,
        rect: egui::Rect,
        pointer: egui::Pos2,
    ) -> Self {
        let center = seed.matrix(pivot).transform_point3(pivot);
        Self {
            axis,
            seed,
            pivot,
            center,
            previous: pointer,
            previous_angle: angle(view, rect, center, axis, pointer),
            radians: 0.,
        }
    }
    pub fn update(
        &mut self,
        view: View,
        rect: egui::Rect,
        pointer: egui::Pos2,
    ) -> anyhow::Result<Pose> {
        let next = angle(view, rect, self.center, self.axis, pointer);
        let delta = match (self.previous_angle, next) {
            (Some(a), Some(b)) => {
                (b - a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
                    - std::f64::consts::PI
            }
            _ => ((pointer.x - self.previous.x) as f64 * 0.35).to_radians(),
        };
        self.radians += delta;
        self.previous = pointer;
        self.previous_angle = next;
        let (_, _, normal) = basis(self.axis);
        let delta = DMat4::from_translation(self.center)
            * DMat4::from_axis_angle(normal, self.radians)
            * DMat4::from_translation(-self.center);
        Pose::from_matrix(delta * self.seed.matrix(self.pivot), self.pivot)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ring_drag_rotates_about_each_world_axis_without_translating_the_epi_center() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400., 400.));
        let pivot = DVec3::new(18., -10., 7.);
        let seed = Pose {
            shift: [2., 3., 4.],
            angles: [11., -7., 17.],
        };
        let center = seed.matrix(pivot).transform_point3(pivot);
        for axis in 0..3 {
            let (u, v, n) = basis(axis);
            let view = View {
                center,
                right: u,
                up: v,
                forward: n,
                half_width: 100.,
                half_height: 100.,
                depth: 200.,
                slice: false,
            };
            let start = screen(view, rect, center + 32. * (u + v).normalize());
            assert_eq!(hit(&rings(view, rect, center), start), Some(axis));
            let end = screen(view, rect, center + 32. * (-u + v).normalize());
            let mut drag = RotationDrag::new(axis, seed, pivot, view, rect, start);
            let pose = drag.update(view, rect, end).unwrap();
            assert!(pose.matrix(pivot).transform_point3(pivot).distance(center) < 1e-9);
            let expected = DMat4::from_translation(center)
                * DMat4::from_axis_angle(n, std::f64::consts::FRAC_PI_2)
                * DMat4::from_translation(-center)
                * seed.matrix(pivot);
            assert!(
                (pose.matrix(pivot) - expected)
                    .to_cols_array()
                    .iter()
                    .all(|v| v.abs() < 1e-9)
            );
        }
    }
}
