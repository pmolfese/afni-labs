use super::ui::{Action, Controls, draw_controller, draw_job_window, draw_workspace_ui};
use super::{
    AlignArgs,
    gpu::{self, Target, View},
    refinement,
    session::{Dataset, Plane, Pose, Role, Session},
};
use anyhow::{Context, Result};
use glam::{DMat4, DQuat, DVec3};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::{Window, WindowId},
};

pub fn run(args: AlignArgs) -> Result<()> {
    let event_loop = EventLoop::<Event>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let mut app = App {
        args: Some(args),
        proxy,
        runtime: None,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    if let Some(error) = app.error {
        return Err(error);
    }
    Ok(())
}
enum Event {
    RefinementOutput {
        id: u64,
        text: String,
    },
    RefinementProgress {
        id: u64,
        message: String,
    },
    Refined {
        id: u64,
        result: Result<refinement::Outcome>,
    },
    Loaded {
        role: Role,
        generation: u64,
        result: Result<(Dataset, gpu::PreparedVolume)>,
    },
}
struct App {
    args: Option<AlignArgs>,
    proxy: EventLoopProxy<Event>,
    runtime: Option<Runtime>,
    error: Option<anyhow::Error>,
}
impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.runtime.is_some() {
            return;
        }
        match pollster::block_on(Runtime::new(event_loop, self.proxy.clone())) {
            Ok(mut rt) => {
                if let Some(args) = self.args.take() {
                    if let Some(p) = args.fixed {
                        rt.load(Role::Fixed, p, args.fixed_frame);
                    }
                    if let Some(p) = args.moving {
                        rt.load(Role::Moving, p, args.moving_frame);
                    }
                }
                self.runtime = Some(rt);
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }
    fn user_event(&mut self, _: &ActiveEventLoop, event: Event) {
        let Some(rt) = self.runtime.as_mut() else {
            return;
        };
        match event {
            Event::RefinementOutput { id, text } => {
                if rt.worker.as_ref().is_some_and(|w| w.id == id) {
                    rt.session.refinement.job.append(&text);
                }
            }
            Event::RefinementProgress { id, message } => {
                if rt
                    .worker
                    .as_ref()
                    .is_some_and(|w| w.id == id && !w.cancel.load(Ordering::Relaxed))
                {
                    rt.session.refinement.job.progress(&message);
                    rt.session.refinement.message = message;
                }
            }
            Event::Refined { id, result } => {
                complete_refinement(&mut rt.session, &mut rt.worker, id, result);
            }
            Event::Loaded {
                role,
                generation,
                result,
            } => {
                if generation != rt.generation[role.index()] {
                    return;
                }
                rt.controls.loading[role.index()] = false;
                match result {
                    Ok((dataset, prepared)) => {
                        match gpu::VolumeTexture::from_prepared(&rt.device, &rt.queue, prepared) {
                            Ok(texture) => {
                                rt.images.volumes[role.index()] = texture;
                                rt.controls.frames[role.index()] = dataset.frame;
                                rt.session.set_dataset(role, dataset);
                                rt.navigation.fit(&rt.session);
                            }
                            Err(e) => {
                                rt.session.status =
                                    format!("Unable to upload {}: {e:#}", role.label())
                            }
                        }
                    }
                    Err(e) => rt.session.status = format!("Unable to load {}: {e:#}", role.label()),
                }
            }
        }
        rt.redraw();
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(rt) = self.runtime.as_mut() else {
            return;
        };
        if rt.pane.window.id() != id {
            return;
        }
        let pane = &mut rt.pane;
        let response = pane.input.on_window_event(&pane.window, &event);
        if response.repaint {
            pane.window.request_redraw();
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                rt.pane.resize(&rt.device, size);
                rt.pane.window.request_redraw();
            }
            WindowEvent::Occluded(value) => {
                rt.pane.occluded = value;
                if !value {
                    rt.pane.window.request_redraw();
                }
            }
            WindowEvent::Focused(false) => {
                rt.session.finish_edit();
                rt.navigation.rotation_drag = None;
            }
            WindowEvent::DroppedFile(path) => {
                // Empty slots have deterministic roles. Once populated, a drop
                // prompts for a role in the controller rather than replacing data.
                if rt.session.datasets[0].is_none() && !rt.controls.loading[0] {
                    rt.load(Role::Fixed, path, 0);
                } else if rt.session.datasets[1].is_none() && !rt.controls.loading[1] {
                    rt.load(Role::Moving, path, 0);
                } else {
                    rt.controls.pending_drop = Some(path);
                    rt.redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = rt.draw() {
                    self.error = Some(e);
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(rt) = self.runtime.as_mut() else {
            return;
        };
        let now = Instant::now();
        let mut next = None;
        let pane = &mut rt.pane;
        if !pane.occluded
            && let Some(at) = pane.repaint_at
        {
            if at <= now {
                pane.repaint_at = None;
                pane.window.request_redraw();
            } else {
                next = Some(at);
            }
        }
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

struct Pane {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    ctx: egui::Context,
    input: egui_winit::State,
    renderer: egui_wgpu::Renderer,
    targets: Vec<Target>,
    occluded: bool,
    repaint_at: Option<Instant>,
}
impl Pane {
    fn resize(&mut self, device: &wgpu::Device, size: PhysicalSize<u32>) {
        if size.width > 0 && size.height > 0 {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(device, &self.config);
        }
    }
}
pub(super) struct Navigation {
    pub(super) center: DVec3,
    pub(super) radius: f64,
    pub(super) yaw: f64,
    pub(super) pitch: f64,
    pub(super) zoom: f64,
    pub(super) rotation_drag: Option<super::gizmo::RotationDrag>,
    pub(super) slice_center: DVec3,
    pub(super) slice_radius: f64,
    pub(super) slice_zoom: [f64; 3],
    pub(super) slice_pan: [DVec3; 3],
}
impl Default for Navigation {
    fn default() -> Self {
        Self {
            center: DVec3::ZERO,
            radius: 180.0,
            yaw: -0.6,
            pitch: 0.25,
            zoom: 1.0,
            rotation_drag: None,
            slice_center: DVec3::ZERO,
            slice_radius: 140.0,
            slice_zoom: [1.0; 3],
            slice_pan: [DVec3::ZERO; 3],
        }
    }
}
impl Navigation {
    pub(super) fn fit(&mut self, s: &Session) {
        self.rotation_drag = None;
        let (lo, hi) = s.bounds();
        self.center = (lo + hi) * 0.5;
        self.radius = (hi - lo).max_element().max(10.0) * 0.6;
        self.zoom = 1.0;
        let bounds = s.datasets[0]
            .as_ref()
            .or(s.datasets[1].as_ref())
            .map(|d| d.corners(DMat4::IDENTITY));
        if let Some(corners) = bounds {
            let lo = corners
                .iter()
                .fold(DVec3::splat(f64::INFINITY), |a, &b| a.min(b));
            let hi = corners
                .iter()
                .fold(DVec3::splat(f64::NEG_INFINITY), |a, &b| a.max(b));
            self.slice_center = (lo + hi) * 0.5;
            self.slice_radius = (hi - lo).max_element() * 0.55;
        }
        self.slice_zoom = [1.0; 3];
        self.slice_pan = [DVec3::ZERO; 3];
    }
    pub(super) fn volume_view(&self, s: &Session, aspect: f64) -> View {
        let q = DQuat::from_rotation_z(self.yaw) * DQuat::from_rotation_x(self.pitch);
        let right = q * (-DVec3::X);
        let up = q * DVec3::Z;
        let forward = q * (-DVec3::Y);
        let (lo, hi) = s.bounds();
        let depth = (hi - lo).length() + self.center.distance((lo + hi) * 0.5) + 10.0;
        let h = self.radius / self.zoom;
        View {
            center: self.center,
            right,
            up,
            forward,
            half_width: h * aspect,
            half_height: h,
            depth,
            slice: false,
        }
    }
    pub(super) fn slice_view(&self, s: &Session, index: usize, aspect: f64) -> View {
        let (right, up, forward) = Plane::ALL[index].axes();
        let mut center = self.slice_center + self.slice_pan[index];
        center += forward * (s.crosshair - center).dot(forward);
        let h = self.slice_radius / self.slice_zoom[index];
        // Fit both dimensions, preserving millimeters per screen pixel.
        View {
            center,
            right,
            up,
            forward,
            half_width: h * aspect.max(1.0),
            half_height: h / aspect.min(1.0),
            depth: 1.0,
            slice: true,
        }
    }
}

struct Worker {
    id: u64,
    revision: u64,
    cancel: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
fn spawn_refinement(
    id: u64,
    backend: PathBuf,
    request: refinement::Request,
    send: impl Fn(Event) + Send + 'static,
) -> Worker {
    let revision = request.revision;
    let cancel = Arc::new(AtomicBool::new(false));
    let token = cancel.clone();
    let handle = std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            refinement::run_with_output(
                &backend,
                request,
                token,
                |message| {
                    send(Event::RefinementProgress {
                        id,
                        message: message.into(),
                    })
                },
                |text| {
                    send(Event::RefinementOutput {
                        id,
                        text: text.into(),
                    })
                },
            )
        }))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("Refinement worker failed unexpectedly")));
        send(Event::Refined { id, result });
    });
    Worker {
        id,
        revision,
        cancel,
        handle: Some(handle),
    }
}

