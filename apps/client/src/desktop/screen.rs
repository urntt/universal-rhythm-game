//! Phira screen effects over the stage (D796): the frame up to the stage is drawn into a texture, each effect
//! reads the last picture and writes the next, and the last one writes into the frame. A package's own shader
//! (D802) is checked with naga before it becomes a pipeline, and a pipeline wgpu refuses is left out.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use urg_client::screen::custom::{FIRST_PARAM, SLOTS};
use urg_client::screen::{PARAMS, Pass};
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutEntry,
    BindingResource, BindingType, Buffer, BufferBindingType, BufferDescriptor, BufferUsages, ColorTargetState,
    ColorWrites, CommandEncoder, Device, Extent3d, FragmentState, LoadOp, Operations, PipelineLayoutDescriptor, Queue,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor, Sampler,
    SamplerDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages, StoreOp, Texture, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages, TextureView, VertexState,
};

/// Uniform blocks start at multiples of 256 bytes, the largest offset alignment WebGPU allows a device. A package
/// shader reads [`SLOTS`] four-number slots.
const BLOCK: u64 = 512;
const SLOT_BYTES: u64 = SLOTS as u64 * 16;
/// Package shaders kept compiled. A chart rarely brings more than a few.
const MAX_PROGRAMS: usize = 32;
/// At most sixteen chart effects, followed by one optional player hue rotation.
const MAX_CHART_PASSES: usize = 16;
const MAX_PASSES: usize = MAX_CHART_PASSES + 1;
/// Phira's sizes in pixels are for a screen of this height.
const PHIRA_HEIGHT: f32 = 1080.0;

struct Targets {
    size: [u32; 2],
    views: [TextureView; 2],
    reads: [BindGroup; 2],
    custom_reads: [BindGroup; 2],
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
    /// The desktop text of each package shader a pass names, or `None` where it was refused.
    pub programs: &'a [Option<String>],
}

struct Custom {
    layout: BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    vertex: wgpu::ShaderModule,
    // By desktop text, so the same shader in another chart is compiled once.
    pipelines: HashMap<String, Option<RenderPipeline>>,
}

pub struct ScreenPainter {
    pipeline: RenderPipeline,
    layout: BindGroupLayout,
    sampler: Sampler,
    uniforms: Buffer,
    format: TextureFormat,
    targets: Option<Targets>,
    custom: Custom,
    // The pipeline of each prepared pass: `None` for a built-in effect.
    plan: Vec<Option<String>>,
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
        let custom = Custom::new(device);
        Self {
            pipeline,
            layout,
            sampler,
            uniforms,
            format,
            targets: None,
            custom,
            plan: Vec::new(),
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
        self.plan.clear();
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
        // Make room for the frame's package shaders before compiling any, so a later pass can't evict the
        // pipeline of an earlier one in the same frame.
        let wanted: HashSet<&str> = request
            .passes
            .iter()
            .filter_map(|pass| match pass {
                Pass::Custom { program, .. } => request.programs.get(*program)?.as_deref(),
                Pass::Preset { .. } | Pass::Rainbow(_) => None,
            })
            .collect();
        make_room(&mut self.custom.pipelines, &wanted);
        let mut blocks = Vec::new();
        for pass in request.passes {
            if blocks.len() == MAX_PASSES {
                break;
            }
            if blocks.len() >= MAX_CHART_PASSES && !matches!(pass, Pass::Rainbow(_)) {
                continue;
            }
            let mut block = [0u8; BLOCK as usize];
            match pass {
                Pass::Preset { .. } | Pass::Rainbow(_) => {
                    let Some((kind, params)) = pass.packed() else { continue };
                    let mut values = [0.0f32; 8 + PARAMS];
                    values[..8].copy_from_slice(&[x, y, w, h, request.time, srgb, kind as f32, scale]);
                    values[8..].copy_from_slice(&params);
                    block[..values.len() * 4].copy_from_slice(bytemuck::cast_slice(&values));
                    self.plan.push(None);
                }
                Pass::Custom { program, values } => {
                    let Some(Some(text)) = request.programs.get(*program) else {
                        continue;
                    };
                    if !self.custom.ready(device, self.format, text) {
                        continue;
                    }
                    let [width, height] = size.map(|n| n.max(1) as f32);
                    let mut slots = [[0.0f32; 4]; SLOTS];
                    slots[0] = [w, h, request.time, srgb];
                    // GL's view of the stage: from its bottom left corner, up.
                    slots[1] = [x / width, (y + h) / height, w / width, -h / height];
                    slots[2] = [x, y + h, width, height];
                    for (slot, value) in slots[FIRST_PARAM..].iter_mut().zip(values) {
                        *slot = *value;
                    }
                    block[..SLOT_BYTES as usize].copy_from_slice(bytemuck::cast_slice(slots.as_flattened()));
                    self.plan.push(Some(text.clone()));
                }
            }
            blocks.push(block);
        }
        if blocks.is_empty() {
            return None;
        }
        queue.write_buffer(&self.uniforms, 0, blocks.as_flattened());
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
        let custom_reads = [0, 1].map(|index| {
            device.create_bind_group(&BindGroupDescriptor {
                label: Some("package screen effect"),
                layout: &self.custom.layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.uniforms,
                            offset: 0,
                            size: wgpu::BufferSize::new(SLOT_BYTES),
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
            custom_reads,
            _textures: textures,
        }
    }

    /// Run the prepared effects, the last one into `frame`.
    pub fn run(&self, encoder: &mut CommandEncoder, frame: &TextureView) {
        let Some(targets) = &self.targets else { return };
        let count = self.plan.len();
        for (index, program) in self.plan.iter().enumerate() {
            let read = index % 2;
            let target = if index + 1 == count {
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
            let offset = [(index as u64 * BLOCK) as u32];
            let custom = program
                .as_ref()
                .and_then(|text| self.custom.pipelines.get(text))
                .and_then(Option::as_ref);
            if let Some(pipeline) = custom {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &targets.custom_reads[read], &offset);
            } else {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &targets.reads[read], &offset);
            }
            pass.draw(0..3, 0..1);
        }
    }
}

// GLSL like the package shaders, so naga gives `uv` the same interpolation at both ends.
const CUSTOM_VERTEX: &str = "#version 450
layout(set = 0, binding = 0, std140) uniform UrgParams { vec4 urg_p[32]; };
layout(location = 0) out vec2 urg_uv;
void main() {
    vec2 corner = vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2));
    vec2 clip = corner * 2.0 - 1.0;
    vec2 pixel = vec2((clip.x * 0.5 + 0.5) * urg_p[2].z, (0.5 - clip.y * 0.5) * urg_p[2].w);
    // GL's uv: from the stage's bottom left corner, up.
    urg_uv = vec2((pixel.x - urg_p[2].x) / urg_p[0].x, (urg_p[2].y - pixel.y) / urg_p[0].y);
    gl_Position = vec4(clip, 0.0, 1.0);
}
";

