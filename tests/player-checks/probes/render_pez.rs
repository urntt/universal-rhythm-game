//! Render trusted kit or Unary charts on an isolated virtual display using only the synthetic test skin.
//! Arguments: PEZ, local TrueType font, pixel stride, optional --unary [--pbc-onset], then chart milliseconds.

use macroquad::prelude::*;
use prpr::{
    config::Config,
    core::{NoteKind, Resource},
    fs::{ZipFileSystem, load_info},
    scene::GameScene,
    ui::{FontArc, TextPainter, Ui},
};
use std::{env, error::Error, fs};

const WIDTH: usize = 1350;
const HEIGHT: usize = 900;

async fn draw(runtime: &tokio::runtime::Runtime) -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1).peekable();
    let path = args.next().ok_or("expected a PEZ path")?;
    let font = args.next().ok_or("expected a font path")?;
    let stride = args.next().ok_or("expected a sampling stride")?.parse::<usize>()?;
    if !(1..=32).contains(&stride) || stride % 2 == 0 || WIDTH % stride != 0 || HEIGHT % stride != 0 {
        return Err("invalid sampling stride".into());
    }
    // The pinned Phira decoder reports 163.388 s for Unary, 20.56 ms beyond the Ogg end granule.
    // Keep the original kit's duration check independent of this longer fixture.
    let unary = args.next_if(|arg| arg == "--unary").is_some();
    let (length, tolerance) = if unary { (163.388, 0.0005) } else { (16.0, 0.02) };
    let pbc_onset = unary && args.next_if(|arg| arg == "--pbc-onset").is_some();
    let mut archive = ZipFileSystem::new(fs::read(&path)?)?;
    let info = runtime.block_on(load_info(&mut archive))?;
    let (mut chart, _, _) = runtime.block_on(GameScene::load_chart(&mut archive, &info))?;
    let mut config = Config::default();
    config.aspect_ratio = Some(WIDTH as f32 / HEIGHT as f32);
    config.sample_count = 1;
    config.particle = false;
    config.preferred_sample_rate = Some(48000);
    config.audio_buffer_size = Some(1024);
    let blank = || Texture2D::from_rgba8(1, 1, &[0, 0, 0, 255]).into();
    let mut res = runtime.block_on(Resource::new(
        config,
        info,
        Box::new(archive),
        Some(blank()),
        blank(),
        blank(),
        true,
    ))?;
    let mut painter = TextPainter::new(FontArc::try_from_vec(fs::read(font)?)?, None);
    let viewport = (0, 0, WIDTH as i32, HEIGHT as i32);
    res.update_size(viewport);
    if screen_width() != WIDTH as f32
        || screen_height() != HEIGHT as f32
        || !res.track_length.is_finite()
        || (res.track_length - length).abs() > tolerance
    {
        return Err(format!("unexpected screen size or track length: {} s", res.track_length).into());
    }
    chart.reset();
    for time in args {
        let ms: u32 = time.parse()?;
        // A separate render at the time Phira assigned to a PBC onset, in addition to the exact millisecond.
        res.time = if pbc_onset {
            let onset = f64::from(ms as f32 / 1000.0);
            let hold = chart
                .lines
                .iter()
                .flat_map(|line| &line.notes)
                .find(|note| !note.fake && matches!(note.kind, NoteKind::Hold { .. }) && note.time == onset);
            hold.ok_or("missing PBC Hold at the expected onset")?.time
        } else {
            f64::from(ms) / 1000.0
        };
        chart.update(&mut res);
        {
            let mut ui = Ui::new(&mut painter, Some(viewport));
            set_camera(&res.camera);
            clear_background(BLACK);
            chart.render(&mut ui, &mut res);
            let pixels = get_screen_data();
            if (usize::from(pixels.width), usize::from(pixels.height)) != (WIDTH, HEIGHT) {
                return Err("unexpected framebuffer size".into());
            }
            // OpenGL reads bottom to top. Keep pixel centers in the same orientation as the URG canvas.
            let mut rgb = Vec::with_capacity((WIDTH / stride) * (HEIGHT / stride) * 3);
            for y in (stride / 2..HEIGHT).step_by(stride) {
                for x in (stride / 2..WIDTH).step_by(stride) {
                    let i = (y * WIDTH + x) * 4;
                    rgb.extend_from_slice(&pixels.bytes[i..i + 3]);
                }
            }
            fs::write(format!("{ms}.rgb"), rgb)?;
        }
        next_frame().await;
    }
    Ok(())
}

fn main() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("start local I/O runtime");
    let config = Conf {
        window_title: "Offline chart check".into(),
        window_width: WIDTH as i32,
        window_height: HEIGHT as i32,
        window_resizable: false,
        high_dpi: false,
        ..Default::default()
    };
    macroquad::Window::from_config(config, async move {
        if let Err(error) = draw(&runtime).await {
            eprintln!("failed: {error:?}");
            std::process::exit(1);
        }
    });
}