fn complete_refinement(
    session: &mut Session,
    worker: &mut Option<Worker>,
    id: u64,
    result: Result<refinement::Outcome>,
) {
    use super::job::Status;
    if worker.as_ref().is_none_or(|w| w.id != id) {
        return;
    }
    let worker = worker.take().unwrap();
    // Inspect cancellation before Drop signals cancellation while joining the worker.
    let cancelled = worker.cancel.load(Ordering::Relaxed);
    let stale = worker.revision != session.revision
        || result
            .as_ref()
            .is_ok_and(|r| r.revision != session.revision);
    drop(worker);
    session.refinement.running = false;
    let status = if cancelled || stale {
        session.refinement.message = if stale {
            "Result invalidated by an edit or dataset change; placement preserved."
        } else {
            "Job cancelled; placement preserved."
        }
        .into();
        if stale {
            Status::Invalidated
        } else {
            Status::Cancelled
        }
    } else {
        match result {
            Ok(result) => {
                session.refinement.job.append(&format!(
                    "\n{} · {}\nCost {:.6} -> {:.6}; overlap {:.1}% -> {:.1}%\n",
                    result.version,
                    result.settings.metric.label(),
                    result.seed_cost,
                    result.candidate_cost,
                    result.seed_overlap * 100.,
                    result.candidate_overlap * 100.
                ));
                if result.settings.backend == refinement::Backend::Native {
                    session.refinement.job.append(&result.log);
                }
                session.receive_refinement(result);
                Status::Succeeded
            }
            Err(error) => {
                session.refinement.message = format!("{error:#}");
                Status::Failed
            }
        }
    };
    session
        .refinement
        .job
        .finish(status, &session.refinement.message);
}

