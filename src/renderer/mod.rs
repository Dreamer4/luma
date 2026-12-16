//! GPU image rendering: texture residency, incremental uploads and the draw callback.
//!
//! The renderer lives in egui-wgpu's `callback_resources`, so the image is drawn in the
//! same render pass as the UI (UI on top), with a single surface/present.

use crate::image::{Content, Decoded};
use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Upload at most this many bytes per frame so large images never stall the UI thread.
const UPLOAD_BYTES_PER_FRAME: usize = 48 << 20;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    corners01: [f32; 4],
    corners23: [f32; 4],
    viewport: [f32; 4],
    opts: [f32; 4],
    check_a: [f32; 4],
    check_b: [f32; 4],
}

struct Upload {
    decoded: Arc<Decoded>,
    level: usize,
    row: u32,
}

pub struct GpuImage {
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    pub tex_size: (u32, u32),
    bytes: usize,
    last_used: u64,
    upload: Option<Upload>,
}

impl GpuImage {
    pub fn is_ready(&self) -> bool {
        self.upload.is_none()
    }
}

pub struct ImageRenderer {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    linear: wgpu::Sampler,
    mip_pipeline: wgpu::RenderPipeline,
    mip_layout: wgpu::BindGroupLayout,
    mip_sampler: wgpu::Sampler,
    images: HashMap<PathBuf, GpuImage>,
    tick: u64,
    bytes: usize,
    budget: usize,
}

impl ImageRenderer {
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat, budget_bytes: usize) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("luma image shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("image.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("luma image layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("luma image pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("luma image pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("luma linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let (mip_pipeline, mip_layout, mip_sampler) = create_mip_pipeline(device);
        Self { pipeline, layout, linear, mip_pipeline, mip_layout, mip_sampler, images: HashMap::new(), tick: 0, bytes: 0, budget: budget_bytes }
    }

    pub fn set_budget(&mut self, bytes: usize) {
        self.budget = bytes;
    }

    pub fn vram_bytes(&self) -> usize {
        self.bytes
    }

    pub fn image_count(&self) -> usize {
        self.images.len()
    }

    pub fn contains(&self, key: &Path) -> bool {
        self.images.contains_key(key)
    }

    pub fn is_ready(&self, key: &Path) -> bool {
        self.images.get(key).map(|i| i.is_ready()).unwrap_or(false)
    }

    pub fn has_pending_uploads(&self) -> bool {
        self.images.values().any(|i| i.upload.is_some())
    }

    pub fn touch(&mut self, key: &Path) {
        self.tick += 1;
        let t = self.tick;
        if let Some(i) = self.images.get_mut(key) {
            i.last_used = t;
        }
    }

    /// Create the GPU texture for `decoded`; pixel data is streamed in by `pump_uploads`.
    pub fn begin_upload(&mut self, device: &wgpu::Device, key: PathBuf, decoded: Arc<Decoded>) {
        if self.images.contains_key(&key) {
            self.remove(&key);
        }
        let (w, h) = (decoded.tex_width, decoded.tex_height);
        let mips = decoded.mip_count();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("luma image"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("luma image params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("luma image bind group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.linear) },
            ],
        });
        let bytes = match &decoded.content {
            // Animated images only keep one frame resident on the GPU.
            Content::Animated { .. } => (w as usize) * (h as usize) * 4,
            // Base level plus the generated chain (about one third more).
            Content::Still { .. } => (w as usize) * (h as usize) * 4 * 4 / 3,
        };
        self.tick += 1;
        self.bytes += bytes;
        self.images.insert(
            key,
            GpuImage {
                texture,
                bind_group,
                uniform,
                tex_size: (w, h),
                bytes,
                last_used: self.tick,
                upload: Some(Upload { decoded, level: 0, row: 0 }),
            },
        );
    }

    /// Stream pending pixel data to the GPU, bounded per call. Returns true if work remains.
    pub fn pump_uploads(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        let mut budget = UPLOAD_BYTES_PER_FRAME;
        // Most recently requested images first (the one the user is waiting for).
        let mut keys: Vec<_> = self
            .images
            .iter()
            .filter(|(_, i)| i.upload.is_some())
            .map(|(k, i)| (k.clone(), i.last_used))
            .collect();
        keys.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
        for (key, _) in keys {
            if budget == 0 {
                break;
            }
            let Some(img) = self.images.get_mut(&key) else { continue };
            let Some(up) = img.upload.as_mut() else { continue };
            let decoded = up.decoded.clone();
            match &decoded.content {
                Content::Animated { frames } => {
                    write_region(queue, &img.texture, 0, 0, decoded.tex_width, decoded.tex_height, &frames[0].rgba);
                    img.upload = None;
                }
                Content::Still { mips } => {
                    while up.level < mips.len() && budget > 0 {
                        let lw = (decoded.tex_width >> up.level).max(1);
                        let lh = (decoded.tex_height >> up.level).max(1);
                        let row_bytes = lw as usize * 4;
                        let rows_left = lh - up.row;
                        let rows = ((budget / row_bytes) as u32).clamp(1, rows_left);
                        let start = up.row as usize * row_bytes;
                        let end = start + rows as usize * row_bytes;
                        write_region(queue, &img.texture, up.level as u32, up.row, lw, rows, &mips[up.level][start..end]);
                        budget = budget.saturating_sub(rows as usize * row_bytes);
                        up.row += rows;
                        if up.row >= lh {
                            up.level += 1;
                            up.row = 0;
                        }
                    }
                    if up.level >= mips.len() {
                        img.upload = None;
                        let total = decoded.mip_count() as usize;
                        if total > mips.len() {
                            generate_mips(device, queue, &self.mip_pipeline, &self.mip_layout, &self.mip_sampler, &img.texture, total as u32);
                        }
                    }
                }
            }
        }
        self.has_pending_uploads()
    }

    /// Replace the pixels of an animated image with another frame (level 0, whole texture).
    pub fn write_frame(&self, queue: &wgpu::Queue, key: &Path, rgba: &[u8]) {
        if let Some(i) = self.images.get(key) {
            write_region(queue, &i.texture, 0, 0, i.tex_size.0, i.tex_size.1, rgba);
        }
    }

    pub fn remove(&mut self, key: &Path) {
        if let Some(i) = self.images.remove(key) {
            self.bytes -= i.bytes;
            i.texture.destroy();
        }
    }

    /// Evict least-recently-used images until within budget, never touching `pinned`.
    pub fn evict(&mut self, pinned: &[&Path]) {
        while self.bytes > self.budget {
            let victim = self
                .images
                .iter()
                .filter(|(k, _)| !pinned.iter().any(|p| *p == k.as_path()))
                .min_by_key(|(_, i)| i.last_used)
                .map(|(k, _)| k.clone());
            match victim {
                Some(k) => self.remove(&k),
                None => break,
            }
        }
    }

    pub fn clear(&mut self) {
        let keys: Vec<_> = self.images.keys().cloned().collect();
        for k in keys {
            self.remove(&k);
        }
    }
}

