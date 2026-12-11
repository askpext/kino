use anyhow::Result;
use image::RgbaImage;
use std::collections::HashMap;
use wgpu::util::DeviceExt;
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    canvas: [f32; 4],
    pose: [f32; 4],
    grade: [f32; 4],
    uv_rect: [f32; 4],
    mask_rect: [f32; 4],
    mask_params: [f32; 4],
    key_color: [f32; 4],
    key_params: [f32; 4],
}
pub struct LayerInput<'a> {
    pub size: Option<(f32, f32)>,
    pub uv_rect: [f32; 4],
    pub mask_rect: [f32; 4],
    pub mask_params: [f32; 4],
    pub key_color: [f32; 4],
    pub key_params: [f32; 4],
    pub image: &'a RgbaImage,
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub rotation_deg: f32,
    pub opacity: f32,
    pub radius: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
}
impl<'a> LayerInput<'a> {
    pub fn plain(image: &'a RgbaImage) -> Self {
        Self {
            size: None,
            uv_rect: [0., 0., 1., 1.],
            mask_rect: [0.5, 0.5, 1., 1.],
            mask_params: [0.; 4],
            key_color: [0.; 4],
            key_params: [0.; 4],
            image,
            x: 0.5,
            y: 0.5,
            scale: 1.0,
            rotation_deg: 0.0,
            opacity: 1.0,
            radius: 0.0,
            brightness: 0.0,
            contrast: 1.0,
            saturation: 1.0,
        }
    }
}
struct CachedTexture {
    view: wgpu::TextureView,
    bytes: usize,
    used: u64,
}
pub struct PreparedScene {
    groups: Vec<wgpu::BindGroup>,
}
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_info: wgpu::AdapterInfo,
    pub adapters: Vec<serde_json::Value>,
    pub selected_adapter: usize,
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    textures: HashMap<String, CachedTexture>,
    tick: u64,
    target: Option<(u32, u32, wgpu::Texture, wgpu::Buffer)>,
}
impl Gpu {
    pub fn new() -> Result<Self> {
        Self::with_selection(None)
    }
    pub fn with_selection(selection: Option<&str>) -> Result<Self> {
        pollster::block_on(async {
            let instance = wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
            );
            let mut detected = super::enumerate(&instance).await;
            let preferred = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    ..Default::default()
                })
                .await;
            if detected.is_empty() {
                let mut a = preferred;
                if a.is_err() {
                    a = instance
                        .request_adapter(&wgpu::RequestAdapterOptions {
                            force_fallback_adapter: true,
                            ..Default::default()
                        })
                        .await;
                }
                detected.push(a?);
            }
            let adapters = detected
                .iter()
                .enumerate()
                .map(|(n, a)| super::adapter_json(n, &a.get_info()))
                .collect();
            let env = std::env::var("KINO_GPU").ok();
            let selection = selection.or(env.as_deref());
            let selected_adapter = if let Some(s) = selection {
                if let Ok(n) = s.parse::<usize>() {
                    anyhow::ensure!(n < detected.len(), "GPU index {n} is out of range");
                    n
                } else {
                    let matches: Vec<_> = detected
                        .iter()
                        .enumerate()
                        .filter(|(_, a)| {
                            a.get_info().name.to_lowercase().contains(&s.to_lowercase())
                        })
                        .map(|(n, _)| n)
                        .collect();
                    anyhow::ensure!(!matches.is_empty(), "No GPU matches {s}");
                    *matches
                        .iter()
                        .min_by_key(|&&n| super::rank(&detected[n].get_info()))
                        .unwrap()
                }
            } else {
                (0..detected.len())
                    .min_by_key(|&n| super::rank(&detected[n].get_info()))
                    .unwrap()
            };
            let adapter = detected.remove(selected_adapter);
            let adapter_info = adapter.get_info();
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("KINO headless"),
                    required_limits: wgpu::Limits::default(),
                    ..Default::default()
                })
                .await?;
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("KINO composite"),
                source: wgpu::ShaderSource::Wgsl(include_str!("shaders/composite.wgsl").into()),
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("KINO composite"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            Ok(Self {
                device,
                queue,
                adapter_info,
                adapters,
                selected_adapter,
                pipeline,
                sampler,
                textures: HashMap::new(),
                tick: 0,
                target: None,
            })
        })
    }
    fn upload(&mut self, img: &RgbaImage) -> wgpu::TextureView {
        self.tick += 1;
        let key = format!(
            "{}x{}:{}",
            img.width(),
            img.height(),
            blake3::hash(img.as_raw())
        );
        if let Some(c) = self.textures.get_mut(&key) {
            c.used = self.tick;
            return c.view.clone();
        }
        while self.textures.values().map(|c| c.bytes).sum::<usize>() + img.len() > 128 * 1024 * 1024
            && !self.textures.is_empty()
        {
            let oldest = self
                .textures
                .iter()
                .min_by_key(|(_, v)| v.used)
                .unwrap()
                .0
                .clone();
            self.textures.remove(&oldest);
        }
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("source RGBA"),
            size: wgpu::Extent3d {
                width: img.width(),
                height: img.height(),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            texture_binding_view_dimension: None,
            view_formats: &[],
        });
        self.queue.write_texture(
            tex.as_image_copy(),
            img.as_raw(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * img.width()),
                rows_per_image: Some(img.height()),
            },
            tex.size(),
        );
        let view = tex.create_view(&Default::default());
        self.textures.insert(
            key,
            CachedTexture {
                view: view.clone(),
                bytes: img.len(),
                used: self.tick,
            },
        );
        view
    }
    pub fn clear_texture_cache(&mut self) {
        self.textures.clear();
    }
    pub fn prepare(&mut self, width: u32, height: u32, layers: &[LayerInput<'_>]) -> PreparedScene {
        let mut groups = vec![];
        for l in layers {
            let view = self.upload(l.image);
            let fit = (width as f32 / l.image.width() as f32)
                .min(height as f32 / l.image.height() as f32)
                * l.scale;
            let p = Params {
                canvas: [
                    width as f32,
                    height as f32,
                    l.size.map_or(l.image.width() as f32 * fit, |s| s.0),
                    l.size.map_or(l.image.height() as f32 * fit, |s| s.1),
                ],
                pose: [
                    l.x * width as f32,
                    l.y * height as f32,
                    l.rotation_deg.to_radians(),
                    l.opacity,
                ],
                grade: [l.radius, l.brightness, l.contrast, l.saturation],
                uv_rect: l.uv_rect,
                mask_rect: l.mask_rect,
                mask_params: l.mask_params,
                key_color: l.key_color,
                key_params: l.key_params,
            };
            let uniform = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: bytemuck::bytes_of(&p),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            groups.push(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: uniform.as_entire_binding(),
                    },
                ],
            }));
        }
        PreparedScene { groups }
    }
    pub fn composite(
        &mut self,
        width: u32,
        height: u32,
        background: [u8; 4],
        layers: &[LayerInput<'_>],
    ) -> Result<RgbaImage> {
        let scene = self.prepare(width, height, layers);
        self.composite_prepared(width, height, background, &scene)
    }
    pub fn composite_prepared(
        &mut self,
        width: u32,
        height: u32,
        background: [u8; 4],
        scene: &PreparedScene,
    ) -> Result<RgbaImage> {
        anyhow::ensure!(
            width > 0
                && height > 0
                && width <= self.device.limits().max_texture_dimension_2d
                && height <= self.device.limits().max_texture_dimension_2d,
            "Canvas exceeds GPU limits"
        );
        let row = (width * 4).div_ceil(256) * 256;
        if !self
            .target
            .as_ref()
            .is_some_and(|(w, h, _, _)| *w == width && *h == height)
        {
            let target = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("KINO offscreen"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                texture_binding_view_dimension: None,
                view_formats: &[],
            });
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("RGBA readback"),
                size: row as u64 * height as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            self.target = Some((width, height, target, buffer));
        }
        let (_, _, target, buffer) = self.target.as_ref().unwrap();
        let view = target.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("composite layers"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: background[0] as f64 / 255.0,
                            g: background[1] as f64 / 255.0,
                            b: background[2] as f64 / 255.0,
                            a: background[3] as f64 / 255.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            for group in &scene.groups {
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(height),
                },
            },
            target.size(),
        );
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let data = buffer.slice(..).get_mapped_range()?;
        let mut out = RgbaImage::new(width, height);
        for (y, src) in data.chunks(row as usize).enumerate() {
            out.as_mut()[y * width as usize * 4..(y + 1) * width as usize * 4]
                .copy_from_slice(&src[..width as usize * 4]);
        }
        drop(data);
        buffer.unmap();
        // Alpha blending produces premultiplied output; PNG/RGBA callers expect straight alpha.
        for p in out.as_mut().chunks_exact_mut(4) {
            if p[3] > 0 && p[3] < 255 {
                for i in 0..3 {
                    p[i] = (p[i] as u32 * 255 / p[3] as u32).min(255) as u8;
                }
            }
        }
        Ok(out)
    }
}
