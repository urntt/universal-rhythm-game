//! Upload all shapes and image quads once per frame and replay the layer order in a single pass.

use std::ops::Range;
use std::sync::{Arc, Weak};

use anyhow::{Result, ensure};
use image::RgbaImage;
use urg_renderer::batch::{Batch, STRIDE};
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
const QUAD: Range<u32> = 0..4;
const RING_SIDES: u32 = 16;
const RING: Range<u32> = QUAD.end..QUAD.end + 2 * (RING_SIDES + 1);

struct Uploaded {
    is_movie: bool,
    source: Weak<RgbaImage>,
    storage: wgpu::Texture,
    texture: BindGroup,
}

impl Uploaded {
    fn fits(&self, image: &RgbaImage) -> bool {
        image.dimensions() == (self.storage.width(), self.storage.height())
    }
}

#[derive(Clone, Copy)]
enum Material {
    Shapes,
    Picture(usize),
    Skin(usize, usize),
}

struct Draw {
    range: Range<u32>,
    vertices: Range<u32>,
    material: Material,
    clip: Option<Rect>,
    stage_notes: Option<usize>,
}

/// Which draws a pass replays.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Every draw.
    All,
    /// The draws under the screen effects.
    Under,
    /// The draws over them.
    Over,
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
    skinned: RenderPipeline,
    picture: RenderPipeline,
    sampler: Sampler,
    image_layout: BindGroupLayout,
    bindings: BindGroup,
    globals: Buffer,
    buffer: Buffer,
    data: Vec<f32>,
    draws: Vec<Draw>,
    /// The draws before this one are drawn under the screen effects.
    split: usize,
    pub stage: StageDraw,
    images: Vec<Uploaded>,
    #[cfg(test)]
    pub(super) movie_uploads: usize,
    srgb: bool,
}

