//! Sumaru-owned views inspired by AFNI/afniru, resliced in fixed RAS world space.
use super::{
    app::Navigation,
    gizmo,
    gpu::View,
    refinement::{self, Backend, Metric},
    session::{Display, Plane, Pose, Role, Session, Tool},
};
use glam::DVec3;
use std::path::PathBuf;

pub(super) enum Action {
    Open(Role),
    Reload(Role),
    DropAs(Role),
    DismissDrop,
    Save,
    ExportAfni(super::export::Format),
    Refine,
    Evaluate,
    CancelRefinement,
}
const AMBER: egui::Color32 = egui::Color32::from_rgb(240, 177, 77);
fn tool_buttons(ui: &mut egui::Ui, s: &mut Session) -> bool {
    let mut changed = false;
    for (tool, label) in [
        (Tool::Navigate, "Navigate"),
        (Tool::Translate, "Translate EPI"),
        (Tool::Rotate, "Rotate EPI"),
    ] {
        if ui.selectable_label(s.tool == tool, label).clicked() {
            s.activate_tool(tool);
            changed = true;
        }
    }
    changed
}
fn image_response(ui: &mut egui::Ui, id: egui::TextureId, size: egui::Vec2) -> egui::Response {
    ui.add(egui::Image::new((id, size)).sense(egui::Sense::click_and_drag()))
}
fn screen_point(rect: egui::Rect, uv: [f64; 2]) -> egui::Pos2 {
    egui::pos2(
        rect.center().x + uv[0] as f32 * rect.width() * 0.5,
        rect.center().y - uv[1] as f32 * rect.height() * 0.5,
    )
}
fn image_uv(rect: egui::Rect, p: egui::Pos2) -> [f64; 2] {
    [
        ((p.x - rect.center().x) * 2.0 / rect.width()) as f64,
        ((rect.center().y - p.y) * 2.0 / rect.height()) as f64,
    ]
}
fn draw_comparison(ui: &mut egui::Ui, s: &mut Session, changed: &mut bool) {
    // A focused button also wants keyboard input; only text entry should block B.
    let toggle = !ui.ctx().text_edit_focused()
        && ui.input(|i| {
            i.key_pressed(egui::Key::B)
                && !i.modifiers.command
                && !i.modifiers.ctrl
                && !i.modifiers.alt
        });
    if s.history_comparison.is_some() {
        let mut close = false;
        let mut restore = false;
        let running = s.refinement.running;
        let comparison = s.history_comparison.as_mut().unwrap();
        if toggle {
            comparison.show_current = !comparison.show_current;
            *changed = true;
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("Compare history");
            for (current, label, color) in [
                (false, comparison.label.as_str(), egui::Color32::from_rgb(46, 204, 255)),
                (true, "Current snapshot", AMBER),
            ] {
                if ui.selectable_label(comparison.show_current == current, egui::RichText::new(label).color(color)).clicked() {
                    comparison.show_current = current; *changed = true;
                }
            }
            ui.label(if comparison.show_current { "CURRENT · orange EPI" } else { "HISTORY · cyan EPI" });
            ui.small("B: toggle");
            restore = ui.add_enabled(!running, egui::Button::new("Restore selected history"))
                .on_hover_text("Use the selected historical pose as the working alignment (one undo step). Previewing alone never changes exports.").clicked();
            close = ui.button("Close history comparison").clicked();
            ui.small("Current is the view captured when browsing began; export uses the working alignment until you restore.");
        });
        if restore {
            *changed |= s.restore_history();
        }
        if close {
            s.close_history_comparison();
            *changed = true;
        }
        if s.refinement.job.status != super::job::Status::Idle
            && ui.button("Progress / output").clicked()
        {
            s.refinement.job.open = true;
            *changed = true;
        }
        return;
    }
    if let Some(after) = s.comparison_after()
        && toggle
    {
        s.compare_refinement(!after);
        *changed = true;
    }
    ui.horizontal_wrapped(|ui| {
        ui.strong("Compare refinement");
        let state = s.comparison_after();
        ui.add_enabled_ui(state.is_some(), |ui| {
            for (after, label, color) in [
                (
                    false,
                    "Before · seed",
                    egui::Color32::from_rgb(46, 204, 255),
                ),
                (true, "After · refined", AMBER),
            ] {
                if ui
                    .selectable_label(
                        state == Some(after),
                        egui::RichText::new(label).color(color),
                    )
                    .clicked()
                {
                    s.compare_refinement(after);
                    *changed = true;
                }
            }
        });
        if let Some(after) = s.comparison_after() {
            let rgb = s.epi_color().map(|v| (v * 255.0).round() as u8);
            ui.colored_label(
                egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                if after {
                    "AFTER · orange EPI"
                } else {
                    "BEFORE · cyan EPI"
                },
            );
            ui.small("B: toggle · export uses the accepted transform");
        } else {
            use super::job::Status;
            match s.refinement.job.status {
                Status::Failed => { ui.colored_label(egui::Color32::LIGHT_RED, "Last job failed. Open Progress / output for the error."); }
                Status::Cancelled | Status::Invalidated => { ui.label("Last job cancelled or invalidated; no new result."); }
                Status::Running => { ui.label("Job running; see Progress / output."); }
                _ => { ui.small("Run Refine alignment to compare. Evaluation records scores in Evaluation history."); }
            }
        }
        if s.refinement.job.status != super::job::Status::Idle && ui.button("Progress / output").clicked() {
            s.refinement.job.open = true;
            *changed = true;
        }
    });
}

/// Target/view order follows the on-screen quadrants: coronal, sagittal,
/// axial, 3D. Each target has its own uniforms and cached image.
pub(super) fn draw_workspace_ui(
    ui: &mut egui::Ui,
    s: &mut Session,
    n: &mut Navigation,
    ids: &[egui::TextureId],
    views: &mut Vec<View>,
    changed: &mut bool,
) {
    draw_comparison(ui, s, changed);
    let (area, _) = ui.allocate_exact_size(
        ui.available_size().max(egui::vec2(1.0, 1.0)),
        egui::Sense::hover(),
    );
    let gap = 6.0;
    let cell = egui::vec2(
        ((area.width() - gap) * 0.5).max(1.0),
        ((area.height() - gap) * 0.5).max(1.0),
    );
    for slot in 0..4 {
        let origin = area.min
            + egui::vec2(
                (slot % 2) as f32 * (cell.x + gap),
                (slot / 2) as f32 * (cell.y + gap),
            );
        let rect = egui::Rect::from_min_size(origin, cell);
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt(("alignment_quad", slot))
                .max_rect(rect),
            |ui| {
                ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                if slot == 3 {
                    draw_volume_view(ui, s, n, ids[slot], views, changed);
                } else {
                    draw_slice_view(ui, s, n, [2, 1, 0][slot], ids[slot], views, changed);
                }
            },
        );
    }
}

