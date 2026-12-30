//! Phira screen effects over the stage (D796): the frame up to the stage is drawn into a texture, each effect
//! reads the last picture and writes the next, and the last one writes into the frame.

use urg_client::screen::{PARAMS, Pass, Preset};
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutEntry,
    BindingResource, BindingType, Buffer, BufferBindingType, BufferDescriptor, BufferUsages, ColorTargetState,
    ColorWrites, CommandEncoder, Device, Extent3d, FragmentState, LoadOp, Operations, PipelineLayoutDescriptor, Queue,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor, Sampler,
    SamplerDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages, StoreOp, Texture, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages, TextureView, VertexState,
};

/// Uniform blocks start at multiples of this many bytes, the largest offset alignment WebGPU allows a device.
const BLOCK: u64 = 256;
/// The most effects drawn in one frame. A chart rarely overlaps more than a few.
pub const MAX_PASSES: usize = 16;
/// Phira's sizes in pixels are for a screen of this height.
const PHIRA_HEIGHT: f32 = 1080.0;

struct Targets {
    size: [u32; 2],
    views: [TextureView; 2],
    reads: [BindGroup; 2],
    _textures: [Texture; 2],
}

/// What the scene asks the screen effects to cover.
pub struct Request<'a> {
    /// The stage in target pixels.
    pub area: [f32; 4],
    /// Chart time, the shaders' `time`.
    pub time: f32,
    /// The effects, in order.
    pub passes: &'a [Pass],
}

pub struct ScreenPainter {
    pipeline: RenderPipeline,
    layout: BindGroupLayout,
    sampler: Sampler,
    uniforms: Buffer,
    format: TextureFormat,
    targets: Option<Targets>,
    count: usize,
}

impl ScreenPainter {
    pub fn new(device: &Device, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("URG screen effects"),
            source: ShaderSource::Wgsl(include_str!("screen.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("screen effect"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(64),
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("screen effect"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("screen effect"),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(ColorTargetState {
                    format,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
            }),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("screen effect"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer(&BufferDescriptor {
            label: Some("screen effects"),
            size: BLOCK * MAX_PASSES as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            layout,
            sampler,
            uniforms,
            format,
            targets: None,
            count: 0,
        }
    }

    /// Bytes kept for the two pictures and the uniforms.
    pub fn retained_bytes(&self) -> u64 {
        let pictures = self.targets.as_ref().map_or(0, |targets| {
            2 * u64::from(targets.size[0]) * u64::from(targets.size[1]) * 4
        });
        self.uniforms.size() + pictures
    }

    /// Get ready to draw `request` over a frame of `size` pixels. Returns the picture to draw the stage into, or
    /// `None` when there is nothing to draw, so the frame is drawn as usual.
    pub fn prepare(
        &mut self,
        device: &Device,
        queue: &Queue,
        size: [u32; 2],
        request: Option<Request<'_>>,
    ) -> Option<&TextureView> {
        self.count = 0;
        let request = request.filter(|request| !request.passes.is_empty())?;
        let [x, y, w, h] = request.area;
        if !(w >= 1.0 && h >= 1.0 && x.is_finite() && y.is_finite()) {
            return None;
        }
        if self.targets.as_ref().is_none_or(|targets| targets.size != size) {
            self.targets = Some(self.targets(device, size));
        }
        let srgb = if self.format.is_srgb() { 1.0 } else { 0.0 };
        let scale = h / PHIRA_HEIGHT;
        let passes = &request.passes[..request.passes.len().min(MAX_PASSES)];
        let mut bytes = vec![0u8; passes.len() * BLOCK as usize];
        for (pass, block) in passes.iter().zip(bytes.chunks_exact_mut(BLOCK as usize)) {
            let kind = Preset::ALL
                .iter()
                .position(|preset| *preset == pass.preset)
                .unwrap_or(0) as f32;
            let mut values = [0.0f32; 8 + PARAMS];
            values[..8].copy_from_slice(&[x, y, w, h, request.time, srgb, kind, scale]);
            values[8..].copy_from_slice(&pass.params);
            block[..values.len() * 4].copy_from_slice(bytemuck::cast_slice(&values));
        }
        queue.write_buffer(&self.uniforms, 0, &bytes);
        self.count = passes.len();
        self.targets.as_ref().map(|targets| &targets.views[0])
    }

    fn targets(&self, device: &Device, size: [u32; 2]) -> Targets {
        let make = || {
            device.create_texture(&TextureDescriptor {
                label: Some("screen effect picture"),
                size: Extent3d {
                    width: size[0].max(1),
                    height: size[1].max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: self.format,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let textures = [make(), make()];
        let views = [0, 1].map(|index| textures[index].create_view(&Default::default()));
        let reads = [0, 1].map(|index| {
            device.create_bind_group(&BindGroupDescriptor {
                label: Some("screen effect"),
                layout: &self.layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.uniforms,
                            offset: 0,
                            size: wgpu::BufferSize::new(64),
                        }),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::TextureView(&views[index]),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        });
        Targets {
            size,
            views,
            reads,
            _textures: textures,
        }
    }

    /// Run the prepared effects, the last one into `frame`.
    pub fn run(&self, encoder: &mut CommandEncoder, frame: &TextureView) {
        let Some(targets) = &self.targets else { return };
        for index in 0..self.count {
            let read = index % 2;
            let target = if index + 1 == self.count {
                frame
            } else {
                &targets.views[1 - read]
            };
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("screen effect"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &targets.reads[read], &[(index as u64 * BLOCK) as u32]);
            pass.draw(0..3, 0..1);
        }
    }
}
