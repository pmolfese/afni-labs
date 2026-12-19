use super::session::{Dataset, Display, Session, sample};
use anyhow::Result;
use glam::{DMat4, DVec3};
use wgpu::util::DeviceExt;

pub struct VolumeTexture {
    pub view: wgpu::TextureView,
    pub from_world: DMat4,
    _texture: wgpu::Texture,
}
pub struct PreparedVolume {
    dimensions: [u32; 3],
    from_world: DMat4,
    bytes: Vec<u8>,
}
impl PreparedVolume {
    pub fn new(dataset: Option<&Dataset>, limit: usize) -> Self {
        // Display copies are capped; original samples remain immutable on CPU.
        let limit = limit.clamp(1, 256);
        let original = dataset.map_or([1; 3], |d| d.volume.dimensions);
        let dimensions = original.map(|n| n.min(limit).max(1) as u32);
        let scale: [f64; 3] = std::array::from_fn(|a| {
            if dimensions[a] > 1 {
                (original[a] - 1) as f64 / (dimensions[a] - 1) as f64
            } else {
                1.0
            }
        });
        let from_world = dataset.map_or(DMat4::IDENTITY, |d| {
            DMat4::from_scale(DVec3::from_array(scale.map(|s| 1.0 / s))) * d.affine.inverse()
        });
        let count = dimensions.iter().map(|&n| n as usize).product::<usize>();
        let mut bytes = Vec::with_capacity(count * 8);
        for k in 0..dimensions[2] {
            for j in 0..dimensions[1] {
                for i in 0..dimensions[0] {
                    let value = dataset.and_then(|d| {
                        if original == dimensions.map(|n| n as usize) {
                            d.volume
                                .sample(i as usize, j as usize, k as usize)
                                .filter(|v| v.is_finite())
                        } else {
                            sample(
                                &d.volume,
                                DVec3::new(
                                    i as f64 * scale[0],
                                    j as f64 * scale[1],
                                    k as f64 * scale[2],
                                ),
                            )
                        }
                    });
                    bytes.extend_from_slice(&value.unwrap_or(0.0).to_le_bytes());
                    bytes.extend_from_slice(
                        &(if value.is_some() { 1.0_f32 } else { 0.0_f32 }).to_le_bytes(),
                    );
                }
            }
        }
        Self {
            dimensions,
            from_world,
            bytes,
        }
    }
}
impl VolumeTexture {
    pub fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        dataset: Option<&Dataset>,
    ) -> Result<Self> {
        Self::from_prepared(
            device,
            queue,
            PreparedVolume::new(dataset, device.limits().max_texture_dimension_3d as usize),
        )
    }
    pub fn from_prepared(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        prepared: PreparedVolume,
    ) -> Result<Self> {
        let PreparedVolume {
            dimensions,
            from_world,
            bytes,
        } = prepared;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("alignment scalar and validity"),
            size: wgpu::Extent3d {
                width: dimensions[0],
                height: dimensions[1],
                depth_or_array_layers: dimensions[2],
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rg32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(dimensions[0] * 8),
                rows_per_image: Some(dimensions[1]),
            },
            texture.size(),
        );
        let view = texture.create_view(&Default::default());
        Ok(Self {
            view,
            from_world,
            _texture: texture,
        })
    }
}

/// Orthographic physical plane, shared with hit testing and orientation labels.
#[derive(Clone, Copy)]
pub struct View {
    pub center: DVec3,
    pub right: DVec3,
    pub up: DVec3,
    pub forward: DVec3,
    pub half_width: f64,
    pub half_height: f64,
    pub depth: f64,
    pub slice: bool,
}
impl View {
    pub fn point(&self, uv: [f64; 2]) -> DVec3 {
        self.center + self.right * (uv[0] * self.half_width) + self.up * (uv[1] * self.half_height)
    }
    pub fn project(&self, p: DVec3) -> [f64; 2] {
        let d = p - self.center;
        [
            d.dot(self.right) / self.half_width,
            d.dot(self.up) / self.half_height,
        ]
    }
}

