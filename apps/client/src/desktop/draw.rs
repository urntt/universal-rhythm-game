//! Upload all shapes and image quads once per frame and replay the layer order in a single pass.

use std::ops::Range;
use std::sync::{Arc, Weak};

use anyhow::{Result, ensure};
use image::RgbaImage;
use urg_renderer::batch::STRIDE;
use wgpu::util::DeviceExt;
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutEntry,
    BindingResource, BindingType, BlendState, Buffer, BufferDescriptor, BufferUsages, ColorTargetState, ColorWrites,
    Device, Extent3d, FragmentState, PipelineLayoutDescriptor, PrimitiveState, PrimitiveTopology, Queue, RenderPass,
    RenderPipeline, RenderPipelineDescriptor, Sampler, SamplerDescriptor, ShaderModule, ShaderModuleDescriptor,
    ShaderSource, ShaderStages, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, VertexBufferLayout,
    VertexState, VertexStepMode,
};

use crate::font::Fonts;
use crate::scene::{Layer, Picture, Rect, Scene};

const STRIDE_BYTES: u64 = (STRIDE * size_of::<f32>()) as u64;
const INITIAL_BYTES: u64 = 65536;

struct Uploaded {
    source: Weak<RgbaImage>,
    storage: wgpu::Texture,
    texture: BindGroup,
}

struct Draw {
    range: Range<u32>,
    art: Option<usize>,
    clip: Option<Rect>,
    stage_notes: Option<usize>,
}

/// Geometry actually submitted for the playfield, excluding labels, media and UI.
#[derive(Clone, Copy, Default)]
pub struct StageDraw {
    pub notes: usize,
    pub calls: usize,
    pub vertices: usize,
}

pub struct Painter {
    shapes: RenderPipeline,
    picture: RenderPipeline,
    sampler: Sampler,
    image_layout: BindGroupLayout,
    bindings: BindGroup,
    globals: Buffer,
    buffer: Buffer,
    data: Vec<f32>,
    draws: Vec<Draw>,
    pub stage: StageDraw,
    images: Vec<Uploaded>,
    srgb: bool,
}

fn pipeline(
    device: &Device,
    shader: &ShaderModule,
    format: TextureFormat,
    layouts: &[&BindGroupLayout],
    fragment: &str,
) -> RenderPipeline {
    let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some(fragment),
        bind_group_layouts: layouts,
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(fragment),
        layout: Some(&layout),
        vertex: VertexState {
            module: shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[VertexBufferLayout {
                array_stride: STRIDE_BYTES,
                step_mode: VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4],
            }],
        },
        primitive: PrimitiveState {
            topology: PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(FragmentState {
            module: shader,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(ColorTargetState {
                format,
                blend: Some(BlendState::ALPHA_BLENDING),
                write_mask: ColorWrites::ALL,
            })],
        }),
        multiview: None,
        cache: None,
    })
}