fn draw_volume_view(
    ui: &mut egui::Ui,
    s: &mut Session,
    n: &mut Navigation,
    id: egui::TextureId,
    views: &mut Vec<View>,
    changed: &mut bool,
) -> egui::Rect {
    ui.strong("3D volumes");
    let size = egui::vec2(
        ui.available_width().max(1.0),
        (ui.available_height() - 20.0).max(16.0),
    );
    let response = image_response(ui, id, size);
    let mut view = n.volume_view(s, (size.x / size.y) as f64);
    if s.tool != Tool::Rotate || s.comparing() {
        n.rotation_drag = None;
    }
    if response.drag_started_by(egui::PointerButton::Primary) {
        s.begin_edit();
        if s.tool == Tool::Rotate
            && s.moving_ready()
            && !s.comparing()
            && let Some(pointer) = ui.input(|i| i.pointer.press_origin())
            && let Some(axis) = gizmo::hit(
                &gizmo::rings(view, response.rect, s.transform().transform_point3(s.pivot)),
                pointer,
            )
        {
            // A picked ring selects an axis only for this gesture. Changing the
            // shared constraint here would silently lock later slice translations.
            n.rotation_drag = Some(gizmo::RotationDrag::new(
                axis,
                s.pose,
                s.pivot,
                view,
                response.rect,
                pointer,
            ));
        }
    }
    if response.dragged() {
        let delta = response.drag_delta();
        if s.tool == Tool::Navigate || response.dragged_by(egui::PointerButton::Secondary) {
            n.yaw -= delta.x as f64 * 0.008;
            n.pitch = (n.pitch + delta.y as f64 * 0.008).clamp(-1.5, 1.5);
        } else if s.moving_ready() && !s.comparing() {
            let mut pose = s.pose;
            if s.tool == Tool::Translate {
                translate_in_view(s, view, delta, size);
                pose = s.pose;
            } else if let Some(drag) = &mut n.rotation_drag {
                if let Some(pointer) = response.interact_pointer_pos() {
                    if let Ok(rotated) = drag.update(view, response.rect, pointer) {
                        pose = rotated;
                    }
                }
            } else {
                let a = s.axis.unwrap_or(2);
                pose.angles[a] += delta.x as f64 * 0.35;
            }
            s.change_pose(pose);
        }
        *changed = true;
    }
    if response.drag_stopped() {
        s.finish_edit();
        n.rotation_drag = None;
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            n.zoom = (n.zoom * (scroll as f64 * 0.005).exp()).clamp(0.1, 20.0);
            *changed = true;
        }
    }
    view = n.volume_view(s, (size.x / size.y) as f64);
    views.push(view);
    let painter = ui.painter_at(response.rect);
    if s.datasets.iter().all(Option::is_none) {
        painter.text(
            response.rect.center(),
            egui::Align2::CENTER_CENTER,
            "Drop anatomy, then EPI here\nor open them from the controller",
            egui::FontId::proportional(18.0),
            egui::Color32::LIGHT_GRAY,
        );
    }
    if s.bounds_visible
        && let Some(d) = &s.datasets[1]
    {
        let corners = d.corners(s.transform());
        for i in 0..8 {
            for axis in 0..3 {
                let j = i ^ (1 << axis);
                if i < j {
                    painter.line_segment(
                        [
                            screen_point(response.rect, view.project(corners[i])),
                            screen_point(response.rect, view.project(corners[j])),
                        ],
                        egui::Stroke::new(1.0, AMBER),
                    );
                }
            }
        }
    }
    if s.moving_ready() && s.tool == Tool::Translate && !s.comparing() {
        let pivot = s.transform().transform_point3(s.pivot);
        let start = screen_point(response.rect, view.project(pivot));
        for (a, color) in [
            egui::Color32::LIGHT_RED,
            egui::Color32::LIGHT_GREEN,
            egui::Color32::LIGHT_BLUE,
        ]
        .into_iter()
        .enumerate()
        {
            let mut axis = DVec3::ZERO;
            axis[a] = view.half_height * 0.18;
            let end = screen_point(response.rect, view.project(pivot + axis));
            painter.arrow(
                start,
                end - start,
                egui::Stroke::new(if s.axis == Some(a) { 3.0 } else { 1.5 }, color),
            );
            painter.text(
                end,
                egui::Align2::CENTER_BOTTOM,
                ["R", "A", "S"][a],
                egui::FontId::proportional(12.0),
                color,
            );
        }
    }
    if s.moving_ready() && s.tool == Tool::Rotate && !s.comparing() {
        let rings = gizmo::rings(view, response.rect, s.transform().transform_point3(s.pivot));
        let hovered = if response.hovered() {
            response.hover_pos().and_then(|p| gizmo::hit(&rings, p))
        } else {
            None
        };
        if hovered.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        if n.rotation_drag.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        for (axis, points) in rings.into_iter().enumerate() {
            let color = [
                egui::Color32::LIGHT_RED,
                egui::Color32::LIGHT_GREEN,
                egui::Color32::LIGHT_BLUE,
            ][axis];
            let active_axis = n.rotation_drag.as_ref().map(|drag| drag.axis);
            let selected = hovered == Some(axis) || active_axis.or(s.axis) == Some(axis);
            painter.add(egui::Shape::line(
                points.clone(),
                egui::Stroke::new(if selected { 3.0 } else { 1.8 }, color),
            ));
            for i in [12, 36, 60, 84] {
                painter.circle_filled(points[i], if selected { 5.0 } else { 4.0 }, color);
            }
            painter.text(
                points[12] + egui::vec2(8., -8.),
                egui::Align2::LEFT_BOTTOM,
                ["R", "A", "S"][axis],
                egui::FontId::proportional(13.),
                color,
            );
        }
    }
    ui.small(match s.tool {
        Tool::Navigate => "Drag: orbit camera · wheel: zoom · choose Translate/Rotate to move EPI",
        Tool::Translate => {
            "Drag: move EPI in the view plane · select R/A/S in controller to constrain"
        }
        Tool::Rotate => {
            "Drag an R/A/S ring to rotate · edge-on rings or background: drag horizontally"
        }
    });
    response.rect
}
fn draw_slice_view(
    ui: &mut egui::Ui,
    s: &mut Session,
    n: &mut Navigation,
    index: usize,
    id: egui::TextureId,
    views: &mut Vec<View>,
    changed: &mut bool,
) {
    ui.label(Plane::ALL[index].label());
    let size = egui::vec2(
        ui.available_width().max(1.0),
        (ui.available_height() - 20.0).max(16.0),
    );
    let response = image_response(ui, id, size);
    let mut view = n.slice_view(s, index, (size.x / size.y) as f64);
    let modifiers = ui.input(|i| i.modifiers);
    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            if modifiers.command || modifiers.ctrl {
                n.slice_zoom[index] =
                    (n.slice_zoom[index] * (scroll as f64 * 0.008).exp()).clamp(0.2, 20.0);
            } else {
                s.crosshair += view.forward * (scroll as f64 * 0.08);
            }
            *changed = true;
        }
    }
    if response.dragged_by(egui::PointerButton::Middle)
        || response.dragged_by(egui::PointerButton::Secondary)
    {
        let d = response.drag_delta();
        n.slice_pan[index] -= view.right * (d.x as f64 * 2.0 * view.half_width / size.x as f64)
            - view.up * (d.y as f64 * 2.0 * view.half_height / size.y as f64);
        *changed = true;
    } else if s.tool == Tool::Translate {
        if response.drag_started_by(egui::PointerButton::Primary) {
            s.begin_edit();
        }
        if response.dragged_by(egui::PointerButton::Primary) && s.moving_ready() && !s.comparing() {
            let delta = response.drag_delta();
            translate_in_view(s, view, delta, size);
            *changed = true;
        }
    } else if s.tool == Tool::Navigate
        && (response.clicked() || response.dragged_by(egui::PointerButton::Primary))
        && let Some(p) = response.interact_pointer_pos()
    {
        s.crosshair = view.point(image_uv(response.rect, p));
        *changed = true;
    }
    if response.drag_stopped() {
        s.finish_edit();
    }
    view = n.slice_view(s, index, (size.x / size.y) as f64);
    views.push(view);
    let painter = ui.painter_at(response.rect);
    let cross = screen_point(response.rect, view.project(s.crosshair));
    let stroke = egui::Stroke::new(
        0.7,
        egui::Color32::from_rgba_unmultiplied(130, 205, 225, 170),
    );
    painter.line_segment(
        [
            egui::pos2(cross.x, response.rect.top()),
            egui::pos2(cross.x, response.rect.bottom()),
        ],
        stroke,
    );
    painter.line_segment(
        [
            egui::pos2(response.rect.left(), cross.y),
            egui::pos2(response.rect.right(), cross.y),
        ],
        stroke,
    );
    let r = response.rect.shrink(9.0);
    for (text, pos, anchor) in [
        (
            Plane::ALL[index].labels()[0],
            r.left_center(),
            egui::Align2::LEFT_CENTER,
        ),
        (
            Plane::ALL[index].labels()[1],
            r.right_center(),
            egui::Align2::RIGHT_CENTER,
        ),
        (
            Plane::ALL[index].labels()[2],
            r.center_top(),
            egui::Align2::CENTER_TOP,
        ),
        (
            Plane::ALL[index].labels()[3],
            r.center_bottom(),
            egui::Align2::CENTER_BOTTOM,
        ),
    ] {
        painter.text(
            pos,
            anchor,
            text,
            egui::FontId::proportional(13.0),
            egui::Color32::WHITE,
        );
    }
    ui.small(match s.tool {
        Tool::Translate => "Drag: translate EPI in this plane · right drag: pan",
        Tool::Rotate => "Rotate EPI in the 3D view · right drag: pan",
        Tool::Navigate => "Drag: crosshair · wheel: slice · Ctrl/Cmd+wheel: zoom",
    });
}

