//! A single wgpu path for live surfaces and windowless snapshots.

mod choice;
mod recovery;
mod sync;
mod timing;

use choice::{Attempt, Issue};
pub use choice::{Backend, Selection};
pub use recovery::Fault;

use std::fs::File;
use std::path::Path;
use std::sync::{Arc, Weak, mpsc};

use anyhow::{Context, Result, ensure};
use image::{ImageEncoder, RgbaImage, codecs::png::PngEncoder};
use urg_platform::graphics::VSync;
use wgpu::{
    Color, CommandEncoder, Device, DeviceDescriptor, Extent3d, Instance, LoadOp, Operations, Queue,
    RenderPassColorAttachment, RenderPassDescriptor, RequestAdapterOptions, StoreOp, Surface, SurfaceConfiguration,
    TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView,
};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::window::Window;

use crate::draw::{Painter, Part};
use crate::font::Fonts;
use crate::scene::Scene;
use crate::screen::{Request, ScreenPainter};

const SNAPSHOT_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// The source of a graphics reading determines which resources it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphicsMemory {
    /// Buffer and texture allocations reported by the active wgpu backend.
    Allocated(u64),
    /// Logical bytes in the painter's buffers and uploaded images only.
    Draw(u64),
}

impl GraphicsMemory {
    fn measure(buffers: isize, textures: isize, retained: impl FnOnce() -> u64) -> Self {
        // wgpu returns zero for unimplemented counters. This renderer always has
        // both a vertex buffer and a glyph atlas. Do not report a partial sum.
        if buffers > 0 && textures > 0 {
            Self::Allocated(buffers as u64 + textures as u64)
        } else {
            Self::Draw(retained())
        }
    }
}

pub struct Screen {
    surface: Surface<'static>,
    config: SurfaceConfiguration,
    modes: sync::Modes,
    retries: recovery::Retries,
    dirty: bool,
    renderer: Renderer,
    timer: Option<timing::Timer>,
    pub window: Arc<Window>,
}

struct Renderer {
    device: Device,
    queue: Queue,
    painter: Painter,
    screen: ScreenPainter,
    fonts: Fonts,
    format: TextureFormat,
    name: String,
    class: wgpu::DeviceType,
    watch: recovery::Watch,
}

fn background(rgb: u32, srgb: bool) -> Color {
    let [_, r, g, b] = rgb.to_be_bytes();
    let channel = |v: u8| {
        let c = f64::from(v) / 255.0;
        if !srgb {
            c
        } else if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    Color {
        r: channel(r),
        g: channel(g),
        b: channel(b),
        a: 1.0,
    }
}

async fn adapter(instance: &Instance, surface: Option<&Surface<'_>>, software: bool) -> Result<wgpu::Adapter> {
    let options = RequestAdapterOptions {
        compatible_surface: surface,
        force_fallback_adapter: software,
        ..Default::default()
    };
    Ok(instance.request_adapter(&options).await?)
}

impl Renderer {
    async fn new(adapter: &wgpu::Adapter, format: TextureFormat, window: Weak<Window>) -> Result<Self> {
        let info = adapter.get_info();
        let name = format!("{:?} · {:?}", info.backend, info.device_type);
        let descriptor = DeviceDescriptor {
            label: Some("URG player"),
            required_features: timing::features(info.backend, adapter.features(), window.strong_count() != 0),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        };
        let (device, queue) = adapter.request_device(&descriptor).await?;
        let watch = recovery::Watch::new(&device, window);
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let painter = Painter::new(&device, format);
        let screen = ScreenPainter::new(&device, format);
        let fonts = Fonts::new(&device, &queue, format);
        if let Some(error) = device.pop_error_scope().await {
            return Err(error.into());
        }
        watch.check()?;
        Ok(Self {
            watch,
            device,
            queue,
            painter,
            screen,
            fonts,
            format,
            name,
            class: info.device_type,
        })
    }

    fn paint(
        &mut self,
        scene: &Scene,
        view: &TextureView,
        size: [u32; 2],
        timing: Option<&timing::Timer>,
    ) -> Result<CommandEncoder> {
        self.watch.check()?;
        let dpi = size[0] as f32 / scene.size[0];
        let under_words = scene.screen.as_ref().map_or(0, |screen| screen.words);
        self.fonts
            .prepare(&self.device, &self.queue, size, dpi, &scene.words, under_words)?;
        // Selections are highlighted where the text was just shaped, behind it and over every panel (D814).
        let mut selections = urg_renderer::batch::Batch::default();
        for (area, color) in self.fonts.selections(&scene.words, dpi) {
            let center = urg_renderer::batch::Point(f64::from(area.cx()), f64::from(area.cy()));
            let paint = urg_renderer::batch::Paint::hex(color).fade(0.38);
            selections.rect(center, [area.w.into(), area.h.into()], 0.0, 3.0, paint);
        }
        self.painter
            .prepare(&self.device, &self.queue, scene, &mut self.fonts, dpi, &selections)?;
        let request = scene.screen.as_ref().map(|screen| Request {
            area: [
                screen.area.x * dpi,
                screen.area.y * dpi,
                screen.area.w * dpi,
                screen.area.h * dpi,
            ],
            time: screen.time,
            passes: &screen.passes,
            programs: &screen.programs,
        });
        let under = self.screen.prepare(&self.device, &self.queue, size, request).cloned();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let clear = background(scene.clear, self.format.is_srgb());
            let attachment = RenderPassColorAttachment {
                view: under.as_ref().unwrap_or(view),
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(clear),
                    store: StoreOp::Store,
                },
            };
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("URG frame"),
                color_attachments: &[Some(attachment)],
                timestamp_writes: timing.map(timing::Timer::writes),
                ..Default::default()
            });
            if under.is_some() {
                self.painter.render(&mut pass, size, dpi, Part::Under);
                // A global effect covers the song's title, score and combo too (D807).
                self.fonts.render_under(&mut pass)?;
            } else {
                self.painter.render(&mut pass, size, dpi, Part::All);
                self.fonts.render_under(&mut pass)?;
                self.fonts.render(&mut pass)?;
            }
        }
        if under.is_some() {
            // The screen effects end in the frame, and the rest of it is drawn over them (D796).
            self.screen.run(&mut encoder, view);
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("URG frame over screen effects"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.painter.render(&mut pass, size, dpi, Part::Over);
            self.fonts.render(&mut pass)?;
        }
        if let Some(timer) = timing {
            timer.resolve(&mut encoder);
        }
        self.fonts.trim();
        self.watch.check()?;
        Ok(encoder)
    }

    fn readback(&mut self, scene: &Scene, width: u32, height: u32) -> Result<RgbaImage> {
        let limit = self.device.limits().max_texture_dimension_2d;
        ensure!(
            (1..=limit).contains(&width) && (1..=limit).contains(&height),
            "unsupported snapshot size"
        );
        let size = Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&TextureDescriptor {
            label: Some("snapshot"),
            size,
            dimension: TextureDimension::D2,
            mip_level_count: 1,
            sample_count: 1,
            format: SNAPSHOT_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let mut encoder = self.paint(scene, &view, [width, height], None)?;
        let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let bytes = u64::from(stride) * u64::from(height);
        ensure!(
            bytes <= self.device.limits().max_buffer_size,
            "snapshot exceeds readback limit"
        );
        let output = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("snapshot readback"),
            size: bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &output,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(height),
                },
            },
            size,
        );
        let submission = self.queue.submit([encoder.finish()]);
        self.watch.check()?;
        let slice = output.slice(..);
        let (ready, wait) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = ready.send(result);
        });
        self.device.poll(wgpu::PollType::WaitForSubmissionIndex(submission))?;
        self.watch.check()?;
        wait.recv()??;
        let data = slice.get_mapped_range();
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for row in data.chunks_exact(stride as usize) {
            pixels.extend_from_slice(&row[..width as usize * 4]);
        }
        drop(data);
        output.unmap();
        RgbaImage::from_raw(width, height, pixels).context("invalid snapshot layout")
    }
}