struct Runtime {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pane: Pane,
    images: gpu::Renderer,
    session: Session,
    navigation: Navigation,
    proxy: EventLoopProxy<Event>,
    generation: [u64; 2],
    controls: Controls,
    worker: Option<Worker>,
    next_job: u64,
}
impl Runtime {
    async fn new(event_loop: &ActiveEventLoop, proxy: EventLoopProxy<Event>) -> Result<Self> {
        let instance = wgpu::Instance::default();
        let window = Arc::new(
            event_loop.create_window(
                Window::default_attributes()
                    .with_title("sumaru align — volume workspace")
                    .with_inner_size(LogicalSize::new(1400, 900))
                    .with_min_inner_size(LogicalSize::new(900, 600))
                    .with_maximized(true),
            )?,
        );
        let surface = instance.create_surface(window.clone())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .context("no graphics adapter available for alignment")?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("sumaru alignment device"),
                ..Default::default()
            })
            .await?;
        let images = gpu::Renderer::new(&device, &queue)?;
        let pane = {
            let size = window.inner_size();
            let caps = surface.get_capabilities(&adapter);
            let format = caps
                .formats
                .iter()
                .copied()
                .find(|f| !f.is_srgb())
                .unwrap_or(caps.formats[0]);
            let config = wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                color_space: wgpu::SurfaceColorSpace::Auto,
                width: size.width.max(1),
                height: size.height.max(1),
                present_mode: wgpu::PresentMode::Fifo,
                alpha_mode: caps.alpha_modes[0],
                view_formats: vec![],
                desired_maximum_frame_latency: 2,
            };
            surface.configure(&device, &config);
            let ctx = egui::Context::default();
            ctx.set_visuals(egui::Visuals::dark());
            let input = egui_winit::State::new(
                ctx.clone(),
                egui::ViewportId::ROOT,
                window.as_ref(),
                Some(window.scale_factor() as f32),
                None,
                Some(device.limits().max_texture_dimension_2d as usize),
            );
            let mut renderer =
                egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
            let targets = (0..4)
                .map(|slot| {
                    Target::new(
                        &device,
                        &mut renderer,
                        if slot == 3 { [640, 512] } else { [512, 512] },
                    )
                })
                .collect();
            window.request_redraw();
            Pane {
                window,
                surface,
                config,
                ctx,
                input,
                renderer,
                targets,
                occluded: false,
                repaint_at: None,
            }
        };
        Ok(Self {
            device,
            queue,
            pane,
            images,
            session: {
                let mut s = Session::default();
                s.refinement.backend = refinement::discover();
                s
            },
            navigation: Navigation::default(),
            proxy,
            generation: [0; 2],
            controls: Controls::default(),
            worker: None,
            next_job: 0,
        })
    }
    fn start_refinement(&mut self, evaluate_only: bool) {
        if self.worker.is_some() || self.controls.loading.iter().any(|&v| v) {
            return;
        }
        self.session.refinement.job.start(format!(
            "{} · {}",
            if evaluate_only {
                "Evaluate current alignment"
            } else {
                "Refine alignment"
            },
            self.session.refinement.settings.backend.label()
        ));
        let backend = if self.session.refinement.settings.backend == refinement::Backend::Native {
            PathBuf::from("afni-core")
        } else {
            let Some(path) = self.session.refinement.backend.clone() else {
                self.session.refinement.job.finish(
                    super::job::Status::Failed,
                    "AFNI 3dAllineate was not found. Recheck the backend path.",
                );
                return;
            };
            path
        };
        self.session.finish_edit();
        let seed = if evaluate_only {
            // Evaluate exactly what is visible, including Before/After previews.
            match Pose::from_matrix(self.session.transform(), self.session.pivot) {
                Ok(pose) => pose,
                Err(error) => {
                    self.session.refinement.message = error.to_string();
                    self.session
                        .refinement
                        .job
                        .finish(super::job::Status::Failed, &self.session.refinement.message);
                    return;
                }
            }
        } else {
            self.session.pose
        };
        let [Some(fixed), Some(moving)] = &self.session.datasets else {
            self.session.refinement.job.finish(
                super::job::Status::Failed,
                "Load both anatomy and EPI before starting.",
            );
            return;
        };
        let request = refinement::Request {
            fixed: fixed.clone(),
            moving: moving.clone(),
            seed,
            pivot: self.session.pivot,
            revision: self.session.revision,
            settings: self.session.refinement.settings.clone(),
            evaluate_only,
        };
        self.session.refinement.job.append(&format!("Anatomy: {} [frame {}] {:?}\nEPI: {} [frame {}] {:?}\nBackend: {}\nCost: {} · grid {} mm · signal cutoff {}\nAdvisory overlap warning below {:.1}% · advisory loss warning above {:.1} percentage points\nPose: shift {:?} mm; rotation {:?} degrees\n",
            fixed.path.display(), fixed.frame, fixed.volume.dimensions,
            moving.path.display(), moving.frame, moving.volume.dimensions,
            backend.display(), request.settings.metric.label(), request.settings.resolution_mm, request.settings.cutoff,
            request.settings.min_overlap * 100., request.settings.max_overlap_loss * 100., seed.shift, seed.angles));
        if !evaluate_only {
            self.session.discard_candidate();
        }
        self.session.refinement.running = true;
        self.session.refinement.message = format!(
            "Starting {} refinement…",
            self.session.refinement.settings.backend.label()
        );
        self.next_job += 1;
        let id = self.next_job;
        let proxy = self.proxy.clone();
        self.worker = Some(spawn_refinement(id, backend, request, move |event| {
            let _ = proxy.send_event(event);
        }));
        self.redraw();
    }

    fn load(&mut self, role: Role, path: PathBuf, frame: usize) {
        if let Some(worker) = &self.worker {
            worker.cancel.store(true, Ordering::Relaxed);
        }
        self.session.discard_candidate();
        self.generation[role.index()] += 1;
        let generation = self.generation[role.index()];
        self.controls.loading[role.index()] = true;
        self.controls.frames[role.index()] = frame;
        self.session.status = format!("Loading {} frame {frame}: {}", role.label(), path.display());
        let proxy = self.proxy.clone();
        let texture_limit = self.device.limits().max_texture_dimension_3d as usize;
        std::thread::spawn(move || {
            let result = Dataset::read(path, frame).map(|dataset| {
                let prepared = gpu::PreparedVolume::new(Some(&dataset), texture_limit);
                (dataset, prepared)
            });
            let _ = proxy.send_event(Event::Loaded {
                role,
                generation,
                result,
            });
        });
        self.redraw();
    }
    fn redraw(&self) {
        if !self.pane.occluded {
            self.pane.window.request_redraw();
        }
    }
    fn draw(&mut self) -> Result<()> {
        let pane = &mut self.pane;
        if pane.occluded {
            return Ok(());
        }
        let output = match pane.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(o)
            | wgpu::CurrentSurfaceTexture::Suboptimal(o) => o,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                pane.surface.configure(&self.device, &pane.config);
                pane.window.request_redraw();
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                pane.repaint_at = Some(Instant::now() + Duration::from_millis(100));
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                anyhow::bail!("alignment surface validation failed")
            }
        };
        egui_winit::update_viewport_info(
            pane.input
                .egui_input_mut()
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default(),
            &pane.ctx,
            &pane.window,
            false,
        );
        let raw = pane.input.take_egui_input(&pane.window);
        let ctx = pane.ctx.clone();
        let ids: Vec<_> = pane.targets.iter().map(|t| t.id).collect();
        let mut actions = Vec::new();
        let mut views = Vec::new();
        let mut changed = false;
        let mut full = ctx.run_ui(raw, |root| {
            egui::Panel::left("alignment_controls")
                .default_size(340.0)
                .size_range(300.0..=500.0)
                .resizable(true)
                .show(root, |ui| {
                    draw_controller(
                        ui,
                        &mut self.session,
                        &mut self.navigation,
                        &mut self.controls,
                        &mut actions,
                        &mut changed,
                    );
                });
            egui::CentralPanel::default().show(root, |ui| {
                draw_workspace_ui(
                    ui,
                    &mut self.session,
                    &mut self.navigation,
                    &ids,
                    &mut views,
                    &mut changed,
                );
            });
            draw_job_window(&ctx, &mut self.session, &mut actions);
            if ctx.input(|i| i.pointer.any_released()) {
                self.session.finish_edit();
            }
        });
        pane.input
            .handle_platform_output(&pane.window, full.platform_output);
        let delay = full
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(Duration::MAX, |o| o.repaint_delay);
        pane.repaint_at = Instant::now().checked_add(delay);
        let jobs = ctx.tessellate(full.shapes, full.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [pane.config.width, pane.config.height],
            pixels_per_point: full.pixels_per_point,
        };
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("alignment frame"),
            });
        for (target, view) in pane.targets.iter().zip(views) {
            self.images.render(
                &self.device,
                &self.queue,
                &mut encoder,
                target,
                &self.session,
                view,
                ctx.input(|i| i.pointer.any_down()),
            );
        }
        for (id, deltas) in std::mem::take(&mut full.textures_delta.set) {
            for delta in deltas {
                pane.renderer
                    .update_texture(&self.device, &self.queue, id, &delta);
            }
        }
        let mut buffers =
            pane.renderer
                .update_buffers(&self.device, &self.queue, &mut encoder, &jobs, &screen);
        {
            let view = output.texture.create_view(&Default::default());
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("alignment egui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pane.renderer
                .render(&mut pass.forget_lifetime(), &jobs, &screen);
        }
        buffers.push(encoder.finish());
        self.queue.submit(buffers);
        pane.window.pre_present_notify();
        self.queue.present(output);
        for id in std::mem::take(&mut full.textures_delta.free) {
            pane.renderer.free_texture(&id);
        }
        for action in actions {
            match action {
                Action::Refine => self.start_refinement(false),
                Action::Evaluate => self.start_refinement(true),
                Action::CancelRefinement => {
                    if let Some(worker) = &self.worker {
                        worker.cancel.store(true, Ordering::Relaxed);
                    }
                    self.session.refinement.message = "Cancelling refinement…".into();
                    self.session
                        .refinement
                        .job
                        .progress("Cancelling job; waiting for worker/process to stop");
                }
                Action::Open(role) => {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_title(format!("Open {}", role.label()))
                        .pick_file()
                    {
                        self.load(role, path, 0);
                    }
                }
                Action::Reload(role) => {
                    if let Some(d) = &self.session.datasets[role.index()] {
                        self.load(role, d.path.clone(), self.controls.frames[role.index()]);
                    }
                }
                Action::DropAs(role) => {
                    if let Some(path) = self.controls.pending_drop.take() {
                        self.load(role, path, 0);
                    }
                }
                Action::DismissDrop => self.controls.pending_drop = None,
                Action::ExportAfni(format) => {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name(format.filename())
                        .save_file()
                    {
                        self.session.status =
                            match super::export::save(&self.session, &path, format) {
                                Ok(()) => format!("Saved AFNI transform: {}", path.display()),
                                Err(e) => format!("AFNI export failed: {e:#}"),
                            };
                    }
                }
                Action::Save => {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("alignment.transform.json")
                        .save_file()
                    {
                        self.session.status = match self.session.save_transform(&path) {
                            Ok(()) => format!("Saved forward RAS transform: {}", path.display()),
                            Err(e) => format!("Save failed: {e:#}"),
                        };
                    }
                }
            }
            changed = true;
        }
        if let Some(worker) = &self.worker
            && worker.revision != self.session.revision
        {
            worker.cancel.store(true, Ordering::Relaxed);
        }
        if changed {
            self.redraw();
        }
        Ok(())
    }
}
#[cfg(test)]
mod job_tests {
    use super::*;
    use crate::alignment::job::Status;
    fn exercise(mut request: refinement::Request, backend: PathBuf) -> Session {
        let mut session = Session::default();
        session.set_dataset(Role::Fixed, request.fixed.clone());
        session.set_dataset(Role::Moving, request.moving.clone());
        session.pose = request.seed;
        request.revision = session.revision;
        session.refinement.job.start("Test alignment job".into());
        session.refinement.running = true;
        let (tx, rx) = std::sync::mpsc::channel();
        let mut worker = Some(spawn_refinement(7, backend, request, move |e| {
            tx.send(e).unwrap();
        }));
        loop {
            match rx.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::RefinementProgress { message, .. } => {
                    session.refinement.job.progress(&message)
                }
                Event::RefinementOutput { text, .. } => session.refinement.job.append(&text),
                Event::Refined { id, result } => {
                    complete_refinement(&mut session, &mut worker, id, result);
                    break;
                }
                _ => unreachable!(),
            }
        }
        assert!(worker.is_none());
        assert!(!session.refinement.running);
        assert!(session.refinement.job.open);
        session
    }
    #[test]
    fn native_worker_completion_populates_history_and_comparison() {
        for evaluation in [true, false] {
            let mut request = refinement::tests::request(false);
            request.evaluate_only = evaluation;
            request.settings.backend = refinement::Backend::Native;
            let session = exercise(request, "afni-core".into());
            assert_eq!(
                session.refinement.job.status,
                Status::Succeeded,
                "{}",
                session.refinement.job.console
            );
            assert_eq!(session.history.entries.len(), 1);
            assert_eq!(
                session.comparison_after(),
                if evaluation { None } else { Some(true) }
            );
            assert!(
                session
                    .refinement
                    .job
                    .console
                    .contains("Evaluating manual seed")
            );
            if !evaluation {
                assert!(session.refinement.job.console.contains("evaluations"));
            }
        }
    }
    #[test]
    fn immediate_worker_error_is_visible_without_fake_history_or_comparison() {
        let session = exercise(
            refinement::tests::request(false),
            "/missing/sumaru-test-3dAllineate".into(),
        );
        assert_eq!(session.refinement.job.status, Status::Failed);
        assert!(session.refinement.job.console.contains("Unable to start"));
        assert!(session.history.entries.is_empty());
        assert_eq!(session.comparison_after(), None);
    }
    #[test]
    fn cancelled_and_stale_results_do_not_become_success() {
        for stale in [false, true] {
            let mut session = Session::default();
            let result = crate::alignment::session::tests::candidate(&session);
            let mut worker = Some(Worker {
                id: 1,
                revision: session.revision,
                cancel: Arc::new(AtomicBool::new(!stale)),
                handle: None,
            });
            session.refinement.job.start("Test".into());
            session.refinement.running = true;
            if stale {
                session.revision += 1;
            }
            complete_refinement(&mut session, &mut worker, 1, Ok(result));
            assert_eq!(
                session.refinement.job.status,
                if stale {
                    Status::Invalidated
                } else {
                    Status::Cancelled
                }
            );
            assert!(session.history.entries.is_empty());
            assert_eq!(session.comparison_after(), None);
        }
    }
    #[test]
    #[ignore = "requires SUMARU_7T_FIXED and SUMARU_7T_MOVING fixture paths and AFNI"]
    fn real_7t_workers_evaluate_and_refine_through_ui_completion() {
        let fixed = Dataset::read(std::env::var("SUMARU_7T_FIXED").unwrap().into(), 0).unwrap();
        let moving = Dataset::read(std::env::var("SUMARU_7T_MOVING").unwrap().into(), 0).unwrap();
        for backend in [refinement::Backend::Afni, refinement::Backend::Native] {
            for evaluate_only in [true, false] {
                let request = refinement::Request {
                    fixed: fixed.clone(),
                    moving: moving.clone(),
                    seed: Pose::default(),
                    pivot: moving.center(),
                    revision: 0,
                    settings: refinement::Settings {
                        backend,
                        shift_mm: 2.,
                        rotation_deg: 2.,
                        ..Default::default()
                    },
                    evaluate_only,
                };
                let session = exercise(request, refinement::discover().unwrap());
                assert_eq!(
                    session.refinement.job.status,
                    Status::Succeeded,
                    "{}",
                    session.refinement.job.console
                );
                assert_eq!(session.history.entries.len(), 1);
                assert_eq!(
                    session.comparison_after(),
                    if evaluate_only { None } else { Some(true) }
                );
                eprintln!(
                    "REAL {backend:?} evaluate={evaluate_only}: {} in {:.2}s; history={} comparison={:?}",
                    session.refinement.job.label(),
                    session.refinement.job.seconds(),
                    session.history.entries.len(),
                    session.comparison_after()
                );
            }
        }
    }

    #[test]
    #[ignore = "requires supplied 7T fixtures and AFNI; reproduces the reported manual pose"]
    fn real_7t_reported_pose_continues_below_absolute_overlap_advisory() {
        let fixed = Dataset::read(std::env::var("SUMARU_7T_FIXED").unwrap().into(), 0).unwrap();
        let moving = Dataset::read(std::env::var("SUMARU_7T_MOVING").unwrap().into(), 0).unwrap();
        for backend in [refinement::Backend::Afni, refinement::Backend::Native] {
            for evaluate_only in [true, false] {
                let request = refinement::Request {
                    fixed: fixed.clone(),
                    moving: moving.clone(),
                    seed: Pose {
                        shift: [-0.6010461227185829, 0., 9.82741399573027],
                        angles: [0.; 3],
                    },
                    pivot: moving.center(),
                    revision: 0,
                    settings: refinement::Settings {
                        backend,
                        ..Default::default()
                    },
                    evaluate_only,
                };
                let session = exercise(request, refinement::discover().unwrap());
                assert_eq!(
                    session.refinement.job.status,
                    Status::Succeeded,
                    "{}",
                    session.refinement.job.console
                );
                assert_eq!(session.history.entries.len(), 1);
                let entry = &session.history.entries[0];
                assert!((entry.before_overlap - 0.388).abs() < 0.002);
                assert!(
                    session.refinement.job.console.contains("Warning:")
                        && session.refinement.job.console.contains("Continuing")
                );
                assert!(
                    !session
                        .refinement
                        .job
                        .console
                        .contains("Usage: 3dAllineate")
                );
                assert_eq!(
                    session.comparison_after(),
                    if evaluate_only { None } else { Some(true) }
                );
                eprintln!(
                    "REPORTED POSE {backend:?} evaluate={evaluate_only}: cost {} -> {}; overlap {} -> {}; elapsed {:.2}s",
                    entry.before_cost,
                    entry.cost,
                    entry.before_overlap,
                    entry.overlap,
                    session.refinement.job.seconds()
                );
            }
        }
    }

    #[test]
    #[ignore = "requires supplied 7T fixtures and AFNI; reproduces the overlap-loss rejection"]
    fn real_7t_overlap_loss_keeps_candidate_for_review() {
        let fixed = Dataset::read(std::env::var("SUMARU_7T_FIXED").unwrap().into(), 0).unwrap();
        let moving = Dataset::read(std::env::var("SUMARU_7T_MOVING").unwrap().into(), 0).unwrap();
        for backend in [refinement::Backend::Afni, refinement::Backend::Native] {
            let request = refinement::Request {
                fixed: fixed.clone(),
                moving: moving.clone(),
                seed: Pose {
                    shift: [-0.4316791740487418, 0., 8.284522391104266],
                    angles: [0.; 3],
                },
                pivot: moving.center(),
                revision: 0,
                settings: refinement::Settings {
                    backend,
                    ..Default::default()
                },
                evaluate_only: false,
            };
            let mut session = exercise(request, refinement::discover().unwrap());
            assert_eq!(
                session.refinement.job.status,
                Status::Succeeded,
                "{}",
                session.refinement.job.console
            );
            assert_eq!(session.history.entries.len(), 1);
            assert_eq!(session.comparison_after(), Some(true));
            let entry = &session.history.entries[0];
            let loss = entry.before_overlap - entry.overlap;
            assert!((entry.before_overlap - 0.414).abs() < 0.002);
            if backend == refinement::Backend::Afni {
                assert!(loss > 0.02, "must reproduce the former hard rejection");
            }
            if loss > entry.settings.max_overlap_loss {
                assert!(
                    session
                        .refinement
                        .job
                        .console
                        .contains("Candidate retained for Before/After review")
                );
            }
            eprintln!(
                "LOSS CASE {backend:?}: cost {} -> {}; overlap {:.6}% -> {:.6}%; loss {:.6} pp",
                entry.before_cost,
                entry.cost,
                entry.before_overlap * 100.,
                entry.overlap * 100.,
                loss * 100.
            );
            let original = session.pose;
            let after = session.transform();
            session.compare_refinement(false);
            assert_eq!(session.transform(), original.matrix(session.pivot));
            assert!(session.accept_candidate());
            assert_eq!(session.transform(), after);
            session.undo();
            assert_eq!(session.pose, original);
        }
    }

    #[test]
    #[ignore = "requires AFNI; verifies actual worker-to-UI completion"]
    fn afni_worker_completion_populates_history_comparison_and_live_output() {
        for evaluation in [true, false] {
            let mut request = refinement::tests::request(false);
            request.evaluate_only = evaluation;
            let session = exercise(request, refinement::discover().unwrap());
            assert_eq!(
                session.refinement.job.status,
                Status::Succeeded,
                "{}",
                session.refinement.job.console
            );
            assert_eq!(session.history.entries.len(), 1);
            assert_eq!(
                session.comparison_after(),
                if evaluation { None } else { Some(true) }
            );
            assert!(session.refinement.job.console.contains("Process exited:"));
            assert!(session.refinement.job.console.contains("3dAllineate"));
        }
    }
}