fn translate_in_view(s: &mut Session, view: View, delta: egui::Vec2, size: egui::Vec2) {
    let mut d = view.right * (delta.x as f64 * 2.0 * view.half_width / size.x as f64)
        - view.up * (delta.y as f64 * 2.0 * view.half_height / size.y as f64);
    if let Some(a) = s.axis {
        let mut axis = DVec3::ZERO;
        axis[a] = 1.0;
        d = axis * d.dot(axis);
    }
    let mut pose = s.pose;
    pose.shift = (DVec3::from_array(pose.shift) + d).to_array();
    s.change_pose(pose);
}

#[derive(Default)]
pub(super) struct Controls {
    pub frames: [usize; 2],
    pub loading: [bool; 2],
    pub pending_drop: Option<PathBuf>,
}

fn draw_view_controls(ui: &mut egui::Ui, s: &mut Session, n: &mut Navigation, changed: &mut bool) {
    ui.horizontal_wrapped(|ui| {
        if ui.button("Fit views").clicked() {
            n.fit(s);
            *changed = true;
        }
        if ui.button("Reset slice zoom/pan").clicked() {
            n.slice_zoom = [1.0; 3];
            n.slice_pan = [DVec3::ZERO; 3];
            *changed = true;
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Slices");
        for (mode, label) in [
            (Display::Blend, "Transparency"),
            (Display::Edges, "Edges"),
            (Display::Checkerboard, "Checkerboard"),
        ] {
            *changed |= ui.selectable_value(&mut s.display, mode, label).changed();
        }
    });
    *changed |= ui
        .add_enabled(
            s.display == Display::Blend,
            egui::Slider::new(&mut s.blend, 0.0..=1.0).text("EPI opacity"),
        )
        .changed();
    ui.label("Crosshair RAS (mm)");
    ui.horizontal_wrapped(|ui| {
        for a in 0..3 {
            *changed |= ui
                .add(
                    egui::DragValue::new(&mut s.crosshair[a])
                        .speed(0.5)
                        .prefix(["R ", "A ", "S "][a]),
                )
                .changed();
        }
        if ui.button("Center EPI").clicked() {
            s.crosshair = s.transform().transform_point3(s.pivot);
            *changed = true;
        }
    });
    ui.separator();
}

pub(super) fn draw_controller(
    ui: &mut egui::Ui,
    s: &mut Session,
    n: &mut Navigation,
    controls: &mut Controls,
    actions: &mut Vec<Action>,
    changed: &mut bool,
) {
    let Controls {
        frames,
        loading,
        pending_drop,
    } = controls;
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.heading("Alignment");
            ui.label("Manual rigid alignment");
            ui.separator();
            if let Some(path) = pending_drop {
                ui.label(format!("Dropped: {}", path.display()));
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Use as fixed").clicked() {
                        actions.push(Action::DropAs(Role::Fixed));
                    }
                    if ui.button("Use as moving").clicked() {
                        actions.push(Action::DropAs(Role::Moving));
                    }
                    if ui.button("Cancel").clicked() {
                        actions.push(Action::DismissDrop);
                    }
                });
                ui.separator();
            }
            egui::CollapsingHeader::new("Volumes")
                .default_open(true)
                .show(ui, |ui| {
                    for role in [Role::Fixed, Role::Moving] {
                        let i = role.index();
                        ui.label(role.label());
                        if let Some(d) = &s.datasets[i] {
                            ui.label(d.path.file_name().unwrap_or_default().to_string_lossy());
                            ui.small(format!(
                                "{} × {} × {}",
                                d.volume.dimensions[0],
                                d.volume.dimensions[1],
                                d.volume.dimensions[2]
                            ));
                            if d.frame_count > 1 {
                                ui.small(format!(
                                    "Loaded frame {} · {} frames (zero-based)",
                                    d.frame, d.frame_count
                                ));
                            }
                        } else {
                            ui.weak("No volume loaded");
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Open…").clicked() {
                                actions.push(Action::Open(role));
                            }
                            if let Some(d) = &s.datasets[i]
                                && d.frame_count > 1
                            {
                                ui.add_enabled_ui(!loading[i], |ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut frames[i])
                                            .range(0..=d.frame_count - 1)
                                            .prefix("Frame "),
                                    );
                                    if ui.button("Load frame").clicked() {
                                        actions.push(Action::Reload(role));
                                    }
                                });
                            }
                            if loading[i] {
                                ui.spinner();
                            }
                        });
                    }
                });
            ui.separator();
            egui::CollapsingHeader::new("Manual transform · 6 DOF")
                .default_open(true)
                .show(ui, |ui| {
                    if s.comparing() {
                        ui.small("Comparison preview is active. Return to manual editing to use Translate/Rotate on the working alignment, or accept/restore the preview first.");
                        if ui.button("Return to manual editing").clicked() {
                            s.resume_manual_editing();
                            n.rotation_drag = None;
                            *changed = true;
                        }
                    }
                    ui.add_enabled_ui(s.moving_ready() && !s.comparing(), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            *changed |= tool_buttons(ui, s);
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Constraint");
                            *changed |= ui
                                .selectable_value(&mut s.axis, None, "View / S rotation")
                                .changed();
                            for a in 0..3 {
                                *changed |= ui
                                    .selectable_value(&mut s.axis, Some(a), ["R", "A", "S"][a])
                                    .changed();
                            }
                        });
                        let mut pose = s.pose;
                        egui::Grid::new("alignment_pose")
                            .num_columns(3)
                            .show(ui, |ui| {
                                ui.label("Axis");
                                ui.label("Shift (mm)");
                                ui.label("Rotation (°)");
                                ui.end_row();
                                for a in 0..3 {
                                    ui.label(["R / L", "A / P", "S / I"][a]);
                                    ui.add(
                                        egui::DragValue::new(&mut pose.shift[a])
                                            .speed(0.1)
                                            .max_decimals(2),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut pose.angles[a])
                                            .speed(0.1)
                                            .max_decimals(2),
                                    );
                                    ui.end_row();
                                }
                            });
                        if pose != s.pose {
                            s.change_pose(pose);
                            if !ui.input(|i| i.pointer.any_down()) {
                                s.finish_edit();
                            }
                            *changed = true;
                        }
                        ui.small("Pivot: original EPI center · rotations X → Y → Z");
                        ui.horizontal(|ui| {
                            if ui.button("Undo").clicked() {
                                s.undo();
                                *changed = true;
                            }
                            if ui.button("Redo").clicked() {
                                s.redo();
                                *changed = true;
                            }
                            if ui.button("Reset").clicked() {
                                s.finish_edit();
                                s.change_pose(Pose::default());
                                s.finish_edit();
                                *changed = true;
                            }
                        });
                    });
                });
            ui.separator();
            egui::CollapsingHeader::new("Views")
                .default_open(true)
                .show(ui, |ui| {
                    draw_view_controls(ui, s, n, changed);
                });
            egui::CollapsingHeader::new("Appearance")
                .default_open(false)
                .show(ui, |ui| {
                    for i in 0..2 {
                        *changed |= ui
                            .checkbox(
                                &mut s.visible[i],
                                if i == 0 { "Show anatomy" } else { "Show EPI" },
                            )
                            .changed();
                        *changed |= ui
                            .add(egui::Slider::new(&mut s.opacity[i], 0.0..=1.0).text("3D opacity"))
                            .changed();
                        *changed |= ui
                            .add(
                                egui::Slider::new(&mut s.threshold[i], 0.0..=0.95)
                                    .text("3D background cutoff"),
                            )
                            .changed();
                        if let Some(d) = &mut s.datasets[i] {
                            ui.horizontal(|ui| {
                                ui.label("Intensity");
                                *changed |= ui
                                    .add(
                                        egui::DragValue::new(&mut d.range[0])
                                            .speed(1.0)
                                            .prefix("Low "),
                                    )
                                    .changed();
                                *changed |= ui
                                    .add(
                                        egui::DragValue::new(&mut d.range[1])
                                            .speed(1.0)
                                            .prefix("High "),
                                    )
                                    .changed();
                            });
                            if d.range[1] <= d.range[0] {
                                d.range[1] = d.range[0] + 1.0;
                            }
                        }
                    }
                    *changed |= ui
                        .checkbox(&mut s.bounds_visible, "Show moving bounds / axes")
                        .changed();
                    ui.small(
                        "3D preview: up to 256 voxels/axis. Slices sample original resolution.",
                    );
                });
            ui.separator();
            egui::CollapsingHeader::new("Refinement")
                .default_open(true)
                .show(ui, |ui| {
                    draw_refinement(ui, s, loading, actions, changed);
                });
            ui.separator();
            egui::CollapsingHeader::new("Evaluation history")
                .default_open(true)
                .show(ui, |ui| draw_history(ui, s, changed));
            ui.separator();
            egui::CollapsingHeader::new("Export").default_open(true).show(ui,|ui| {
            if ui
                .add_enabled(
                    s.datasets.iter().all(Option::is_some),
                    egui::Button::new("Save JSON transform…"),
                )
                .clicked()
            {
                actions.push(Action::Save);
            }
                ui.add_enabled_ui(s.datasets.iter().all(Option::is_some),|ui| {
                    if ui.button("Export AFNI .aff12.1D…").clicked() { actions.push(Action::ExportAfni(super::export::Format::Allineate)); }
                    if ui.button("Export AEA pre-matrix .1D…").clicked() { actions.push(Action::ExportAfni(super::export::Format::PreMatrix)); }
                });
                ui.small("Exports the accepted transform, including native oblique geometry. AFNI: apply EPI to anatomy. AEA pre-matrix: initialize anatomy to EPI.");
            });
            ui.separator();
            ui.label(&s.status);
        });
}