pub struct Snapshot(Renderer);

impl Snapshot {
    pub fn new(selection: &mut Selection) -> Result<Self> {
        let snapshot = selection.open(|attempt| {
            let instance = attempt.instance();
            let adapter = pollster::block_on(adapter(&instance, None, attempt.software)).context(Issue::Adapter)?;
            attempt.check(adapter.get_info().device_type)?;
            let renderer =
                pollster::block_on(Renderer::new(&adapter, SNAPSHOT_FORMAT, Weak::new())).context(Issue::Device)?;
            Ok(Self(renderer))
        })?;
        selection.record(
            snapshot.0.class,
            snapshot.0.device.limits().max_texture_dimension_2d,
            &[],
        );
        Ok(snapshot)
    }

    pub fn name(&self) -> &str {
        &self.0.name
    }

    pub fn save(mut self, scene: &Scene, [width, height]: [u32; 2], path: &Path) -> Result<()> {
        let image = self.0.readback(scene, width, height)?;
        let file = File::create_new(path)?;
        let mut encoded = std::io::BufWriter::new(file);
        PngEncoder::new(&mut encoded).write_image(image.as_raw(), width, height, image::ExtendedColorType::Rgba8)?;
        std::io::Write::flush(&mut encoded)?;
        println!("Rendered {width} x {height} using {}", self.name());
        Ok(())
    }
}

impl Screen {
    pub fn new(window: Arc<Window>, selection: &mut Selection, vsync: VSync) -> Result<Self> {
        let screen = selection.open(|attempt| Self::open(window.clone(), attempt, vsync))?;
        selection.record(
            screen.renderer.class,
            screen.renderer.device.limits().max_texture_dimension_2d,
            screen.modes.supported(),
        );
        Ok(screen)
    }