fn write_region(queue: &wgpu::Queue, tex: &wgpu::Texture, level: u32, y: u32, w: u32, rows: u32, data: &[u8]) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: tex,
            mip_level: level,
            origin: wgpu::Origin3d { x: 0, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(rows) },
        wgpu::Extent3d { width: w, height: rows, depth_or_array_layers: 1 },
    );
}

/// Everything the shader needs to draw the current image for one frame.
#[derive(Clone)]
pub struct ImageCallback {
    pub key: PathBuf,
    /// Screen corners TL, TR, BL, BR of the source image, in physical pixels.
    pub corners: [[f32; 2]; 4],
    pub viewport: [f32; 2],
    /// Screen pixels per texel (used to choose minification vs magnification filtering).
    pub scale: f32,
    /// 0 nearest, 1 linear, 2 smooth.
    pub mode: u32,
    /// Checkerboard cell size in physical pixels (0 disables) and the two colors.
    pub checker: (f32, [f32; 3], [f32; 3]),
}

impl CallbackTrait for ImageCallback {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(r) = resources.get::<ImageRenderer>() {
            if let Some(img) = r.images.get(&self.key) {
                let c = &self.corners;
                let params = Params {
                    corners01: [c[0][0], c[0][1], c[1][0], c[1][1]],
                    corners23: [c[2][0], c[2][1], c[3][0], c[3][1]],
                    viewport: [self.viewport[0], self.viewport[1], img.tex_size.0 as f32, img.tex_size.1 as f32],
                    opts: [self.mode as f32, self.scale, self.checker.0, 0.0],
                    check_a: [self.checker.1[0], self.checker.1[1], self.checker.1[2], 1.0],
                    check_b: [self.checker.2[0], self.checker.2[1], self.checker.2[2], 1.0],
                };
                queue.write_buffer(&img.uniform, 0, bytemuck::bytes_of(&params));
            }
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let Some(r) = resources.get::<ImageRenderer>() else { return };
        let Some(img) = r.images.get(&self.key) else { return };
        if !img.is_ready() {
            return;
        }
        pass.set_pipeline(&r.pipeline);
        pass.set_bind_group(0, &img.bind_group, &[]);
        pass.draw(0..4, 0..1);
    }
}

fn create_mip_pipeline(device: &wgpu::Device) -> (wgpu::RenderPipeline, wgpu::BindGroupLayout, wgpu::Sampler) {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("luma mip shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("mips.wgsl").into()),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("luma mip layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("luma mip pipeline layout"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("luma mip pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("luma mip sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    (pipeline, layout, sampler)
}

/// Fill mip levels 1..count from level 0 on the GPU (one tiny render pass per level).
fn generate_mips(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::RenderPipeline,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    texture: &wgpu::Texture,
    count: u32,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("luma mips") });
    for level in 1..count {
        let view_of = |l: u32| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: l,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let (src, dst) = (view_of(level - 1), view_of(level));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("luma mip bind group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&src) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("luma mip pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &dst,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
    queue.submit([encoder.finish()]);
}