pub(super) fn draw_job_window(ctx: &egui::Context, s: &mut Session, actions: &mut Vec<Action>) {
    let job = &mut s.refinement.job;
    if !job.open {
        return;
    }
    let mut open = true;
    egui::Window::new("Alignment progress / output")
        .id(egui::Id::new("alignment_job_window"))
        .fade_in(false)
        .default_pos(egui::pos2(360.0, 80.0))
        .open(&mut open).collapsible(false).resizable(true)
        .default_width(700.0).default_height(500.0)
        .show(ctx, |ui| {
            ui.strong(&job.title);
            ui.horizontal(|ui| {
                if s.refinement.running { ui.spinner(); ctx.request_repaint_after(std::time::Duration::from_millis(100)); }
                let color = if job.status == super::job::Status::Failed { egui::Color32::LIGHT_RED } else { ui.visuals().text_color() };
                ui.colored_label(color, format!("{} · {:.1}s", job.label(), job.seconds()));
                if s.refinement.running && ui.button("Cancel job").clicked() { actions.push(Action::CancelRefinement); }
                if ui.button("Copy output").clicked() { ctx.copy_text(job.console.clone()); }
            });
            ui.label(&job.stage);
            ui.small("AFNI: live combined stdout/stderr. Native: stages, evaluation counts, costs and stop reason. Last 256 KiB retained.");
            ui.separator();
            egui::ScrollArea::both().id_salt("alignment_job_console").stick_to_bottom(true)
                .max_height(340.0).min_scrolled_height(180.0).show(ui, |ui| { ui.monospace(&job.console); });
            ui.small("Closing this panel does not cancel the job. Reopen with Progress / output.");
        });
    job.open = open;
}