    fn open(window: Arc<Window>, attempt: Attempt, vsync: VSync) -> Result<Self> {
        let instance = attempt.instance();
        let surface = instance.create_surface(window.clone()).context(Issue::Surface)?;
        let adapter =
            pollster::block_on(adapter(&instance, Some(&surface), attempt.software)).context(Issue::Adapter)?;
        attempt.check(adapter.get_info().device_type)?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context(Issue::Configure)?;
        let caps = surface.get_capabilities(&adapter);
        if let Some(&format) = caps.formats.iter().find(|f| !f.is_srgb()) {
            config.format = format;
        }
        let modes = sync::Modes::new(&caps.present_modes);
        config.present_mode = modes.select(vsync).0;
        let renderer = pollster::block_on(Renderer::new(&adapter, config.format, Arc::downgrade(&window)))
            .context(Issue::Device)?;
        renderer.device.push_error_scope(wgpu::ErrorFilter::Validation);
        surface.configure(&renderer.device, &config);
        if let Some(error) = pollster::block_on(renderer.device.pop_error_scope()) {
            return Err(error).context(Issue::Configure);
        }
        renderer.watch.check().context(Issue::Configure)?;
        Ok(Self {
            retries: recovery::Retries::default(),
            dirty: false,
            surface,
            config,
            modes,
            renderer,
            timer: None,
            window,
        })
    }

    pub fn name(&self) -> &str {
        &self.renderer.name
    }

    pub fn graphics_memory(&self) -> GraphicsMemory {
        let stats = self.renderer.device.get_internal_counters().hal;
        GraphicsMemory::measure(stats.buffer_memory.read(), stats.texture_memory.read(), || {
            self.renderer.painter.retained_bytes() + self.renderer.screen.retained_bytes()
        })
    }

    pub fn stage_draw(&self) -> crate::draw::StageDraw {
        self.renderer.painter.stage
    }

    pub fn vsync(&mut self, wanted: VSync) -> VSync {
        let (mode, actual) = self.modes.select(wanted);
        if self.config.present_mode != mode {
            self.config.present_mode = mode;
            self.dirty = true;
        }
        actual
    }

    #[cfg(all(test, any(windows, target_os = "linux")))]
    pub fn disconnect_device(&self) -> Result<()> {
        self.renderer.device.poll(wgpu::PollType::Wait)?;
        self.renderer.device.destroy();
        self.renderer.device.poll(wgpu::PollType::Poll)?;
        ensure!(
            self.renderer.watch.check().is_err(),
            "device loss callback did not fire"
        );
        Ok(())
    }

    pub fn clear_timer(&mut self) {
        self.timer = None;
    }

    pub fn ime_position(&self, scene: &Scene, index: usize, byte: usize) {
        let dpi = self.config.width as f32 / scene.size[0];
        if let Some(word) = scene.words.get(index)
            && let Some(rect) = self.renderer.fonts.caret(word, index, byte, dpi)
        {
            self.window
                .set_ime_cursor_area(PhysicalPosition::new(rect.x, rect.y), PhysicalSize::new(rect.w, rect.h));
        }
    }

    pub fn field_hit(&self, scene: &Scene, index: usize, x: f32) -> Option<usize> {
        let dpi = self.config.width as f32 / scene.size[0];
        self.renderer.fonts.hit(scene.words.get(index)?, index, x, dpi)
    }

    pub fn gpu_ms(&self) -> Option<f64> {
        self.timer.as_ref()?.milliseconds
    }

    #[cfg(all(test, any(windows, target_os = "linux")))]
    pub fn timing_active(&self) -> bool {
        self.timer.is_some()
    }

    pub fn draw(&mut self, scene: &Scene, monitoring: bool) -> Result<bool> {
        if !monitoring {
            self.clear_timer();
        }
        self.renderer.watch.check()?;
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(false);
        }
        if size.width != self.config.width || size.height != self.config.height {
            self.config.width = size.width;
            self.config.height = size.height;
            self.retries.reset();
            self.dirty = true;
        }
        if self.dirty {
            self.surface.configure(&self.renderer.device, &self.config);
            self.renderer.watch.check()?;
            self.dirty = false;
        }
        let frame = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(error) => {
                self.renderer.watch.check()?;
                self.dirty = self.retries.reconfigure(error)?;
                self.window.request_redraw();
                return Ok(false);
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let sample = monitoring && scene.stage_time.is_some();
        if sample && self.timer.is_none() {
            self.timer = timing::Timer::new(&self.renderer.device, &self.renderer.queue);
        }
        let timing = self.timer.as_mut().filter(|timer| sample && timer.ready());
        let encoder = self
            .renderer
            .paint(scene, &view, [size.width, size.height], timing.as_deref())?;
        self.renderer.queue.submit([encoder.finish()]);
        self.renderer.watch.check()?;
        if let Some(timer) = timing {
            timer.submitted();
        } else if let Some(timer) = &mut self.timer {
            timer.collect(sample);
        }
        self.window.pre_present_notify();
        frame.present();
        self.renderer.watch.check()?;
        self.retries.reset();
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Model};
    use crate::ui::Ui;
    use crate::{Field, Options};
    use clap::Parser;