// Only the first group of large concentric strokes needs a separate draw.
// Adjacent smaller circles can share it if the inner edge has room for padding.
fn ring_strip(fixed: &[[f32; STRIDE]], dpi: f32) -> Range<usize> {
    const MIN_RADIUS: f32 = 48.0;
    let hollow = |row: &[f32; STRIDE]| {
        let [_, _, _, _, x, y, radius, stroke, ..] = *row;
        x == radius && y == radius && stroke > 0.0 && radius - stroke > 1.0
    };
    // The strip has one logical pixel of padding for the coverage ramp.
    if dpi < 1.0 {
        return 0..0;
    }
    let mut rows = fixed.iter();
    let Some(first) = rows.position(|row| row[4] >= MIN_RADIUS && hollow(row)) else {
        return 0..0;
    };
    let count = 1 + rows.take_while(|row| hollow(row)).count();
    first..first + count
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
    // wgpu resolves overrides for the whole module in each shader stage.
    let compilation_options = wgpu::PipelineCompilationOptions {
        constants: &[("RING_SIDES", f64::from(RING_SIDES))],
        ..Default::default()
    };
    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(fragment),
        layout: Some(&layout),
        vertex: VertexState {
            module: shader,
            entry_point: Some("vertex"),
            compilation_options: compilation_options.clone(),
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
            compilation_options,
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
            skinned: pipeline(
                device,
                &shader,
                format,
                &[&layout, &image_layout, &image_layout],
                "skinned",
            ),
            picture: pipeline(device, &shader, format, &[&layout, &image_layout], "picture"),
            globals,
            bindings,
            image_layout,
            sampler,
            buffer: buffer(device, INITIAL_BYTES),
            data: Vec::new(),
            draws: Vec::new(),
            split: 0,
            stage: StageDraw::default(),
            images: Vec::new(),
            #[cfg(test)]
            movie_uploads: 0,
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

    fn upload(&mut self, device: &Device, queue: &Queue, image: &Arc<RgbaImage>, is_movie: bool) -> usize {
        let source = Arc::downgrade(image);
        if let Some(index) = self
            .images
            .iter()
            .position(|stored| stored.is_movie == is_movie && stored.source.ptr_eq(&source))
        {
            return index;
        }
        #[cfg(test)]
        if is_movie {
            self.movie_uploads += 1;
        }
        // Rewriting a texture already referenced by another draw would change
        // both layers. Only fill a free slot of the same kind and dimensions.
        if let Some((index, spare)) = self
            .images
            .iter_mut()
            .enumerate()
            .find(|(_, slot)| slot.is_movie == is_movie && slot.source.strong_count() == 0 && slot.fits(image))
        {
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
            is_movie,
            source,
            storage,
            texture,
        });
        index
    }

    fn grade(&mut self, layers: &[[f32; STRIDE]], material: Material, clip: Option<Rect>) {
        if layers.is_empty() {
            return;
        }
        let first = self.count();
        self.data.extend_from_slice(layers.as_flattened());
        self.draws.push(Draw {
            range: first..self.count(),
            vertices: QUAD,
            material,
            clip,
            stage_notes: None,
        });
    }

    fn art(&mut self, index: usize, values: [f32; STRIDE], clip: Option<Rect>) {
        if values[4] > 0.0 && values[5] > 0.0 && values.iter().all(|v| v.is_finite()) {
            let first = self.count();
            self.data.extend_from_slice(&values);
            self.draws.push(Draw {
                range: first..first + 1,
                vertices: QUAD,
                material: Material::Picture(index),
                clip,
                stage_notes: None,
            });
        }
    }

    /// Draw `label` as a picture, turned and scaled about its center point, with `anchor` of its width left of it
    /// (D808).
    fn caption(
        &mut self,
        device: &Device,
        queue: &Queue,
        fonts: &mut Fonts,
        label: &urg_client::stage::Label,
        (weight, anchor): (u16, f32),
        dpi: f32,
    ) {
        let image = fonts.caption(label, dpi, weight, false);
        let index = self.upload(device, queue, &image, false);
        let (sin, cos) = label.angle.to_radians().sin_cos();
        let [sx, sy] = label.scale;
        // The picture's center lies along the turned text from the point it is anchored at.
        let shift = (0.5 - f64::from(anchor)) * f64::from(image.width()) / f64::from(dpi) * sx;
        let instance = [
            (label.center.0 + shift * cos) as f32,
            (label.center.1 + shift * sin) as f32,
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
        self.art(index, instance, None);
    }

    fn count(&self) -> u32 {
        (self.data.len() / STRIDE) as u32
    }

    fn photo(&mut self, device: &Device, queue: &Queue, picture: &Picture) {
        let r = picture.area;
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let index = self.upload(device, queue, &picture.image, picture.is_movie);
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
        last: &Batch,
    ) -> Result<()> {
        self.data.clear();
        self.draws.clear();
        // A loop can hold many decoded images. Reserve one texture per visible
        // video layer, independent of the lifetime of its CPU cache entry.
        let mut movies = scene.layers.iter().filter_map(|layer| match layer {
            Layer::Picture(p) if p.is_movie => Some(&p.image),
            Layer::Video(video) => Some(&video.image),
            _ => None,
        });
        let mut spare = false;
        self.images.retain_mut(|item| {
            if item.is_movie {
                let Some(frame) = movies.next() else { return false };
                if !item.fits(frame) {
                    return false;
                }
                if item.source.as_ptr() != Arc::as_ptr(frame) {
                    item.source = Weak::new();
                }
                return true;
            }
            if item.source.strong_count() != 0 {
                return true;
            }
            if spare
                || !scene
                    .layers
                    .iter()
                    .any(|layer| matches!(layer, Layer::Picture(p) if !p.is_movie && item.fits(&p.image)))
            {
                return false;
            }
            spare = true;
            true
        });
        let view = [scene.size[0], scene.size[1], dpi, if self.srgb { 1.0 } else { 0.0 }];
        queue.write_buffer(&self.globals, 0, bytemuck::cast_slice(&view));
        let under = scene.screen.as_ref().map(|screen| screen.layers);
        self.split = 0;
        for (index, layer) in scene.layers.iter().enumerate() {
            if under == Some(index) {
                self.split = self.draws.len();
            }
            let first = self.count();
            match layer {
                Layer::Shapes(range, clip) => {
                    let data = scene.shapes.data();
                    self.data
                        .extend_from_slice(&data[range.start * STRIDE..range.end * STRIDE]);
                    self.draws.push(Draw {
                        range: first..self.count(),
                        vertices: QUAD,
                        material: Material::Shapes,
                        clip: *clip,
                        stage_notes: None,
                    });
                }
                Layer::Picture(picture) => self.photo(device, queue, picture),
                Layer::Video(video) => {
                    let index = self.upload(device, queue, &video.image, true);
                    let placed = &video.placed;
                    let (sin, cos) = placed.angle.to_radians().sin_cos();
                    // The picture is multiplied by its color, packed into the stroke a picture does not use.
                    let [red, green, blue] = placed.color.map(|channel| (channel * 255.0).round() as u32);
                    let color = 1 + (red << 16 | green << 8 | blue);
                    let instance = [
                        placed.center[0] as f32,
                        placed.center[1] as f32,
                        cos as f32,
                        sin as f32,
                        placed.half[0] as f32,
                        placed.half[1] as f32,
                        0.0,
                        color as f32,
                        1.0,
                        placed.opacity as f32,
                        placed.uv_scale[0] as f32,
                        placed.uv_scale[1] as f32,
                    ];
                    self.art(index, instance, video.clip);
                }
                Layer::Caption(label, weight, anchor) => {
                    self.caption(device, queue, fonts, label, (*weight, *anchor), dpi);
                }
                Layer::Grade(rows, clip) => {
                    if let Some(image) = scene.stage.skin.as_ref().and_then(|skin| skin.pixels()) {
                        let index = self.upload(device, queue, image, false);
                        self.grade(rows, Material::Skin(index, index), *clip);
                    }
                }
                Layer::Stage(area, notes) => {
                    let viewport = scene.stage_clip(*area);
                    let skin = scene.stage.skin.as_ref().and_then(|skin| skin.pixels());
                    let chart = scene.stage.chart_sheet.as_ref();
                    let material = match (skin, chart) {
                        (None, None) => Material::Shapes,
                        (Some(image), None) | (None, Some(image)) => {
                            let index = self.upload(device, queue, image, false);
                            Material::Skin(index, index)
                        }
                        (Some(skin), Some(chart)) => Material::Skin(
                            self.upload(device, queue, skin, false),
                            self.upload(device, queue, chart, false),
                        ),
                    };
                    let begin = self.data.len();
                    self.data.extend_from_slice(scene.stage.batch.data());
                    for instance in self.data[begin..].as_chunks_mut::<STRIDE>().0 {
                        instance[0] += area.x;
                        instance[1] += area.y;
                    }
                    let instances = self.data[begin..].as_chunks::<STRIDE>().0;
                    let strip = ring_strip(&instances[..scene.stage.fixed_instances], dpi);
                    let start = first + strip.start as u32;
                    let end = first + strip.end as u32;
                    // Without words on the floor the shapes after the strip stay one draw.
                    let last = self.count();
                    let floor = if scene.floor.is_empty() && scene.floor_grade.is_empty() {
                        last
                    } else {
                        first + scene.stage.fixed_instances as u32
                    };
                    let parts = [
                        (first..start, QUAD),
                        (start..end, RING),
                        (end..floor, QUAD),
                        (floor..floor, QUAD),
                        (floor..last, QUAD),
                    ];
                    for (index, (range, vertices)) in parts.into_iter().enumerate() {
                        // Between the ring's own shapes and the notes go the words drawn on the floor (D809).
                        if index == 3 {
                            for (label, weight, anchor) in &scene.floor {
                                self.caption(device, queue, fonts, label, (*weight, *anchor), dpi);
                            }
                            self.grade(&scene.floor_grade, material, Some(*area));
                        }
                        if !range.is_empty() {
                            self.draws.push(Draw {
                                range,
                                vertices,
                                material,
                                clip: Some(viewport),
                                stage_notes: *notes,
                            });
                        }
                    }
                    for (index, label) in scene
                        .stage
                        .labels
                        .iter()
                        .take(urg_client::stage::LABEL_LIMIT)
                        .enumerate()
                    {
                        let impact = index >= scene.stage.line_labels;
                        let image = fonts.caption(label, dpi, if impact { 800 } else { 500 }, impact);
                        let index = self.upload(device, queue, &image, false);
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
                        self.art(index, instance, Some(viewport));
                    }
                }
            }
        }
        if under.is_some_and(|layers| layers >= scene.layers.len()) {
            self.split = self.draws.len();
        }
        // Shapes placed from this frame's text, such as a field's selection, go over everything else.
        if !last.data().is_empty() {
            let first = self.count();
            self.data.extend_from_slice(last.data());
            self.draws.push(Draw {
                range: first..self.count(),
                vertices: QUAD,
                material: Material::Shapes,
                clip: None,
                stage_notes: None,
            });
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

    /// Replay the draws under the screen effects with `Part::Under`, the rest with `Part::Over`, or all at once.
    pub fn render(&mut self, pass: &mut RenderPass<'_>, size: [u32; 2], dpi: f32, part: Part) {
        let draws = match part {
            Part::All => 0..self.draws.len(),
            Part::Under => 0..self.split,
            Part::Over => self.split..self.draws.len(),
        };
        if part != Part::Over {
            self.stage = StageDraw::default();
        }
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        for draw in &self.draws[draws] {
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
            match draw.material {
                Material::Shapes => pass.set_pipeline(&self.shapes),
                Material::Picture(index) => {
                    pass.set_pipeline(&self.picture);
                    pass.set_bind_group(1, &self.images[index].texture, &[]);
                }
                Material::Skin(index, chart) => {
                    pass.set_pipeline(&self.skinned);
                    pass.set_bind_group(1, &self.images[index].texture, &[]);
                    pass.set_bind_group(2, &self.images[chart].texture, &[]);
                }
            }
            if let Some(notes) = draw.stage_notes {
                self.stage.notes = notes;
                self.stage.calls += 1;
                self.stage.vertices += draw.vertices.len() * draw.range.len();
            }
            pass.draw(draw.vertices.clone(), draw.range.clone());
            if draw.clip.is_some() {
                pass.set_scissor_rect(0, 0, size[0], size[1]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urg_renderer::batch::{Batch, Paint, Point};

    #[test]
    fn the_shader_survives_the_pipeline_overrides_that_the_device_applies() {
        // wgpu applies RING_SIDES only when it builds the pipeline, so a shader can parse and validate and still be
        // refused there, as naga 25 refused a constant vector bound with `let` in the star distance (D825).
        let module = naga::front::wgsl::parse_str(include_str!("draw.wgsl")).expect("the shader parses");
        let mut validator = naga::valid::Validator::new(Default::default(), Default::default());
        let info = validator.validate(&module).expect("the shader is valid");
        let constants = [("RING_SIDES".to_owned(), f64::from(RING_SIDES))].into_iter().collect();
        naga::back::pipeline_constants::process_overrides(&module, &info, &constants).expect("the overrides apply");
    }

    #[test]
    fn ring_strip_keeps_surrounding_shapes_in_order_and_stops_at_the_fixed_boundary() {
        let mut batch = Batch::default();
        let white = Paint::hex(0xffffff);
        let rim = white.stroke(1.0);
        let center = Point(180.0, 180.0);
        batch.circle(center, 130.0, white.glow());
        batch.circle(center, 128.0, white);
        batch.rect(center, [240.0, 240.0], 0.0, 110.0, rim);
        batch.circle(center, 112.0, rim);
        batch.circle(center, 32.0, rim);
        batch.circle(center, 97.0, rim);
        batch.rect(center, [230.0, 234.0], 0.0, 115.0, rim);
        batch.circle(center, 99.0, rim);
        let packed = batch.data().as_chunks::<STRIDE>().0;
        assert_eq!(ring_strip(packed, 1.0), 3..6);
        assert_eq!(ring_strip(&packed[..5], 2.0), 3..5);
        assert_eq!(ring_strip(&packed[..3], 1.0), 0..0);
        assert_eq!(ring_strip(&packed[4..5], 1.0), 0..0);
        assert_eq!(ring_strip(packed, 0.5), 0..0);
        assert_eq!(ring_strip(&[], 1.0), 0..0);
    }

    #[test]
    fn a_stroke_that_reaches_the_centre_keeps_the_full_quad() {
        let mut batch = Batch::default();
        batch.circle(Point(80.0, 80.0), 80.0, Paint::hex(0xffffff).stroke(79.5));
        let packed = batch.data().as_chunks::<STRIDE>().0;
        assert_eq!(ring_strip(packed, 1.0), 0..0);
    }
}