fn draw_history(ui: &mut egui::Ui, s: &mut Session, changed: &mut bool) {
    if s.history.entries.is_empty() {
        ui.small("Evaluate, move the EPI, then evaluate again to compare costs.");
        return;
    }
    ui.small("Click an entry to compare with the current view. Newest first · last 128 results.");
    let mut selection = None;
    egui::ScrollArea::vertical().id_salt("evaluation_history_scroll").max_height(240.0).show(ui, |ui| {
        for entry in s.history.entries.iter().rev() {
            ui.push_id(entry.id, |ui| {
                if ui.selectable_label(s.history_comparison.as_ref().is_some_and(|c| c.id == entry.id && !c.before), format!("#{} · {}", entry.id, if entry.evaluation { "Evaluation" } else { "Refinement result" }))
                    .on_hover_text(format!("{}\nGrid: {} mm; cutoff: {}\nBefore shift: {:?} mm; rotation: {:?}°\nEvaluated/result shift: {:?} mm; rotation: {:?}°\nElapsed: {:.2}s",
                        entry.version, entry.settings.resolution_mm, entry.settings.cutoff,
                        entry.seed.shift, entry.seed.angles, entry.pose.shift, entry.pose.angles, entry.elapsed)).clicked() { selection = Some((entry.id, false)); }
                if !entry.evaluation && ui.selectable_label(s.history_comparison.as_ref().is_some_and(|c| c.id == entry.id && c.before), "View before this refinement").clicked() { selection = Some((entry.id, true)); }
                ui.small(format!("{} · {}", entry.settings.backend.label(), entry.settings.metric.label()));
                if entry.evaluation {
                    ui.label(format!("Cost {:.6} · overlap {:.1}%", entry.cost, 100.0 * entry.overlap));
                } else {
                    ui.label(format!("Cost {:.6} → {:.6}", entry.before_cost, entry.cost));
                    ui.small(format!("Overlap {:.1}% → {:.1}% · trial, not an acceptance record", entry.before_overlap * 100., entry.overlap * 100.));
                }
                if entry.overlap < entry.settings.min_overlap { ui.colored_label(AMBER, "Below overlap advisory · inspect slab edges"); }
                if let Some(warning) = refinement::overlap_loss_warning(entry.before_overlap, entry.overlap, entry.settings.max_overlap_loss) {
                    ui.colored_label(AMBER, warning);
                }
                if let Some(delta) = entry.delta() {
                    let comparison = entry.previous.map_or("vs trial start".into(), |(id, _)| format!("vs evaluation #{id}"));
                    let color = if delta < -1e-6 { egui::Color32::LIGHT_GREEN } else if delta > 1e-6 { AMBER } else { ui.visuals().text_color() };
                    ui.colored_label(color, format!("{} · Δ {delta:+.6} {comparison}", entry.trend()));
                } else {
                    ui.weak("Baseline · no earlier evaluation with matching settings");
                }
                ui.separator();
            });
        }
    });
    if let Some((id, before)) = selection {
        *changed |= s.select_history(id, before);
    }
    ui.small("Comparisons match backend/version, cost and evaluation settings. Sampling and overlap can change with pose; a better score still needs visual review. History resets on volume/frame changes and is not saved.");
}