    #[test]
    #[ignore = "requires a wgpu software adapter and installed fonts"]
    fn a_multi_flick_skin_reaches_the_framebuffer_and_uninstall_restores_the_original() -> Result<()> {
        use crate::model::Popup;
        use crate::skins::Command;
        use crate::skins::tests::{choose, finish, pack};
        use urg_resources::mix::{Part, Scope, Slot};

        let instance = Instance::default();
        let adapter = pollster::block_on(adapter(&instance, None, true))?;
        let mut renderer = pollster::block_on(Renderer::new(&adapter, SNAPSHOT_FORMAT, Weak::new()))?;
        let mut model = Model::new(&Options::try_parse_from([
            "urg-player",
            "--demo",
            "pez",
            "--at",
            "26.66",
            "--language",
            "en",
        ])?)?;
        let mut ui = Ui::default();
        let mut draw = |model: &mut Model| -> Result<RgbaImage> {
            ui.render(model, [997.0, 641.0])?;
            renderer.readback(&ui.scene, 997, 641)
        };
        let original = draw(&mut model)?;
        let temp = tempfile::tempdir()?;
        let input = temp.path().join("skin.zip");
        let green = [12, 241, 6, 255];
        pack(&input, green)?;
        let panel = Action::Popup(Popup::Skins);
        model.apply(panel, false, None)?;
        model.skins.install(input);
        finish(&mut model)?;
        choose(&mut model, Scope::Variant(Slot::note(Part::Flick, true)))?;
        model.apply(Action::Skin(Command::Apply), false, None)?;
        finish(&mut model)?;
        let settled = |model: &mut Model| {
            model.origin -= std::time::Duration::from_millis(300);
        };
        draw(&mut model)?;
        settled(&mut model);
        let beside = draw(&mut model)?;
        model.apply(panel, false, None)?;
        draw(&mut model)?;
        settled(&mut model);
        let custom = draw(&mut model)?;
        let count = |image: &RgbaImage| image.pixels().filter(|p| p.0 == green).count();
        assert_eq!(count(&original), 0);
        assert!(count(&custom) > 100);
        assert!(
            beside
                .pixels()
                .filter(|p| p.0[1] > 175 && p.0[0] < 20 && p.0[2] < 15)
                .count()
                > 50
        );
        model.apply(panel, false, None)?;
        model.apply(Action::Skin(Command::Remove), false, None)?;
        finish(&mut model)?;
        model.apply(panel, false, None)?;
        let restored = draw(&mut model)?;
        assert_eq!(count(&restored), 0);
        let changes = original
            .pixels()
            .zip(custom.pixels())
            .zip(restored.pixels())
            .filter(|((_, after), _)| after.0 == green)
            .filter(|((before, _), end)| before != end)
            .count();
        assert_eq!(changes, 0);
        renderer.watch.check()?;
        Ok(())
    }

    #[test]
    fn graphics_memory_never_combines_partial_backend_counts_and_draw_storage() {
        use GraphicsMemory::{Allocated, Draw};
        for (buffers, textures) in [(0, 0), (4096, 0), (0, 4096), (-1, 4096)] {
            assert_eq!(GraphicsMemory::measure(buffers, textures, || 123), Draw(123));
        }
        assert_eq!(GraphicsMemory::measure(4096, 1024, || 123), Allocated(5120));
    }

