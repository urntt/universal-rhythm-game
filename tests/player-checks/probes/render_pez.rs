//! Render trusted kit or Unary charts on an isolated virtual display using only the synthetic test skin.
//! Arguments: PEZ, local TrueType font, pixel stride, optional --unary, then either
//! [--stored-onset] and chart milliseconds, or --autoplay and one or more update rates in Hz.

use macroquad::prelude::*;
use prpr::{
    config::{Config, Mods},
    core::{Chart, NoteKind, Resource},
    fs::{ZipFileSystem, load_info},
    judge::{Judge, Judgement},
    scene::GameScene,
    ui::{FontArc, TextPainter, Ui},
};
use serde_json::json;
use std::{env, error::Error, fs};

const WIDTH: usize = 1350;
const HEIGHT: usize = 900;

// Advance the pinned judge with a deterministic song clock. Read its public
// event stream before updating the scene, as in GameScene. No real input,
// audio clock, player account or saved play result is involved.
fn autoplay(chart: &mut Chart, res: &mut Resource, offset: f64, hz: u32) -> Result<serde_json::Value, Box<dyn Error>> {
    if !(1..=240).contains(&hz) || !res.config.autoplay() {
        return Err("expected autoplay at 1 to 240 Hz".into());
    }
    chart.reset();
    let mut judge = Judge::new(chart);
    let mut bad = Vec::new();
    let mut holds = std::collections::BTreeMap::new();
    let mut hits = Vec::new();
    let mut scores = Vec::new();
    let fake = chart
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .filter(|note| note.fake)
        .count();
    let ticks = (res.track_length * f64::from(hz)).floor() as u32;
    for tick in 0..=ticks {
        res.time = (f64::from(tick) / f64::from(hz) - offset).max(0.);
        judge.update(res, chart, &mut bad);
        let before = hits.len();
        for (time, line, id, event) in judge.judgements.take() {
            let note = &chart.lines[line as usize].notes[id as usize];
            if note.fake || time != res.time {
                return Err("judgment on a fake note or unexpected clock".into());
            }
            let (kind, end) = match note.kind {
                NoteKind::Click => ("tap", note.time),
                NoteKind::Hold { end_time, .. } => ("hold", end_time),
                NoteKind::Flick => ("flick", note.time),
                NoteKind::Drag => ("drag", note.time),
            };
            // A successful Hold onset is a separate event. It must not
            // advance the combo until the judge actually settles the Hold.
            match event {
                Err(true) if kind == "hold" => {
                    if holds.insert((line, id), tick).is_some() {
                        return Err("duplicate Hold onset".into());
                    }
                }
                Ok(Judgement::Perfect) => {
                    let first = if kind == "hold" {
                        holds.remove(&(line, id)).ok_or("missing Hold onset")?
                    } else {
                        tick
                    };
                    hits.push(json!([line, kind, note.time, end, first, tick]));
                }
                _ => return Err("unexpected autoplay event".into()),
            }
        }
        if !bad.is_empty() || judge.combo() as usize != hits.len() {
            return Err("unexpected combo or bad note".into());
        }
        if before != hits.len() {
            scores.push(json!([tick, judge.combo(), judge.score()]));
        }
        chart.update(res);
    }
    if !holds.is_empty() {
        return Err("Hold still active at the end of the song".into());
    }
    let result = judge.result();
    Ok(json!({
        "hz": hz, "ticks": ticks, "offset": offset, "fake": fake, "hits": hits, "scores": scores,
        "score": result.score, "combo": result.max_combo, "count": result.num_of_notes,
        "accuracy": result.accuracy, "grades": result.counts,
    }))
}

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
    let play = args.next_if(|arg| arg == "--autoplay").is_some();
    let stored_onset = unary && !play && args.next_if(|arg| arg == "--stored-onset").is_some();
    let mut archive = ZipFileSystem::new(fs::read(&path)?)?;
    let info = runtime.block_on(load_info(&mut archive))?;
    let (mut chart, _, _) = runtime.block_on(GameScene::load_chart(&mut archive, &info))?;
    let mut config = Config::default();
    config.offline_mode = true;
    config.mods.set(Mods::AUTOPLAY, play);
    config.volume_sfx = 0.;
    config.offset = 0.;
    let offset = f64::from(chart.offset + info.offset);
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
    if play {
        let mut runs = Vec::new();
        for arg in args {
            runs.push(autoplay(&mut chart, &mut res, offset, arg.parse()?)?);
        }
        if runs.is_empty() {
            return Err("missing autoplay update rate".into());
        }
        fs::write("autoplay.json", serde_json::to_vec(&runs)?)?;
        return Ok(());
    }
    chart.reset();
    for time in args {
        let ms: u32 = time.parse()?;
        // Read the independent parser's actual onset. Each requested millisecond
        // has a single judged Drag or Hold in this fixture, possibly alongside a Tap or fakes.
        let seconds = f64::from(ms) / 1000.0;
        res.time = if stored_onset {
            let mut hits = chart
                .lines
                .iter()
                .flat_map(|line| &line.notes)
                .filter(|note| !note.fake && (note.time - seconds).abs() < 0.00001)
                .filter(|note| matches!(note.kind, NoteKind::Drag | NoteKind::Hold { .. }));
            let note = hits.next().ok_or("missing onset")?;
            let kind = match note.kind {
                NoteKind::Drag => "drag",
                NoteKind::Hold { .. } => "hold",
                _ => return Err("unexpected gesture at the requested onset".into()),
            };
            if hits.next().is_some() {
                return Err("ambiguous onset".into());
            }
            let event = json!({"time": note.time, "kind": kind});
            fs::write(format!("{ms}.json"), serde_json::to_vec(&event)?)?;
            note.time
        } else {
            seconds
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