fn draw_refinement(
    ui: &mut egui::Ui,
    s: &mut Session,
    loading: &[bool; 2],
    actions: &mut Vec<Action>,
    changed: &mut bool,
) {
    ui.add_enabled_ui(!s.refinement.running, |ui| {
        egui::ComboBox::from_id_salt("refinement_backend")
            .selected_text(s.refinement.settings.backend.label())
            .show_ui(ui, |ui| {
                for backend in [Backend::Afni, Backend::Native] {
                    ui.selectable_value(
                        &mut s.refinement.settings.backend,
                        backend,
                        backend.label(),
                    );
                }
            });
    });
    if s.refinement.settings.backend == Backend::Afni {
        if let Some(path) = &s.refinement.backend {
            ui.small(path.display().to_string());
        } else {
            ui.weak("3dAllineate not found. Add AFNI to PATH (or ~/abin).");
            if ui.button("Recheck AFNI").clicked() {
                s.refinement.backend = refinement::discover();
                *changed = true;
            }
        }
    } else {
        ui.small("Native cost kernels · bounded coordinate search");
    }
    ui.add_enabled_ui(!s.refinement.running, |ui| {
        egui::ComboBox::from_id_salt("refinement_metric")
            .selected_text(s.refinement.settings.metric.label()).show_ui(ui,|ui| {
                for metric in Metric::ALL { ui.selectable_value(&mut s.refinement.settings.metric,metric,metric.label()); }
            });
        ui.horizontal_wrapped(|ui| {
            ui.label("Search ±");
            ui.add(egui::DragValue::new(&mut s.refinement.settings.shift_mm).range(0.0..=30.0).speed(0.1).suffix(" mm"));
            ui.add(egui::DragValue::new(&mut s.refinement.settings.rotation_deg).range(0.0..=30.0).speed(0.1).suffix("°"));
        });
        ui.small("Around manual EPI center; 0 locks translation or rotation.");
        ui.horizontal(|ui| {
            ui.label("Refinement grid");
            ui.add(egui::DragValue::new(&mut s.refinement.settings.resolution_mm).range(0.25..=5.0).speed(0.1).suffix(" mm"));
        });
        ui.collapsing("Signal support / overlap",|ui| {
            ui.add(egui::Slider::new(&mut s.refinement.settings.cutoff,0.0..=0.5).text("Signal cutoff fraction"));
            ui.add(egui::Slider::new(&mut s.refinement.settings.min_overlap,0.0..=1.0).text("Warn below overlap").custom_formatter(|v, _| format!("{:.0}%", v * 100.0)).custom_parser(|s| s.trim().trim_end_matches('%').parse::<f64>().ok().map(|v| v / 100.0)));
            ui.add(egui::Slider::new(&mut s.refinement.settings.max_overlap_loss,0.0..=0.5).text("Warn if overlap drops").custom_formatter(|v, _| format!("{:.1} pp", v * 100.0)).custom_parser(|s| s.trim().trim_end_matches("pp").trim().parse::<f64>().ok().map(|v| v / 100.0)));
            ui.small("Cutoff relative to each volume's 99th-percentile magnitude; independent of display. Overlap is the fraction of eligible EPI signal within anatomical support. Both overlap thresholds are advisory and do not block evaluation or refinement. pp = percentage points. These are signal masks, not brain masks; overlap is not alignment quality.");
        });
        ui.add_enabled_ui(s.datasets.iter().all(Option::is_some) && !loading.iter().any(|&v|v) && (s.refinement.settings.backend==Backend::Native || s.refinement.backend.is_some()),|ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Evaluate current alignment").on_hover_text("Measure the displayed pose without moving it. Record cost and overlap in Evaluation history.").clicked() { actions.push(Action::Evaluate); }
                if ui.add_enabled(s.history_comparison.is_none() && (s.refinement.settings.shift_mm>0.0 || s.refinement.settings.rotation_deg>0.0),egui::Button::new("Refine alignment")).clicked() { actions.push(Action::Refine); }
            });
        });
    });
    if s.refinement.running {
        ui.horizontal(|ui| {
            ui.spinner();
            if ui.button("Cancel").clicked() {
                actions.push(Action::CancelRefinement);
            }
        });
    }
    if !s.refinement.message.is_empty() {
        ui.label(&s.refinement.message);
    }
    if s.history_comparison.is_some() {
        ui.small("History comparison active. Evaluation measures the displayed pose. Restore it or close history comparison before refining or reviewing the latest candidate.");
        return;
    }
    let mut accept = false;
    let mut reject = false;
    if let Some(result) = &s.refinement.outcome
        && result.revision == s.revision
    {
        ui.label(format!(
            "{} · {} cost (lower is better)",
            result.settings.backend.label(),
            result.settings.metric.label()
        ));
        if result.evaluate_only {
            ui.label(format!("Current cost {:.6}", result.seed_cost));
            ui.small(format!(
                "EPI overlap {:.1}% · {} eligible voxels · {:.1}s",
                result.seed_overlap * 100.,
                result.eligible,
                result.elapsed
            ));
        } else {
            ui.label(format!(
                "Before {:.6} → After {:.6}",
                result.seed_cost, result.candidate_cost
            ));
            ui.small(format!(
                "EPI overlap {:.1}% → {:.1}% · {} eligible voxels · {:.1}s",
                result.seed_overlap * 100.,
                result.candidate_overlap * 100.,
                result.eligible,
                result.elapsed
            ));
        }
        if result.seed_overlap < result.settings.min_overlap
            || result.candidate_overlap < result.settings.min_overlap
        {
            ui.colored_label(AMBER, "Low signal-mask overlap (advisory). Inspect slab edges; this percentage is not alignment quality.");
        }
        if let Some(warning) = refinement::overlap_loss_warning(
            result.seed_overlap,
            result.candidate_overlap,
            result.settings.max_overlap_loss,
        ) {
            ui.colored_label(AMBER, warning);
        }
        if !result.evaluate_only {
            if result.candidate_cost >= result.seed_cost {
                ui.colored_label(
                    AMBER,
                    "Cost did not improve; inspect or reject this candidate.",
                );
            }
            let after =
                !s.refinement.show_before && (s.refinement.preview || s.refinement.accepted);
            let mut choice = None;
            ui.horizontal(|ui| {
                if ui.selectable_label(!after, "Before").clicked() {
                    choice = Some(false);
                }
                if ui.selectable_label(after, "After").clicked() {
                    choice = Some(true);
                }
            });
            if let Some(after) = choice {
                s.refinement.show_before = !after;
                s.refinement.preview = after;
                s.tool = Tool::Navigate;
                *changed = true;
            }
            if let Some(m) = s.movement() {
                ui.label(format!(
                    "Center moved {:.3} mm · rotated {:.3}°",
                    m.center.length(),
                    m.degrees
                ));
                ui.small(format!(
                    "Δ R/A/S: {:+.3}, {:+.3}, {:+.3} mm",
                    m.center.x, m.center.y, m.center.z
                ));
                ui.small(format!(
                    "Maximum slab-corner movement: {:.3} mm",
                    m.max_corner
                ));
            }
            ui.small(
                "Before/After changes all four views; export always uses the accepted transform.",
            );
            ui.horizontal(|ui| {
                if s.refinement.accepted {
                    ui.label("Accepted");
                    reject = ui.button("Close comparison").clicked();
                } else {
                    accept = ui.button("Accept candidate").clicked();
                    reject = ui.button("Reject").clicked();
                }
            });
        }
        ui.collapsing("Refinement diagnostics", |ui| {
            ui.small(&result.version);
            egui::ScrollArea::vertical()
                .max_height(160.0)
                .show(ui, |ui| {
                    ui.monospace(&result.log);
                });
        });
    }
    if accept {
        s.accept_candidate();
        *changed = true;
    }
    if reject {
        let accepted = s.refinement.accepted;
        s.discard_candidate();
        s.refinement.message = if accepted {
            "Comparison closed; accepted alignment preserved."
        } else {
            "Candidate rejected; manual placement preserved."
        }
        .into();
        *changed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        alignment::session::Dataset,
        surface::{SurfaceTransform, VolumeSpace},
        volume::Volume,
    };

    fn session() -> Session {
        let volume = Volume {
            dimensions: [2; 3],
            data: vec![1.0; 8],
            space: VolumeSpace::new([2; 3], SurfaceTransform::identity()).unwrap(),
            min_value: 0.0,
            max_value: 1.0,
        };
        let mut s = Session::default();
        s.set_dataset(Role::Moving, Dataset::new("synthetic".into(), 0, volume));
        s
    }
    fn slice_frame(
        ctx: &egui::Context,
        s: &mut Session,
        n: &mut Navigation,
        index: usize,
        events: Vec<egui::Event>,
    ) {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 400.0),
                )),
                events,
                focused: true,
                ..Default::default()
            },
            |root| {
                egui::CentralPanel::default().show(root, |ui| {
                    draw_slice_view(
                        ui,
                        s,
                        n,
                        index,
                        egui::TextureId::User(1),
                        &mut Vec::new(),
                        &mut false,
                    );
                });
            },
        );
        output.textures_delta.clear();
    }
    fn button(pos: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }
    fn drag(
        ctx: &egui::Context,
        s: &mut Session,
        n: &mut Navigation,
        index: usize,
        mouse: egui::PointerButton,
    ) {
        let start = egui::pos2(180.0, 160.0);
        let middle = egui::pos2(200.0, 170.0);
        let end = egui::pos2(220.0, 180.0);
        slice_frame(ctx, s, n, index, vec![egui::Event::PointerMoved(start)]);
        slice_frame(ctx, s, n, index, vec![button(start, mouse, true)]);
        slice_frame(ctx, s, n, index, vec![egui::Event::PointerMoved(middle)]);
        slice_frame(ctx, s, n, index, vec![egui::Event::PointerMoved(end)]);
        slice_frame(ctx, s, n, index, vec![button(end, mouse, false)]);
    }
    fn volume_frame(
        ctx: &egui::Context,
        s: &mut Session,
        n: &mut Navigation,
        events: Vec<egui::Event>,
    ) -> egui::Rect {
        let mut rect = egui::Rect::NOTHING;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400., 400.),
                )),
                events,
                focused: true,
                ..Default::default()
            },
            |root| {
                egui::CentralPanel::default().show(root, |ui| {
                    rect = draw_volume_view(
                        ui,
                        s,
                        n,
                        egui::TextureId::User(1),
                        &mut Vec::new(),
                        &mut false,
                    );
                });
            },
        );
        output.textures_delta.clear();
        rect
    }
    #[test]
    fn ring_rotation_preserves_free_slice_translation_and_single_gesture_undo() {
        for axis in 0..3 {
            let ctx = egui::Context::default();
            let mut s = session();
            let mut n = Navigation::default();
            n.fit(&s);
            s.activate_tool(Tool::Rotate);
            assert!(!s.comparing());
            assert!(s.refinement.outcome.is_none());
            let seed = s.pose;
            let center = s.transform().transform_point3(s.pivot);
            let camera = (n.yaw, n.pitch, n.zoom);
            volume_frame(&ctx, &mut s, &mut n, vec![]);
            let rect = volume_frame(&ctx, &mut s, &mut n, vec![]);
            let view = n.volume_view(&s, (rect.width() / rect.height()) as f64);
            let rings = gizmo::rings(view, rect, center);
            let i = (4..70)
                .find(|&i| gizmo::hit(&rings, rings[axis][i]) == Some(axis))
                .expect("each axis must have a pickable ring before any refinement");
            let start = rings[axis][i];
            let middle = rings[axis][i + 8];
            let end = rings[axis][i + 16];
            volume_frame(&ctx, &mut s, &mut n, vec![egui::Event::PointerMoved(start)]);
            volume_frame(
                &ctx,
                &mut s,
                &mut n,
                vec![button(start, egui::PointerButton::Primary, true)],
            );
            volume_frame(
                &ctx,
                &mut s,
                &mut n,
                vec![egui::Event::PointerMoved(middle)],
            );
            assert_eq!(n.rotation_drag.as_ref().map(|d| d.axis), Some(axis));
            volume_frame(&ctx, &mut s, &mut n, vec![egui::Event::PointerMoved(end)]);
            volume_frame(
                &ctx,
                &mut s,
                &mut n,
                vec![button(end, egui::PointerButton::Primary, false)],
            );
            assert!(n.rotation_drag.is_none());
            assert_ne!(s.pose, seed);
            assert_eq!((n.yaw, n.pitch, n.zoom), camera);
            assert!(s.transform().transform_point3(s.pivot).distance(center) < 1e-9);
            assert_eq!(s.undo.len(), 1);
            let rotated = s.pose;
            s.undo();
            assert_eq!(s.pose, seed);
            s.redo();
            assert_eq!(s.pose, rotated);
            s.activate_tool(Tool::Translate);
            for (index, plane) in Plane::ALL.into_iter().enumerate() {
                let crosshair = s.crosshair;
                slice_frame(&ctx, &mut s, &mut n, index, vec![]);
                drag(&ctx, &mut s, &mut n, index, egui::PointerButton::Primary);
                let delta = DVec3::from_array(s.pose.shift) - DVec3::from_array(rotated.shift);
                let (right, up, normal) = plane.axes();
                assert!(
                    delta.dot(right) > 0.0,
                    "{plane:?} translation must follow screen-right after grabbing rotation ring {axis}"
                );
                assert!(
                    delta.dot(up) < 0.0,
                    "{plane:?} translation must follow screen-down after grabbing rotation ring {axis}"
                );
                assert!(delta.dot(normal).abs() < 1e-9);
                assert_eq!(s.pose.angles, rotated.angles);
                assert_eq!(s.crosshair, crosshair);
                assert_eq!((n.yaw, n.pitch, n.zoom), camera);
                assert_eq!(s.undo.len(), 2);
                s.undo();
                assert_eq!(s.pose, rotated);
            }
            assert_eq!(
                s.axis, None,
                "ring picking must not set a persistent translation constraint"
            );
            s.activate_tool(Tool::Translate);
            assert_eq!(s.tool, Tool::Navigate);
        }
    }
    #[test]
    fn clicking_history_entry_and_b_toggle_the_display_without_editing_pose() {
        fn text_center(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.job.text == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_center(s, label)),
                _ => None,
            }
        }
        let ctx = egui::Context::default();
        let mut s = session();
        let mut r = super::super::session::tests::candidate(&s);
        r.evaluate_only = true;
        let selected = r.pose;
        s.receive_refinement(r);
        let current = s.transform();
        let frame = |s: &mut Session, events: Vec<egui::Event>| {
            let mut changed = false;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000., 800.),
                    )),
                    events,
                    focused: true,
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show(root, |ui| {
                        draw_comparison(ui, s, &mut changed);
                        draw_history(ui, s, &mut changed);
                    });
                },
            );
            let center = output
                .shapes
                .iter()
                .find_map(|s| text_center(&s.shape, "#1 · Evaluation"));
            output.textures_delta.clear();
            center
        };
        frame(&mut s, vec![]);
        let pos = frame(&mut s, vec![]).expect("history entry should be visible");
        frame(
            &mut s,
            vec![
                egui::Event::PointerMoved(pos),
                button(pos, egui::PointerButton::Primary, true),
            ],
        );
        frame(
            &mut s,
            vec![button(pos, egui::PointerButton::Primary, false)],
        );
        assert_eq!(s.history_comparison.as_ref().unwrap().id, 1);
        assert_eq!(s.transform(), selected.matrix(s.pivot));
        frame(
            &mut s,
            vec![egui::Event::Key {
                key: egui::Key::B,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(s.transform(), current);
        assert!(s.history_comparison.as_ref().unwrap().show_current);
        assert!(s.undo.is_empty());
    }

    #[test]
    fn comparison_shortcut_works_with_button_focus_and_shift_b_but_not_text_entry() {
        let ctx = egui::Context::default();
        let mut s = session();
        s.refinement.outcome = Some(super::super::session::tests::candidate(&s));
        let mut text = String::new();
        // Settle focus, then press lower-case B, Shift+B, then B inside text entry.
        for (focus_text, shift, press) in [
            (false, false, false),
            (false, false, true),
            (false, true, true),
            (true, false, false),
            (true, false, true),
        ] {
            let before = s.comparison_after();
            let modifiers = egui::Modifiers {
                shift,
                ..Default::default()
            };
            let events = if press {
                vec![egui::Event::Key {
                    key: egui::Key::B,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }]
            } else {
                vec![]
            };
            let mut changed = false;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    focused: true,
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show(root, |ui| {
                        let response = if focus_text {
                            ui.text_edit_singleline(&mut text)
                        } else {
                            ui.button("Refine alignment")
                        };
                        response.request_focus();
                        draw_comparison(ui, &mut s, &mut changed);
                    });
                },
            );
            output.textures_delta.clear();
            assert_eq!(
                s.comparison_after(),
                if press && !focus_text {
                    before.map(|v| !v)
                } else {
                    before
                }
            );
            assert_eq!(changed, press && !focus_text);
        }
        s.discard_candidate();
        s.compare_refinement(true);
        assert_eq!(s.comparison_after(), None);
        assert!(!s.comparing());
    }

    #[test]
    fn slice_drags_translate_in_each_physical_plane_as_one_undo_step() {
        for (index, plane) in Plane::ALL.into_iter().enumerate() {
            let ctx = egui::Context::default();
            let mut s = session();
            let mut n = Navigation::default();
            s.activate_tool(Tool::Translate);
            let crosshair = s.crosshair;
            slice_frame(&ctx, &mut s, &mut n, index, vec![]);
            drag(&ctx, &mut s, &mut n, index, egui::PointerButton::Primary);
            let shift = DVec3::from_array(s.pose.shift);
            let (right, up, normal) = plane.axes();
            assert!(
                shift.dot(right) > 1.0,
                "rightward screen drag must follow {plane:?} screen-right"
            );
            assert!(
                shift.dot(up) < -1.0,
                "downward screen drag must follow {plane:?} screen-down"
            );
            assert!(shift.dot(normal).abs() < 1e-12);
            assert_eq!(s.crosshair, crosshair);
            assert_eq!(s.undo.len(), 1);
            let placed = s.pose;
            s.undo();
            assert_eq!(s.pose, Pose::default());
            s.redo();
            assert_eq!(s.pose, placed);
            s.activate_tool(Tool::Translate);
            assert_eq!(s.tool, Tool::Navigate);
            drag(&ctx, &mut s, &mut n, index, egui::PointerButton::Primary);
            assert_eq!(s.pose, placed);
            assert_ne!(s.crosshair, crosshair);
        }
    }
    #[test]
    fn secondary_drag_pans_without_translating_epi() {
        let ctx = egui::Context::default();
        let mut s = session();
        let mut n = Navigation::default();
        s.activate_tool(Tool::Translate);
        slice_frame(&ctx, &mut s, &mut n, 0, vec![]);
        drag(&ctx, &mut s, &mut n, 0, egui::PointerButton::Secondary);
        assert_eq!(s.pose, Pose::default());
        assert!(n.slice_pan[0].length() > 1.0);
        assert!(s.undo.is_empty());
    }
    #[test]
    fn slice_translation_respects_ras_constraint() {
        let mut s = session();
        s.axis = Some(0);
        let n = Navigation::default();
        let view = n.slice_view(&s, 0, 1.0);
        translate_in_view(
            &mut s,
            view,
            egui::vec2(10.0, 10.0),
            egui::vec2(200.0, 200.0),
        );
        assert!(s.pose.shift[0] < 0.0);
        assert_eq!(s.pose.shift[1], 0.0);
        assert_eq!(s.pose.shift[2], 0.0);
    }
    #[test]
    fn clicking_active_manipulation_tool_returns_to_navigation() {
        let mut s = session();
        for tool in [Tool::Translate, Tool::Rotate] {
            s.activate_tool(tool);
            assert_eq!(s.tool, tool);
            s.activate_tool(tool);
            assert_eq!(s.tool, Tool::Navigate);
        }
        s.activate_tool(Tool::Translate);
        s.activate_tool(Tool::Rotate);
        assert_eq!(s.tool, Tool::Rotate);
        s.activate_tool(Tool::Navigate);
        assert_eq!(s.tool, Tool::Navigate);
    }
    #[test]
    fn frame_controls_follow_source_count_when_dataset_is_replaced() {
        fn count_label(shape: &egui::Shape, label: &str) -> usize {
            match shape {
                egui::Shape::Text(text) => usize::from(text.galley.job.text == label),
                egui::Shape::Vec(shapes) => shapes.iter().map(|s| count_label(s, label)).sum(),
                _ => 0,
            }
        }
        let ctx = egui::Context::default();
        let mut s = session();
        let mut n = Navigation::default();
        let mut controls = Controls::default();
        for count in [3, 1, 0] {
            if count == 0 {
                s.datasets[1] = None;
            } else {
                s.datasets[1].as_mut().unwrap().frame_count = count;
            }
            // Run twice to settle egui layout after changing the dataset.
            for _ in 0..2 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1440.0, 1000.0),
                        )),
                        ..Default::default()
                    },
                    |root| {
                        egui::Panel::left("alignment_controls")
                            .default_size(340.0)
                            .size_range(300.0..=500.0)
                            .show(root, |ui| {
                                draw_controller(
                                    ui,
                                    &mut s,
                                    &mut n,
                                    &mut controls,
                                    &mut Vec::new(),
                                    &mut false,
                                );
                            });
                    },
                );
                out.textures_delta.clear();
                for axis in ["R", "A", "S"] {
                    assert_eq!(
                        out.shapes
                            .iter()
                            .map(|s| count_label(&s.shape, axis))
                            .sum::<usize>(),
                        1,
                        "missing constraint {axis}"
                    );
                }
                for clipped in &out.shapes {
                    if let egui::Shape::Text(text) = &clipped.shape
                        && ["R", "A", "S", "Load frame"].contains(&text.galley.job.text.as_str())
                    {
                        let bounds = egui::Rect::from_min_size(text.pos, text.galley.size());
                        assert!(
                            clipped.clip_rect.contains_rect(bounds),
                            "clipped control {} at {bounds:?}, clip {:?}",
                            text.galley.job.text,
                            clipped.clip_rect
                        );
                    }
                }
                let loads: usize = out
                    .shapes
                    .iter()
                    .map(|s| count_label(&s.shape, "Load frame"))
                    .sum();
                assert_eq!(loads, usize::from(count > 1));
            }
        }
    }
    #[test]
    fn workspace_renders_four_views_in_the_expected_target_order() {
        for size in [egui::vec2(1000.0, 900.0), egui::vec2(640.0, 600.0)] {
            let ctx = egui::Context::default();
            let mut s = session();
            let mut n = Navigation::default();
            let mut views = Vec::new();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show(root, |ui| {
                        draw_workspace_ui(
                            ui,
                            &mut s,
                            &mut n,
                            &[egui::TextureId::User(0); 4],
                            &mut views,
                            &mut false,
                        );
                    });
                },
            );
            out.textures_delta.clear();
            assert_eq!(views.len(), 4);
            for (slot, plane) in [Plane::Coronal, Plane::Sagittal, Plane::Axial]
                .into_iter()
                .enumerate()
            {
                assert!(views[slot].slice);
                assert_eq!(views[slot].forward, plane.axes().2);
                assert!(views[slot].half_width.is_finite() && views[slot].half_height > 0.0);
            }
            assert!(!views[3].slice);
        }
    }
}