pub struct Target {
    pub _texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub id: egui::TextureId,
    pub size: [u32; 2],
    uniform: wgpu::Buffer,
    last_params: std::cell::RefCell<Vec<u8>>,
}
impl Target {
    pub fn new(device: &wgpu::Device, renderer: &mut egui_wgpu::Renderer, size: [u32; 2]) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("alignment view image"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let id = renderer.register_native_texture(device, &view, wgpu::FilterMode::Linear);
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("alignment view parameters"),
            contents: &[0; 272],
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        Self {
            _texture: texture,
            view,
            id,
            size,
            uniform,
            last_params: std::cell::RefCell::new(Vec::new()),
        }
    }
}

pub struct Renderer {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    pub volumes: [VolumeTexture; 2],
}
impl Renderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Self> {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("alignment layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1),
                texture_entry(2),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("alignment ray casting and reslicing"),
            source: wgpu::ShaderSource::Wgsl(include_str!("volume.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("alignment pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("alignment volume pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self {
            layout,
            pipeline,
            volumes: [
                VolumeTexture::upload(device, queue, None)?,
                VolumeTexture::upload(device, queue, None)?,
            ],
        })
    }
    // Keep device, queue, command encoder and scientific state explicit: none
    // of these resources is owned by an individual image target.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &Target,
        session: &Session,
        view: View,
        interactive: bool,
    ) {
        let mut floats = Vec::with_capacity(68);
        floats.extend(self.volumes[0].from_world.as_mat4().to_cols_array());
        floats.extend(
            (self.volumes[1].from_world * session.transform().inverse())
                .as_mat4()
                .to_cols_array(),
        );
        let mut vector = |v: DVec3, w: f64| {
            floats.extend([v.x as f32, v.y as f32, v.z as f32, w as f32]);
        };
        vector(view.center, 0.0);
        vector(view.right, view.half_width);
        vector(view.up, view.half_height);
        vector(view.forward, view.depth);
        for i in 0..2 {
            let range = session.datasets[i].as_ref().map_or([0.0, 1.0], |d| d.range);
            floats.extend([
                range[0],
                range[1],
                if session.visible[i] && session.datasets[i].is_some() {
                    session.opacity[i]
                } else {
                    0.0
                },
                session.threshold[i],
            ]);
        }
        floats.extend([
            if view.slice { 1.0 } else { 0.0 },
            match session.display {
                Display::Blend => 0.0,
                Display::Edges => 1.0,
                Display::Checkerboard => 2.0,
            },
            session.blend,
            if interactive { 160.0 } else { 512.0 },
        ]);
        floats.extend([target.size[0] as f32, target.size[1] as f32, 0.0, 0.0]);
        floats.extend(session.epi_color());
        floats.push(0.0);
        let bytes: Vec<u8> = floats.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut key = bytes.clone();
        key.extend_from_slice(&session.revision.to_le_bytes());
        if *target.last_params.borrow() == key {
            return;
        }
        *target.last_params.borrow_mut() = key;
        if view.slice
            && session
                .datasets
                .iter()
                .flatten()
                .any(|d| d.volume.dimensions.iter().any(|&n| n > 256))
        {
            // Display downsampling is for 3D only. Fine reslices always sample
            // the immutable native-resolution images, with bounded 2D work.
            let pixels = native_slice(session, view, target.size);
            queue.write_texture(
                target._texture.as_image_copy(),
                &pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.size[0] * 4),
                    rows_per_image: Some(target.size[1]),
                },
                target._texture.size(),
            );
            return;
        }
        queue.write_buffer(&target.uniform, 0, &bytes);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("alignment view bindings"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: target.uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.volumes[0].view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.volumes[1].view),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("alignment scientific image"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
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
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}
fn native_slice(session: &Session, view: View, size: [u32; 2]) -> Vec<u8> {
    let matrices: [DMat4; 2] = std::array::from_fn(|i| {
        session.datasets[i].as_ref().map_or(DMat4::IDENTITY, |d| {
            d.affine.inverse()
                * if i == 1 {
                    session.transform().inverse()
                } else {
                    DMat4::IDENTITY
                }
        })
    });
    let intensity = |i: usize, x: DVec3| -> Option<f32> {
        if !session.visible[i] || session.opacity[i] <= 0.0 {
            return None;
        }
        let d = session.datasets[i].as_ref()?;
        sample(&d.volume, matrices[i].transform_point3(x))
            .map(|v| ((v - d.range[0]) / (d.range[1] - d.range[0]).max(1e-6)).clamp(0.0, 1.0))
    };
    let tint = glam::Vec3::from_array(session.epi_color());
    let mut pixels = Vec::with_capacity((size[0] * size[1] * 4) as usize);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let point = view.point([
                2.0 * (x as f64 + 0.5) / size[0] as f64 - 1.0,
                1.0 - 2.0 * (y as f64 + 0.5) / size[1] as f64,
            ]);
            let mut color = glam::Vec3::splat(intensity(0, point).unwrap_or(0.0));
            if let Some(m) = intensity(1, point) {
                match session.display {
                    Display::Blend => color = color.lerp(tint * m, session.blend),
                    Display::Checkerboard => {
                        if (x / 24 + y / 24) % 2 == 0 {
                            color = tint * m;
                        }
                    }
                    Display::Edges => {
                        let dx = (m - intensity(
                            1,
                            point + view.right * (2.0 * view.half_width / size[0] as f64),
                        )
                        .unwrap_or(0.0))
                        .abs();
                        let dy = (m - intensity(
                            1,
                            point + view.up * (2.0 * view.half_height / size[1] as f64),
                        )
                        .unwrap_or(0.0))
                        .abs();
                        color = color.lerp(tint, ((dx + dy) * 4.0).clamp(0.0, 1.0));
                    }
                }
            }
            pixels.extend(color.to_array().map(|v| (v * 255.0).round() as u8));
            pixels.push(255);
        }
    }
    pixels
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D3,
            multisampled: false,
        },
        count: None,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{
        surface::{SurfaceTransform, VolumeSpace},
        volume::Volume,
    };
    pub async fn device() -> (wgpu::Device, wgpu::Queue) {
        let instance = wgpu::Instance::default();
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                apply_limit_buckets: false,
                ..Default::default()
            })
            .await
            .expect("GPU adapter required for this explicitly requested test");
        adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap()
    }
    pub fn read_image(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
    ) -> image::RgbaImage {
        let width = texture.width();
        let height = texture.height();
        let row = (width * 4).div_ceil(256) * 256;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("alignment readback"),
            size: (row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(height),
                },
            },
            texture.size(),
        );
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(30)),
            })
            .unwrap();
        rx.recv().unwrap().unwrap();
        let mapped = buffer.slice(..).get_mapped_range().unwrap();
        let data: Vec<u8> = mapped
            .chunks(row as usize)
            .flat_map(|r| r[..width as usize * 4].iter().copied())
            .collect();
        drop(mapped);
        buffer.unmap();
        image::RgbaImage::from_raw(width, height, data).unwrap()
    }
    #[test]
    fn native_slice_keeps_detail_above_the_3d_texture_limit() {
        let dims = [513, 3, 3];
        let mut data = vec![0.0; 513 * 3 * 3];
        data[257 + 513 * (1 + 3)] = 1.0;
        let volume = Volume {
            dimensions: dims,
            data,
            space: VolumeSpace::new(dims, SurfaceTransform::identity()).unwrap(),
            min_value: 0.0,
            max_value: 1.0,
        };
        let mut dataset = Dataset::new("high_resolution".into(), 0, volume);
        dataset.range = [0.0, 1.0];
        let mut session = Session::default();
        session.set_dataset(super::super::session::Role::Moving, dataset);
        session.blend = 1.0;
        let view = View {
            center: DVec3::new(257.0, 1.0, 1.0),
            right: DVec3::X,
            up: DVec3::Y,
            forward: DVec3::Z,
            half_width: 0.1,
            half_height: 0.1,
            depth: 1.0,
            slice: true,
        };
        assert_eq!(native_slice(&session, view, [1, 1]), [255, 166, 46, 255]);
        let mut result = super::super::session::tests::candidate(&session);
        result.pose = session.pose;
        session.refinement.outcome = Some(result);
        session.compare_refinement(false);
        assert_eq!(native_slice(&session, view, [1, 1]), [46, 204, 255, 255]);
        session.compare_refinement(true);
        assert_eq!(native_slice(&session, view, [1, 1]), [255, 166, 46, 255]);
    }

    #[test]
    #[ignore = "requires a graphics adapter; run explicitly for alignment changes"]
    fn gpu_reslices_match_cpu_under_oblique_geometry_and_moving_transform() {
        let (device, queue) = pollster::block_on(device());
        let mut renderer = Renderer::new(&device, &queue).unwrap();
        let mut egui =
            egui_wgpu::Renderer::new(&device, wgpu::TextureFormat::Rgba8Unorm, Default::default());
        let target = Target::new(&device, &mut egui, [64, 64]);
        let affine = DMat4::from_translation(DVec3::new(12.0, -8.0, 20.0))
            * DMat4::from_rotation_y(0.27)
            * DMat4::from_scale(DVec3::new(1.0, 1.5, 2.0));
        let dims = [24, 28, 20];
        let data = (0..dims.iter().product())
            .map(|i| (i % 24 + 2 * (i / 24 % 28) + 3 * (i / (24 * 28))) as f32)
            .collect();
        let volume = Volume {
            dimensions: dims,
            data,
            space: VolumeSpace::new(
                dims,
                SurfaceTransform::from_matrix(affine.as_mat4().to_cols_array_2d()),
            )
            .unwrap(),
            min_value: 0.0,
            max_value: 150.0,
        };
        let mut session = Session::default();
        let mut dataset = Dataset::new("synthetic".into(), 0, volume);
        dataset.range = [0.0, 150.0];
        renderer.volumes[1] = VolumeTexture::upload(&device, &queue, Some(&dataset)).unwrap();
        session.set_dataset(super::super::session::Role::Moving, dataset);
        session.blend = 1.0;
        session.pose = super::super::session::Pose {
            shift: [5.0, -3.0, 2.0],
            angles: [8.0, -11.0, 17.0],
        };
        session.crosshair = session.transform().transform_point3(session.pivot);
        // Keep geometry identical so the second pass tests color-only cache invalidation.
        let mut result = super::super::session::tests::candidate(&session);
        result.pose = session.pose;
        session.refinement.outcome = Some(result);
        for after in [false, true] {
            session.compare_refinement(after);
            for plane in super::super::session::Plane::ALL {
                let (right, up, forward) = plane.axes();
                let view = View {
                    center: session.crosshair,
                    right,
                    up,
                    forward,
                    half_width: 35.0,
                    half_height: 35.0,
                    depth: 100.0,
                    slice: true,
                };
                let mut encoder = device.create_command_encoder(&Default::default());
                renderer.render(
                    &device,
                    &queue,
                    &mut encoder,
                    &target,
                    &session,
                    view,
                    false,
                );
                queue.submit([encoder.finish()]);
                let image = read_image(&device, &queue, &target._texture);
                let dataset = session.datasets[1].as_ref().unwrap();
                let inv = dataset.affine.inverse() * session.transform().inverse();
                let mut valid = 0;
                let mut outside = 0;
                for y in (2..62).step_by(5) {
                    for x in (2..62).step_by(5) {
                        let world = view.point([
                            2.0 * (x as f64 + 0.5) / 64.0 - 1.0,
                            1.0 - 2.0 * (y as f64 + 0.5) / 64.0,
                        ]);
                        let scalar = sample(&dataset.volume, inv.transform_point3(world));
                        let expected = scalar.unwrap_or(0.0) / 150.0;
                        for (channel, tint) in session.epi_color().into_iter().enumerate() {
                            let actual = image.get_pixel(x, y).0[channel] as f32 / 255.0;
                            assert!(
                                (actual - expected * tint).abs() < 0.012,
                                "{plane:?} after={after} channel={channel} at {x},{y}: expected {}, got {actual}",
                                expected * tint
                            );
                        }
                        if scalar.is_some() {
                            valid += 1;
                        } else {
                            outside += 1;
                        }
                    }
                }
                assert!(valid > 10 && outside > 10);
            }
        }
        let view = View {
            center: session.crosshair,
            right: DVec3::X,
            up: DVec3::Z,
            forward: DVec3::Y,
            half_width: 35.0,
            half_height: 35.0,
            depth: 100.0,
            slice: false,
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render(
            &device,
            &queue,
            &mut encoder,
            &target,
            &session,
            view,
            false,
        );
        queue.submit([encoder.finish()]);
        let image = read_image(&device, &queue, &target._texture);
        assert!(image.pixels().any(|p| p.0[0] > 100));
        assert!(image.pixels().any(|p| p.0[0] < 10));
    }
}