fn buffer(device: &Device, bytes: u64) -> Buffer {
    device.create_buffer(&BufferDescriptor {
        label: Some("frame instances"),
        size: bytes,
        usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Painter {
    pub fn new(device: &Device, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("URG shapes and images"),
            source: ShaderSource::Wgsl(include_str!("draw.wgsl").into()),
        });
        let globals = device.create_buffer(&BufferDescriptor {
            label: Some("viewport"),
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("frame"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX_FRAGMENT,
                ty: BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bindings = device.create_bind_group(&BindGroupDescriptor {
            label: Some("viewport"),
            layout: &layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });
        let image_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("art"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    count: None,
                    ty: BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    count: None,
                    ty: BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                },
            ],
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            shapes: pipeline(device, &shader, format, &[&layout], "shape"),
            picture: pipeline(device, &shader, format, &[&layout, &image_layout], "picture"),
            globals,
            bindings,
            image_layout,
            sampler,
            buffer: buffer(device, INITIAL_BYTES),
            data: Vec::new(),
            draws: Vec::new(),
            stage: StageDraw::default(),
            images: Vec::new(),
            srgb: format.is_srgb(),
        }
    }

    /// Logical storage retained by the painter. Excludes driver padding, glyph atlases and the surface.
    pub fn retained_bytes(&self) -> u64 {
        let buffers = self.globals.size() + self.buffer.size();
        self.images.iter().fold(buffers, |sum, image| {
            // Each image is single-sample, single-mip RGBA8. A spare kept for video still occupies storage.
            sum + u64::from(image.storage.width()) * u64::from(image.storage.height()) * 4
        })
    }

    #[cfg(test)]
    pub(super) fn textures(&self) -> Vec<wgpu::Texture> {
        self.images.iter().map(|entry| entry.storage.clone()).collect()
    }

    fn upload(&mut self, device: &Device, queue: &Queue, image: &Arc<RgbaImage>) -> usize {
        let source = Arc::downgrade(image);
        if let Some(index) = self.images.iter().position(|stored| stored.source.ptr_eq(&source)) {
            return index;
        }
        // A movie replaces its image every frame. Reuse only a dead source of the
        // same dimensions. A live cover may be drawn twice or shared with the library.
        if let Some((index, spare)) = self.images.iter_mut().enumerate().find(|(_, image_slot)| {
            image_slot.source.strong_count() == 0
                && image_slot.storage.width() == image.width()
                && image_slot.storage.height() == image.height()
        }) {
            queue.write_texture(
                spare.storage.as_image_copy(),
                image.as_raw(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * image.width()),
                    rows_per_image: None,
                },
                spare.storage.size(),
            );
            spare.source = source;
            return index;
        }
        let storage = device.create_texture_with_data(
            queue,
            &TextureDescriptor {
                label: Some("local picture"),
                size: Extent3d {
                    width: image.width(),
                    height: image.height(),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            image.as_raw(),
        );
        let view = storage.create_view(&Default::default());
        let texture = device.create_bind_group(&BindGroupDescriptor {
            label: Some("image and sampler"),
            layout: &self.image_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let index = self.images.len();
        self.images.push(Uploaded {
            source,
            storage,
            texture,
        });
        index
    }

    fn art(&mut self, index: usize, values: [f32; STRIDE], clip: Option<Rect>) {
        if values[4] > 0.0 && values[5] > 0.0 && values.iter().all(|v| v.is_finite()) {
            let first = self.count();
            self.data.extend_from_slice(&values);
            self.draws.push(Draw {
                range: first..first + 1,
                art: Some(index),
                clip,
                stage_notes: None,
            });
        }
    }

    fn count(&self) -> u32 {
        (self.data.len() / STRIDE) as u32
    }

    fn photo(&mut self, device: &Device, queue: &Queue, picture: &Picture) {
        let r = picture.area;
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let index = self.upload(device, queue, &picture.image);
        let ratio = (r.w / r.h) / (picture.image.width() as f32 / picture.image.height() as f32);
        let instance = [
            r.cx(),
            r.cy(),
            1.0,
            0.0,
            r.w * 0.5,
            r.h * 0.5,
            picture.radius,
            0.0,
            picture.gain,
            1.0,
            ratio.min(1.0),
            (1.0 / ratio).min(1.0),
        ];
        self.art(index, instance, picture.clip);
    }

    pub fn prepare(
        &mut self,
        device: &Device,
        queue: &Queue,
        scene: &Scene,
        fonts: &mut Fonts,
        dpi: f32,
    ) -> Result<()> {
        self.data.clear();
        self.draws.clear();
        let mut spare = false;
        self.images.retain(|item| {
            if item.source.strong_count() != 0 {
                return true;
            }
            if spare
                || !scene.layers.iter().any(|layer| {
                    matches!(layer, Layer::Picture(p)
                    if p.image.dimensions() == (item.storage.width(), item.storage.height()))
                })
            {
                return false;
            }
            spare = true;
            true
        });
        let view = [scene.size[0], scene.size[1], dpi, if self.srgb { 1.0 } else { 0.0 }];
        queue.write_buffer(&self.globals, 0, bytemuck::cast_slice(&view));
        for layer in &scene.layers {
            let first = self.count();
            match layer {
                Layer::Shapes(range, clip) => {
                    let data = scene.shapes.data();
                    self.data
                        .extend_from_slice(&data[range.start * STRIDE..range.end * STRIDE]);
                    self.draws.push(Draw {
                        range: first..self.count(),
                        art: None,
                        clip: *clip,
                        stage_notes: None,
                    });
                }
                Layer::Picture(picture) => self.photo(device, queue, picture),
                Layer::Stage(area, notes) => {
                    let begin = self.data.len();
                    self.data.extend_from_slice(scene.stage.batch.data());
                    for instance in self.data[begin..].as_chunks_mut::<STRIDE>().0 {
                        instance[0] += area.x;
                        instance[1] += area.y;
                    }
                    self.draws.push(Draw {
                        range: first..self.count(),
                        art: None,
                        clip: Some(*area),
                        stage_notes: *notes,
                    });
                    for label in scene.stage.labels.iter().take(64) {
                        let image = fonts.caption(label, dpi);
                        let index = self.upload(device, queue, &image);
                        let (sin, cos) = label.angle.to_radians().sin_cos();
                        let [sx, sy] = label.scale;
                        let instance = [
                            area.x + label.center.0 as f32,
                            area.y + label.center.1 as f32,
                            cos as f32,
                            sin as f32,
                            image.width() as f32 * (sx.abs() as f32 * 0.5 / dpi),
                            image.height() as f32 * (sy.abs() as f32 * 0.5 / dpi),
                            0.0,
                            0.0,
                            1.0,
                            label.opacity as f32,
                            sx.signum() as f32,
                            sy.signum() as f32,
                        ];
                        self.art(index, instance, Some(*area));
                    }
                }
            }
        }
        let data: &[u8] = bytemuck::cast_slice(&self.data);
        let bytes = data.len() as u64;
        if bytes > self.buffer.size() {
            let room = bytes.next_power_of_two();
            ensure!(room <= device.limits().max_buffer_size, "frame too large");
            self.buffer = buffer(device, room);
        }
        if bytes > 0 {
            queue.write_buffer(&self.buffer, 0, data);
        }
        Ok(())
    }

    pub fn render(&mut self, pass: &mut RenderPass<'_>, size: [u32; 2], dpi: f32) {
        self.stage = StageDraw::default();
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        for draw in &self.draws {
            if draw.range.is_empty() {
                continue;
            }
            if let Some(area) = draw.clip {
                let x = ((area.x * dpi).round() as u32).min(size[0]);
                let y = ((area.y * dpi).round() as u32).min(size[1]);
                let right = ((area.right() * dpi).round() as u32).min(size[0]);
                let bottom = ((area.bottom() * dpi).round() as u32).min(size[1]);
                if right <= x || bottom <= y {
                    continue;
                }
                pass.set_scissor_rect(x, y, right - x, bottom - y);
            }
            if let Some(index) = draw.art {
                pass.set_pipeline(&self.picture);
                pass.set_bind_group(1, &self.images[index].texture, &[]);
            } else {
                pass.set_pipeline(&self.shapes);
            }
            let quad = 0..4;
            if let Some(notes) = draw.stage_notes {
                self.stage.notes = notes;
                self.stage.calls += 1;
                self.stage.vertices += quad.len() * draw.range.len();
            }
            pass.draw(quad, draw.range.clone());
            if draw.clip.is_some() {
                pass.set_scissor_rect(0, 0, size[0], size[1]);
            }
        }
    }
}