impl Custom {
    fn new(device: &Device) -> Self {
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("package screen effect"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX_FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(SLOT_BYTES),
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
            label: Some("package screen effect"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let vertex = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("package screen effect"),
            source: ShaderSource::Glsl {
                shader: CUSTOM_VERTEX.into(),
                stage: naga::ShaderStage::Vertex,
                defines: Default::default(),
            },
        });
        Self {
            layout,
            pipeline_layout,
            vertex,
            pipelines: HashMap::new(),
        }
    }

    // Whether the shader with this desktop text has a pipeline, compiling it on first use.
    fn ready(&mut self, device: &Device, format: TextureFormat, text: &str) -> bool {
        if !self.pipelines.contains_key(text) {
            let pipeline = self.compile(device, format, text);
            self.pipelines.insert(text.to_owned(), pipeline);
        }
        self.pipelines.get(text).is_some_and(Option::is_some)
    }

    fn compile(&self, device: &Device, format: TextureFormat, text: &str) -> Option<RenderPipeline> {
        let options = naga::front::glsl::Options::from(naga::ShaderStage::Fragment);
        let module = naga::front::glsl::Frontend::default().parse(&options, text).ok()?;
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
            .validate(&module)
            .ok()?;
        // Errors here would otherwise end the frame loop as a device fault.
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let fragment = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("package screen effect"),
            source: ShaderSource::Naga(Cow::Owned(module)),
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("package screen effect"),
            layout: Some(&self.pipeline_layout),
            vertex: VertexState {
                module: &self.vertex,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &fragment,
                entry_point: Some("main"),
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
        pollster::block_on(device.pop_error_scope())
            .is_none()
            .then_some(pipeline)
    }
}

/// Leaves room for the shaders in `wanted` within [`MAX_PROGRAMS`]. When they don't fit beside the others, only those
/// in `wanted` stay, so every pass of a frame finds its pipeline.
fn make_room<T>(pipelines: &mut HashMap<String, T>, wanted: &HashSet<&str>) {
    let missing = wanted.iter().filter(|text| !pipelines.contains_key(**text)).count();
    if pipelines.len() + missing > MAX_PROGRAMS {
        pipelines.retain(|text, _| wanted.contains(text.as_str()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_shader_cache_keeps_every_shader_the_frame_draws() {
        let mut pipelines: HashMap<String, ()> = (0..MAX_PROGRAMS).map(|index| (format!("old {index}"), ())).collect();
        let wanted = HashSet::from(["old 3", "new"]);
        make_room(&mut pipelines, &wanted);
        assert_eq!(pipelines.len(), 1);
        assert!(pipelines.contains_key("old 3"));
        let wanted = HashSet::from(["old 3"]);
        pipelines.insert("other".to_owned(), ());
        make_room(&mut pipelines, &wanted);
        assert_eq!(pipelines.len(), 2);
    }
}