    #[test]
    #[ignore = "requires a wgpu software adapter and installed fonts"]
    fn new_movie_frames_reuse_storage_without_overwriting_the_cover() -> Result<()> {
        use crate::scene::Rect;
        use image::Rgba;

        let instance = Instance::default();
        let adapter = pollster::block_on(adapter(&instance, None, true))?;
        let mut renderer = pollster::block_on(Renderer::new(&adapter, SNAPSHOT_FORMAT, Weak::new()))?;
        let mut scene = Scene::default();
        let cover = Arc::new(RgbaImage::from_pixel(31, 19, Rgba([12, 72, 93, 255])));
        let initial = renderer.painter.retained_bytes();
        let bytes = 31 * 19 * 4;
        let mut original = None;
        // The loop cache keeps earlier decoded images alive through the next lap.
        let frames = [213, 160, 35, 0].map(|red| Arc::new(RgbaImage::from_pixel(31, 19, Rgba([red, 55, 89, 255]))));
        for index in [0, 1, 2, 3, 3, 0] {
            let frame = &frames[index];
            scene.begin([128.0, 80.0], 0x010203);
            scene.movie_frame(frame, Rect::new(0.0, 0.0, 128.0, 80.0), 0.0, 1.0);
            scene.picture(&cover, Rect::new(42.0, 26.0, 44.0, 28.0), 0.0, 1.0);
            let image = renderer.readback(&scene, 128, 80)?;
            assert_eq!(image.get_pixel(6, 6), frame.get_pixel(0, 0));
            assert_eq!(image.get_pixel(64, 40), cover.get_pixel(0, 0));
            let textures = renderer.painter.textures();
            assert_eq!(textures.len(), 2);
            assert_eq!(renderer.painter.retained_bytes(), initial + 2 * bytes);
            assert_eq!(&textures, original.get_or_insert_with(|| textures.clone()));
        }
        assert_eq!(
            renderer.painter.movie_uploads, 5,
            "repeating the same image must skip the upload"
        );
        drop(original);
        // A second live layer must not overwrite the first before submission.
        for [left, right] in [[1, 2], [2, 1], [3, 0]] {
            scene.begin([128.0, 80.0], 0);
            scene.movie_frame(&frames[left], Rect::new(0.0, 0.0, 64.0, 80.0), 0.0, 1.0);
            scene.movie_frame(&frames[right], Rect::new(64.0, 0.0, 64.0, 80.0), 0.0, 1.0);
            let image = renderer.readback(&scene, 128, 80)?;
            assert_eq!(image.get_pixel(20, 40), frames[left].get_pixel(0, 0));
            assert_eq!(image.get_pixel(108, 40), frames[right].get_pixel(0, 0));
            assert_eq!(renderer.painter.retained_bytes(), initial + 3 * bytes);
        }
        let resized = Arc::new(RgbaImage::from_pixel(15, 9, Rgba([71, 32, 18, 255])));
        scene.begin([128.0, 80.0], 0);
        scene.movie_frame(&resized, Rect::new(0.0, 0.0, 128.0, 80.0), 0.0, 1.0);
        let image = renderer.readback(&scene, 128, 80)?;
        assert_eq!(image.get_pixel(64, 40), resized.get_pixel(0, 0));
        assert_eq!(renderer.painter.retained_bytes(), initial + bytes + 15 * 9 * 4);

        scene.begin([128.0, 80.0], 0);
        scene.picture(&cover, Rect::new(0.0, 0.0, 128.0, 80.0), 0.0, 1.0);
        let image = renderer.readback(&scene, 128, 80)?;
        assert_eq!(image.get_pixel(64, 40), cover.get_pixel(0, 0));
        assert_eq!(renderer.painter.textures().len(), 1);
        assert_eq!(renderer.painter.retained_bytes(), initial + bytes);
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu software adapter and installed fonts"]
    fn a_cached_hd_loop_needs_one_video_texture() -> Result<()> {
        use crate::scene::Rect;
        use image::Rgba;

        let instance = Instance::default();
        let adapter = pollster::block_on(adapter(&instance, None, true))?;
        let mut renderer = pollster::block_on(Renderer::new(&adapter, SNAPSHOT_FORMAT, Weak::new()))?;
        let mut scene = Scene::default();
        let initial = renderer.painter.retained_bytes();
        // Keep every image alive, as the 32 MiB loop cache can at 720p.
        let mut frames = Vec::new();
        let mut counts = Vec::new();
        for red in 96..105 {
            let frame = Arc::new(RgbaImage::from_pixel(1280, 720, Rgba([red, 65, 231, 255])));
            scene.begin([128.0, 80.0], 0);
            scene.movie_frame(&frame, Rect::new(0.0, 0.0, 128.0, 80.0), 0.0, 1.0);
            let image = renderer.readback(&scene, 128, 80)?;
            assert_eq!(image.get_pixel(64, 40), frame.get_pixel(0, 0));
            frames.push(frame);
            counts.push(renderer.device.get_internal_counters().hal.texture_memory.read());
        }
        let size = renderer.painter.retained_bytes() - initial;
        println!(
            "HD textures on {}: {size} image bytes, backend texture bytes {counts:?}",
            renderer.name
        );
        assert_eq!(renderer.painter.textures().len(), 1);
        assert_eq!(size, 1280 * 720 * 4);
        assert_eq!(renderer.painter.movie_uploads, frames.len());
        assert_eq!(frames.len(), 9);
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu software adapter and installed fonts"]
    fn a_global_effect_also_covers_the_words_drawn_before_it() -> Result<()> {
        use crate::scene::{Align, Rect};
        use urg_client::screen::{Pass, Preset};

        let instance = Instance::default();
        let adapter = pollster::block_on(adapter(&instance, None, true))?;
        let mut renderer = pollster::block_on(Renderer::new(&adapter, SNAPSHOT_FORMAT, Weak::new()))?;
        let gray = Pass::Preset {
            preset: Preset::Grayscale,
            params: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        };
        // The most saturated pixel of red words on the left, inside the effect's area.
        let mut redness = |global: bool| -> Result<u8> {
            let mut scene = Scene::default();
            scene.begin([160.0, 60.0], 0);
            scene.label(
                Rect::new(4.0, 10.0, 90.0, 40.0),
                "0123456",
                30.0,
                0xff2020,
                800,
                Align::Left,
            );
            scene.screen_effects(
                Rect::new(0.0, 0.0, 100.0, 60.0),
                0.0,
                vec![gray.clone()],
                Vec::new(),
                global,
            );
            let image = renderer.readback(&scene, 160, 60)?;
            Ok(image
                .enumerate_pixels()
                .filter(|(x, ..)| *x < 100)
                .map(|(.., pixel)| pixel.0[0].saturating_sub(pixel.0[1]))
                .max()
                .unwrap_or(0))
        };
        assert!(redness(false)? > 100, "words over a chart-only effect keep their color");
        assert!(redness(true)? <= 2, "a global effect grays them too");
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu software adapter and installed fonts"]
    fn chart_and_skin_atlases_draw_in_order_without_sampling_a_stale_package() -> Result<()> {
        use crate::scene::Rect;
        use image::Rgba;
        use std::collections::BTreeMap;
        use urg_client::skins::Skin;
        use urg_renderer::batch::{Paint, Point, Region};
        use urg_resources::mix::Mix;
        use urg_resources::pack::Pack;

        let instance = Instance::default();
        let adapter = pollster::block_on(adapter(&instance, None, true))?;
        let mut renderer = pollster::block_on(Renderer::new(&adapter, SNAPSHOT_FORMAT, Weak::new()))?;
        let temp = tempfile::tempdir()?;
        let red = [244, 12, 22, 255];
        let data = crate::skins::tests::pack(&temp.path().join("red.zip"), red)?;
        let pack = Pack::read(std::io::Cursor::new(data))?;
        let skin = Skin::build(&Mix::whole("red"), &BTreeMap::from([("red".to_owned(), pack)]))?;
        let mut scene = Scene::default();
        scene.stage.skin = Some(Arc::new(skin));
        let region = Region {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        let white = Paint::rgb([255; 3]);
        for chart in [[25, 220, 45, 255], [20, 50, 240, 255]] {
            scene.begin([60.0, 30.0], 0);
            scene.stage.chart_sheet = Some(Arc::new(RgbaImage::from_pixel(1, 1, Rgba(chart))));
            scene
                .stage
                .batch
                .sprite(Point(18.0, 15.0), [32.0, 20.0], 0.0, region, white);
            scene
                .stage
                .batch
                .chart_sprite(Point(40.0, 15.0), [-30.0, 18.0], 0.0, region, white);
            scene.game(Rect::new(0.0, 0.0, 60.0, 30.0), None);
            let image = renderer.readback(&scene, 60, 30)?;
            assert_eq!(image.get_pixel(12, 15).0, red);
            assert_eq!(image.get_pixel(30, 15).0, chart, "chart image in front");
            assert_eq!(image.get_pixel(45, 15).0, chart);
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu software adapter and installed fonts"]
    fn combo_images_stay_under_notes_and_follow_carried_hud_parts() -> Result<()> {
        use crate::scene::Rect;
        use urg_client::attach::Carried;
        use urg_client::stage::Layers;
        use urg_library::local::GradePosition;
        use urg_renderer::batch::{Paint, Point};
        use urg_urc::line::UiElement;

        let instance = Instance::default();
        let adapter = pollster::block_on(adapter(&instance, None, true))?;
        let mut renderer = pollster::block_on(Renderer::new(&adapter, SNAPSHOT_FORMAT, Weak::new()))?;
        let player = urg_client::Player::read(b"&inote_5=(120){4}1b,,,,E\n", None, None)?;
        let mut scene = Scene::default();
        scene.begin([120.0, 60.0], 0);
        scene.stage.skin = Some(crate::skins::tests::grade_skin([255, 0, 0, 255])?);
        scene.stage.grade_style.ring_grade = GradePosition::Combo;
        scene.stage.draw(&player, 0.08, [60.0, 60.0], Layers::default());
        // Replace the playfield with a solid disc and a strip representing a note in front of the grade.
        scene.stage.batch.clear();
        let center = Point(30.0, 30.0);
        scene
            .stage
            .batch
            .rect(center, [60.0; 2], 0.0, 0.0, Paint::rgb([0, 0, 255]));
        scene.stage.fixed_instances = 1;
        scene
            .stage
            .batch
            .rect(center, [6.0, 45.0], 0.0, 0.0, Paint::rgb([0, 255, 0]));
        assert!(scene.combo_image((30.0, 30.0), 0.5, 8.0, 1.0, None, true));
        scene.game(Rect::new(0.0, 0.0, 60.0, 60.0), None);
        let part = Carried {
            element: UiElement::Combo,
            offset: [10.0, 0.0],
            angle: 90.0,
            scale: [-1.0, 1.0],
            opacity: 1.0,
            color: [128, 255, 255],
        };
        assert!(scene.combo_image((80.0, 30.0), 0.5, 8.0, 1.0, Some(part), false));
        let image = renderer.readback(&scene, 120, 60)?;
        assert_eq!(image.get_pixel(20, 30).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(30, 30).0, [0, 255, 0, 255]);
        assert_eq!(image.get_pixel(30, 55).0, [0, 0, 255, 255]);
        assert!(image.get_pixel(90, 16).0[0].abs_diff(128) <= 1);
        assert_eq!(image.get_pixel(80, 30).0[0], 0);
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu software adapter and installed fonts"]
    fn triangles_share_edges_without_seams_or_double_alpha_at_a_viewport_offset() -> Result<()> {
        use crate::scene::Rect;
        use urg_renderer::batch::{Paint, Point};

        let instance = Instance::default();
        let adapter = pollster::block_on(adapter(&instance, None, true))?;
        let mut renderer = pollster::block_on(Renderer::new(&adapter, SNAPSHOT_FORMAT, Weak::new()))?;
        let mut scene = Scene::default();
        scene.begin([96.0, 80.0], 0);
        let white = Paint::hex(0xffffff).fade(0.5);
        let a = Point(0.0, 0.0);
        let c = Point(64.0, 64.0);
        scene.stage.batch.triangle(a, Point(64.0, 0.0), c, white);
        scene.stage.batch.triangle(a, c, Point(0.0, 64.0), white);
        scene.stage.fixed_instances = 2;
        scene.game(Rect::new(16.0, 8.0, 64.0, 64.0), None);
        let image = renderer.readback(&scene, 96, 80)?;
        for (x, y, pixel) in image.enumerate_pixels() {
            let expected = if (16..80).contains(&x) && (8..72).contains(&y) {
                128
            } else {
                0
            };
            assert!(pixel.0[0].abs_diff(expected) <= 1, "at {x}, {y}: {pixel:?}");
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu software adapter and installed fonts"]
    fn lane_highlights_fade_quadratically_away_from_either_judgment_edge() -> Result<()> {
        use urg_renderer::batch::{Paint, Point};

        let instance = Instance::default();
        let adapter = pollster::block_on(adapter(&instance, None, true))?;
        let mut renderer = pollster::block_on(Renderer::new(&adapter, SNAPSHOT_FORMAT, Weak::new()))?;
        let mut scene = Scene::default();
        let size = [48.0, 100.0];
        scene.begin(size, 0);
        let light = Paint::hex(0xffffff).fade(0.22).fade_up();
        for x in [12.0, 36.0] {
            scene.shapes.rect(Point(x, 50.0), [16.0, 100.0], 0.0, 0.0, light);
        }
        scene.shapes.mirror(1, size.map(f64::from), [false, true]);
        scene.flush();
        let image = renderer.readback(&scene, 48, 100)?;
        for y in 1..99 {
            let expected = (0.22 * ((f64::from(y) + 0.5) / 100.0).powi(2) * 255.0).round();
            for (x, row) in [(12, y), (36, 99 - y)] {
                let actual = f64::from(image.get_pixel(x, row)[0]);
                assert!((actual - expected).abs() <= 1.0, "{x}, {row}: {actual} vs {expected}");
            }
            assert_eq!(image.get_pixel(24, y).0, [0, 0, 0, 255]);
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu software adapter and installed fonts"]
    fn screen_effects_change_only_their_area_and_what_is_drawn_before_them() -> Result<()> {
        use crate::scene::Rect;
        use image::Rgba;
        use urg_client::screen::{Pass, Preset};

        let instance = Instance::default();
        let adapter = pollster::block_on(adapter(&instance, None, true))?;
        let mut renderer = pollster::block_on(Renderer::new(&adapter, SNAPSHOT_FORMAT, Weak::new()))?;
        let mut scene = Scene::default();
        let red = Arc::new(RgbaImage::from_pixel(8, 8, Rgba([200, 40, 40, 255])));
        scene.begin([120.0, 40.0], 0);
        scene.picture(&red, Rect::new(0.0, 0.0, 120.0, 40.0), 0.0, 1.0);
        let gray = Pass::Preset {
            preset: Preset::Grayscale,
            params: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        };
        scene.screen_effects(
            Rect::new(0.0, 0.0, 60.0, 40.0),
            0.0,
            vec![gray.clone(), gray],
            Vec::new(),
            false,
        );
        scene.picture(&red, Rect::new(20.0, 10.0, 20.0, 20.0), 0.0, 1.0);
        let image = renderer.readback(&scene, 120, 40)?;
        let [r, g, b, a] = image.get_pixel(5, 5).0;
        assert!(r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1 && a == 255, "{r} {g} {b} {a}");
        assert_eq!(image.get_pixel(90, 20).0, [200, 40, 40, 255], "outside the area");
        assert_eq!(image.get_pixel(30, 20).0, [200, 40, 40, 255], "drawn after the effects");
        assert!(renderer.screen.retained_bytes() >= 2 * 120 * 40 * 4);
        for (shift, expected) in [
            (0.0, [200, 40, 40, 255]),
            (1.0, [200, 200, 40, 255]),
            (2.0, [40, 200, 40, 255]),
            (3.0, [40, 200, 200, 255]),
            (4.0, [40, 40, 200, 255]),
            (5.0, [200, 40, 200, 255]),
            (5.5, [200, 40, 120, 255]),
        ] {
            scene.begin([120.0, 40.0], 0);
            scene.picture(&red, Rect::new(0.0, 0.0, 120.0, 40.0), 0.0, 1.0);
            let mut passes = if shift == 2.0 {
                vec![
                    Pass::Preset {
                        preset: Preset::Grayscale,
                        params: [0.0; 8]
                    };
                    16
                ]
            } else {
                Vec::new()
            };
            passes.push(Pass::Rainbow(shift));
            scene.screen_effects(Rect::new(0.0, 0.0, 60.0, 40.0), 0.0, passes, Vec::new(), false);
            let image = renderer.readback(&scene, 120, 40)?;
            let pixel = image.get_pixel(5, 5).0;
            assert!(
                pixel.into_iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1),
                "{shift} {pixel:?}"
            );
            assert_eq!(image.get_pixel(90, 20).0, [200, 40, 40, 255]);
        }
        scene.begin([120.0, 40.0], 0);
        scene.picture(&red, Rect::new(0.0, 0.0, 120.0, 40.0), 0.0, 1.0);
        scene.screen_effects(Rect::new(0.0, 0.0, 60.0, 40.0), 0.0, Vec::new(), Vec::new(), false);
        assert_eq!(
            renderer.readback(&scene, 120, 40)?.get_pixel(5, 5).0,
            [200, 40, 40, 255]
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu software adapter and installed fonts"]
    fn a_package_shader_reads_gl_coordinates_and_a_broken_one_is_left_out() -> Result<()> {
        use crate::scene::Rect;
        use image::Rgba;
        use urg_client::screen::Pass;
        use urg_client::screen::custom::Program;

        let instance = Instance::default();
        let adapter = pollster::block_on(adapter(&instance, None, true))?;
        let mut renderer = pollster::block_on(Renderer::new(&adapter, SNAPSHOT_FORMAT, Weak::new()))?;
        let mut scene = Scene::default();
        let red = Arc::new(RgbaImage::from_pixel(8, 8, Rgba([200, 40, 40, 255])));
        // The lower half of the stage turns blue where uv.y < 0.5, with the picture's red kept by amount.
        let source = "precision mediump float;\nvarying vec2 uv;\nuniform sampler2D screenTexture;\n\
                      uniform float amount; // %1.0%\nvoid main() { vec4 c = texture2D(screenTexture, uv);\n\
                      float s = 0.0; for (int i = 0; i < 4000; i++) s += 1.0;\n\
                      gl_FragColor = uv.y < 0.5 ? vec4(c.r * amount, 0.0, min(s, 1.0), 1.0) : c; }";
        let program = Program::prepare(source.as_bytes()).map_err(|e| anyhow::anyhow!("{e}"))?;
        let pass = Pass::Custom {
            program: 1,
            values: vec![[0.5, 0.0, 0.0, 0.0]],
        };
        scene.begin([120.0, 40.0], 0);
        scene.picture(&red, Rect::new(0.0, 0.0, 120.0, 40.0), 0.0, 1.0);
        let broken = Pass::Custom {
            program: 0,
            values: Vec::new(),
        };
        let programs = vec![Some("not glsl".to_owned()), Some(program.desktop)];
        scene.screen_effects(
            Rect::new(20.0, 0.0, 60.0, 40.0),
            0.0,
            vec![broken, pass],
            programs,
            false,
        );
        let image = renderer.readback(&scene, 120, 40)?;
        let [r, g, b, a] = image.get_pixel(50, 35).0;
        assert!(
            r.abs_diff(100) <= 2 && g == 0 && b == 255 && a == 255,
            "{r} {g} {b} {a}"
        );
        assert_eq!(
            image.get_pixel(50, 5).0,
            [200, 40, 40, 255],
            "the upper half is GL's uv.y > 0.5"
        );
        assert_eq!(image.get_pixel(10, 35).0, [200, 40, 40, 255], "outside the area");
        renderer.watch.check()?;
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu software adapter and installed fonts"]
    fn software_readback_restores_the_same_pixels_after_switching_views() -> Result<()> {
        let instance = Instance::default();
        let adapter = pollster::block_on(adapter(&instance, None, true))?;
        let mut renderer = pollster::block_on(Renderer::new(&adapter, SNAPSHOT_FORMAT, Weak::new()))?;
        let mut ui = Ui::default();
        let mut model = Model::new(&Options::try_parse_from([
            "urg-player",
            "--demo",
            "adx",
            "--at",
            "68.25",
            "--language",
            "en",
        ])?)?;
        // Suppressing the fixed prefix draws the same rings with full quads.
        // Different triangles can round interpolated coverage to an adjacent byte.
        ui.render(&mut model, [997.0, 641.0])?;
        assert!(ui.scene.stage.fixed_instances > 0);
        let ring = renderer.readback(&ui.scene, 997, 641)?;
        // The combo on the ring's disc goes after the fixed prefix (D809), so compare the shapes without it.
        let floor = std::mem::take(&mut ui.scene.floor);
        assert!(!floor.is_empty());
        let rings = renderer.readback(&ui.scene, 997, 641)?;
        ui.scene.stage.fixed_instances = 0;
        let quads = renderer.readback(&ui.scene, 997, 641)?;
        // A non-aligned row and a narrow intermediate window exercise stride,
        // atlas reuse, stage clipping and the per-frame upload buffer.
        let mut draw = |model: &mut Model, width, height| -> Result<RgbaImage> {
            ui.render(model, [width as f32, height as f32])?;
            renderer.readback(&ui.scene, width, height)
        };
        assert_eq!(ring.dimensions(), (997, 641));
        let difference = rings
            .as_raw()
            .iter()
            .zip(quads.as_raw())
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        assert!(
            difference.is_some_and(|d| d <= 1),
            "unexpected ring coverage difference {difference:?}"
        );
        assert_eq!(ring.get_pixel(0, 0).0, [13, 14, 22, 255]);
        assert!(ring.pixels().filter(|p| p.0[0] > 235 && p.0[1] < 140).count() > 1000);
        model.apply(Action::Switch(Field::Lines), false, None)?;
        model.wait_for_layout();
        let lines = draw(&mut model, 997, 641)?;
        let changed = ring.pixels().zip(lines.pixels()).filter(|(a, b)| a != b).count();
        assert!(changed > 3000, "only {changed} changed pixels");
        let portrait = draw(&mut model, 390, 844)?;
        assert_eq!(portrait.dimensions(), (390, 844));
        model.apply(Action::Switch(Field::Ring), false, None)?;
        model.wait_for_layout();
        let restored = draw(&mut model, 997, 641)?;
        let changed = ring.pixels().zip(restored.pixels()).filter(|(a, b)| a != b).count();
        assert_eq!(changed, 0, "restored view is not pixel-identical");
        Ok(())
    }
}