#[cfg(test)]
mod preview_tests {
    use super::super::session::{Pose, Tool};
    use super::*;
    /// Render the actual egui UI and GPU shader offscreen. This exercises the
    /// same controls/layout as native windows without depending on window focus.
    #[test]
    #[ignore = "requires GPU; writes a workspace preview to target/alignment-preview"]
    fn render_alignment_workspace() {
        use gpu::tests::{device, read_image};
        let (device, queue) = pollster::block_on(device());
        let mut session = Session::default();
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testing/SUMA/sub-3_SurfVol.nii");
        let fixed = crate::volume::Volume::read_frame(&path, 0)
            .expect("local anatomical fixture required for preview");
        // An explicitly synthetic cropped slab, for UI testing only, not EPI validation.
        let dims = fixed.dimensions;
        let first = dims[2] / 2;
        let depth = (dims[2] / 6).max(1);
        let slab_dims = [dims[0], dims[1], depth];
        let affine = glam::Mat4::from_cols_array_2d(&fixed.space.voxel_to_world.to_matrix())
            * glam::Mat4::from_translation(glam::Vec3::new(0.0, 0.0, first as f32));
        let slab = crate::volume::Volume {
            dimensions: slab_dims,
            data: fixed.data[dims[0] * dims[1] * first..dims[0] * dims[1] * (first + depth)]
                .to_vec(),
            space: crate::surface::VolumeSpace::new(
                slab_dims,
                crate::surface::SurfaceTransform::from_matrix(affine.to_cols_array_2d()),
            )
            .unwrap(),
            min_value: fixed.min_value,
            max_value: fixed.max_value,
        };
        session.set_dataset(Role::Fixed, Dataset::new(path, 0, fixed));
        session.set_dataset(
            Role::Moving,
            Dataset::new("synthetic_slab_for_preview.nii".into(), 0, slab),
        );
        session.pose = Pose {
            shift: [8.0, 0.0, 4.0],
            angles: [0.0, 7.0, 0.0],
        };
        session.tool = if std::env::var_os("SUMARU_PREVIEW_ROTATE").is_some() {
            Tool::Rotate
        } else {
            Tool::Translate
        };
        session.refinement.backend = refinement::discover();
        if std::env::var_os("SUMARU_PREVIEW_REFINEMENT").is_some() {
            // Refinement is local; use a nearby seed, not the deliberately large
            // displacement used to illustrate manual placement above.
            session.pose = Pose {
                shift: [1.0, 0.5, -0.5],
                angles: [0.5, -0.5, 0.5],
            };
            let request = refinement::Request {
                fixed: session.datasets[0].as_ref().unwrap().clone(),
                moving: session.datasets[1].as_ref().unwrap().clone(),
                seed: session.pose,
                pivot: session.pivot,
                revision: session.revision,
                settings: refinement::Settings {
                    metric: refinement::Metric::Lpa,
                    shift_mm: 3.,
                    rotation_deg: 3.,
                    resolution_mm: 2.,
                    ..Default::default()
                },
                evaluate_only: false,
            };
            let trace = std::cell::RefCell::new(super::super::job::Job::default());
            trace
                .borrow_mut()
                .start("Refine alignment · AFNI 3dAllineate".into());
            let result = refinement::run_with_output(
                session.refinement.backend.as_ref().expect("AFNI required"),
                request,
                Arc::new(AtomicBool::new(false)),
                |m| {
                    eprintln!("{m}");
                    trace.borrow_mut().progress(m);
                },
                |m| trace.borrow_mut().append(m),
            )
            .unwrap();
            eprintln!(
                "Preview refinement: {} -> {}, {:?}",
                result.seed_cost, result.candidate_cost, result.pose
            );
            assert!(result.candidate_cost < result.seed_cost);
            session.refinement.settings = result.settings.clone();
            session.receive_refinement(result);
            session.refinement.job = trace.into_inner();
            session.refinement.job.finish(
                super::super::job::Status::Succeeded,
                &session.refinement.message,
            );
            session.refinement.job.open = std::env::var_os("SUMARU_PREVIEW_JOB").is_some();
        }
        let mut navigation = Navigation::default();
        navigation.fit(&session);
        let mut images = gpu::Renderer::new(&device, &queue).unwrap();
        for i in 0..2 {
            images.volumes[i] =
                gpu::VolumeTexture::upload(&device, &queue, session.datasets[i].as_ref()).unwrap();
        }
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/alignment-preview");
        std::fs::create_dir_all(&dir).unwrap();
        let size = [1440, 1300];
        let history_preview = std::env::var_os("SUMARU_PREVIEW_HISTORY").is_some();
        if history_preview {
            session.compare_refinement(true);
            assert!(session.select_history(1, true));
        }
        for after in [false, true] {
            if history_preview {
                session.history_comparison.as_mut().unwrap().show_current = after;
            } else {
                session.compare_refinement(after);
            }
            let ctx = egui::Context::default();
            ctx.set_visuals(egui::Visuals::dark());
            let mut renderer = egui_wgpu::Renderer::new(
                &device,
                wgpu::TextureFormat::Rgba8Unorm,
                Default::default(),
            );
            let targets: Vec<_> = (0..4)
                .map(|slot| {
                    Target::new(
                        &device,
                        &mut renderer,
                        if slot == 3 { [640, 512] } else { [512, 512] },
                    )
                })
                .collect();
            let ids: Vec<_> = targets.iter().map(|t| t.id).collect();
            let output = Target::new(&device, &mut renderer, size);
            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(size[0] as f32, size[1] as f32),
                    )),
                    ..Default::default()
                };
                let mut views = Vec::new();
                let mut actions = Vec::new();
                let mut changed = false;
                let mut full = ctx.run_ui(raw, |root| {
                    egui::Panel::left("alignment_controls")
                        .default_size(340.0)
                        .size_range(300.0..=500.0)
                        .resizable(true)
                        .show(root, |ui| {
                            draw_controller(
                                ui,
                                &mut session,
                                &mut navigation,
                                &mut Controls::default(),
                                &mut actions,
                                &mut changed,
                            );
                        });
                    egui::CentralPanel::default().show(root, |ui| {
                        draw_workspace_ui(
                            ui,
                            &mut session,
                            &mut navigation,
                            &ids,
                            &mut views,
                            &mut changed,
                        );
                    });
                    draw_job_window(&ctx, &mut session, &mut actions);
                });
                let jobs = ctx.tessellate(full.shapes, full.pixels_per_point);
                let screen = egui_wgpu::ScreenDescriptor {
                    size_in_pixels: size,
                    pixels_per_point: full.pixels_per_point,
                };
                let mut encoder = device.create_command_encoder(&Default::default());
                for (target, view) in targets.iter().zip(views) {
                    images.render(&device, &queue, &mut encoder, target, &session, view, false);
                }
                for (id, deltas) in std::mem::take(&mut full.textures_delta.set) {
                    for delta in deltas {
                        renderer.update_texture(&device, &queue, id, &delta);
                    }
                }
                let mut buffers =
                    renderer.update_buffers(&device, &queue, &mut encoder, &jobs, &screen);
                {
                    let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("preview UI"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &output.view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    renderer.render(&mut pass.forget_lifetime(), &jobs, &screen);
                }
                buffers.push(encoder.finish());
                queue.submit(buffers);
                for id in std::mem::take(&mut full.textures_delta.free) {
                    renderer.free_texture(&id);
                }
            }
            let capture = read_image(&device, &queue, &output._texture);
            capture
                .save(dir.join(if after {
                    "workspace-after.png"
                } else {
                    "workspace-before.png"
                }))
                .unwrap();
            if after {
                capture.save(dir.join("workspace.png")).unwrap();
            }
        }
        eprintln!(
            "Actual renderer preview (synthetic slab): {}",
            dir.join("workspace.png").display()
        );
    }
}
