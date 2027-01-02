//! Compare the nonblocking background layer with the live output clock in linear playback and short loops.

use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use clap::Parser;

use super::*;
use crate::Options;
use crate::model::{Action, Model};
use crate::private_audio as private;
use crate::scene::Layer;
use crate::ui::Ui;

const START: f64 = 0.5;
const STOP: f64 = 1.5;

#[derive(Default)]
struct Frames {
    submitted: usize,
    exact: usize,
    late: usize,
    missing: usize,
    wraps: usize,
    empty_wraps: usize,
}

fn draw(model: &mut Model, ui: &mut Ui) -> Result<(u64, u64, Option<u8>)> {
    model.sample_draw = true;
    ui.render(model, [800.0, 540.0])?;
    let sample = ui.scene.stage_time.context("missing visible time")?;
    let grid = Grid::default();
    let target = grid.frame_at(sample.visual).context("missing video time")?;
    let cover = model.song.as_ref().and_then(|song| song.cover.as_ref());
    let mut shown = None;
    for layer in &ui.scene.layers {
        if let Layer::Picture(picture) = layer {
            // Artwork may finish loading during playback. A static fallback
            // must never claim the video texture, even at the same dimensions.
            if cover.is_some_and(|art| {
                Arc::ptr_eq(&art.original, &picture.image)
                    || Arc::ptr_eq(art.background(model.view_settings().cover_blur), &picture.image)
            }) {
                ensure!(!picture.is_movie, "cover marked as a movie");
            } else if picture.is_movie {
                shown = Some(picture.image.get_pixel(0, 0).0);
            }
        }
    }
    if let Some(pixel) = shown {
        ensure!(
            pixel[0] < 90 && numbered_pixel(pixel[0]) == pixel,
            "unexpected background color {pixel:?} at {target}"
        );
    }
    Ok((sample.laps, target, shown.map(|pixel| pixel[0])))
}

fn source(frame: u64) -> u8 {
    (frame * 24 / u64::from(Grid::default().fps())).min(89) as u8
}

fn observe(model: &mut Model, ui: &mut Ui, seconds: f64, looping: bool) -> Result<()> {
    let range = model.song.as_ref().context("song")?.player.transport().loop_range();
    ensure!(range.is_some() == looping, "unexpected loop setting");
    let mode = if looping { "loop" } else { "linear" };
    let mut frames = Frames::default();
    let mut first = None;
    let mut previous = None;
    let mut misses = vec![0_u32];
    let start = Instant::now();
    while start.elapsed().as_secs_f64() < seconds {
        let now = Instant::now();
        model.poll();
        ensure!(model.is_playing() && model.live_output().is_some(), "playback stopped");
        let (lap, target, shown) = draw(model, ui)?;
        let wrapped = previous.is_some_and(|prior| prior < lap);
        if wrapped {
            misses.push(0);
        }
        previous = Some(lap);
        frames.submitted += 1;
        frames.wraps += usize::from(wrapped);
        if let Some(number) = shown {
            first.get_or_insert_with(|| start.elapsed());
            let earliest = target.saturating_sub(3);
            ensure!(
                (source(earliest)..=source(target)).contains(&number),
                "wrong video frame {number} at grid frame {target} on lap {lap}"
            );
            if number == source(target) {
                frames.exact += 1;
            } else {
                frames.late += 1;
            }
        } else {
            frames.missing += 1;
            misses[frames.wraps] += 1;
            frames.empty_wraps += usize::from(wrapped);
        }
        thread::sleep(Duration::from_millis(16).saturating_sub(now.elapsed()));
    }
    let first_ms = first.context("video never appeared")?.as_secs_f64() * 1000.0;
    println!(
        "Interactive video at {}x: draws={} exact={} late={} missing={} wraps={} empty_wraps={} \
         mode={mode} first_ms={first_ms:.2}",
        model.settings.rate,
        frames.submitted,
        frames.exact,
        frames.late,
        frames.missing,
        frames.wraps,
        frames.empty_wraps,
    );
    println!("Draws without video per lap (including partial laps): {misses:?}");
    ensure!(
        (frames.wraps > 0) == looping && frames.exact > 0,
        "missing {mode} playback evidence"
    );
    Ok(())
}

fn exercise(_root: &Path) -> Result<()> {
    let _server = private::Server::start()?;
    let options = Options::try_parse_from(["urg-player", "--demo", "adx", "--software", "--language", "en"])?;
    let size = match std::env::var("URG_LOOP_VIDEO_SIZE") {
        Err(std::env::VarError::NotPresent) => (64, 36),
        Ok(name) if name == "360p" => (640, 360),
        Ok(name) if name == "720p" => (1280, 720),
        _ => anyhow::bail!("URG_LOOP_VIDEO_SIZE must be 360p or 720p"),
    };
    println!("Numbered movie: {} x {}", size.0, size.1);
    let clip = encode_numbers(false, size, 90)?;
    preview(&options, clip.clone(), true)?;
    preview(&options, clip, false)
}

fn preview(options: &Options, clip: Arc<[u8]>, looping: bool) -> Result<()> {
    let mut model = Model::new(options)?;
    model.settings.rate = 1.5;
    model.settings.brightness = 100.0;
    model.settings.video = true;
    let song = model.song.as_mut().context("missing sample")?;
    ensure!(song.audio.is_some(), "missing demo track");
    song.movie = Some(Movie::new(clip, false));
    song.player.set_rate(0.0, model.settings.rate)?;
    if looping {
        song.player.begin_loop(0.0, START, STOP)?;
    } else {
        song.player.seek(0.0, 0.0)?;
    }
    let mut ui = Ui::default();
    let request = Instant::now();
    model.apply(Action::Toggle, false, None)?;
    let elapsed = request.elapsed().as_secs_f64() * 1000.;
    println!("Play request with loop={looping} returned after {elapsed:.2}ms");
    let video = model
        .song
        .as_ref()
        .and_then(|song| song.movie.as_ref())
        .context("missing movie")?;
    ensure!(video.session.is_some(), "video worker waits for the first draw");
    if !looping {
        // Stay inside the numbered source, including the time spent opening it.
        observe(&mut model, &mut ui, 2.3, false)?;
        model.pause();
        return wait_for_image(&mut model, &mut ui);
    }
    observe(&mut model, &mut ui, 4.0, true)?;
    model.apply(Action::Speed, false, None)?;
    ensure!(model.settings.rate != 1.5, "speed unchanged");
    let [a, b] = model.timeline;
    for target in [1.25, 0.625, 1.375, 0.75] {
        model.apply(Action::Seek, false, Some((target - a) / (b - a)))?;
    }
    observe(&mut model, &mut ui, 4.0, true)?;
    model.pause();
    wait_for_image(&mut model, &mut ui)?;
    // Force two exact observations independently of the wall time of the last lap.
    for at in [START, 1.25] {
        model.apply(Action::Seek, false, Some((at - a) / (b - a)))?;
        wait_for_image(&mut model, &mut ui)?;
    }
    model.apply(Action::Seek, false, Some((START - a) / (b - a)))?;
    let (_, target, shown) = draw(&mut model, &mut ui)?;
    ensure!(
        shown == Some(source(target)),
        "decoded loop start disappeared on rewind"
    );
    Ok(())
}

fn wait_for_image(model: &mut Model, ui: &mut Ui) -> Result<()> {
    let until = Instant::now() + SNAPSHOT_TIMEOUT;
    loop {
        let (_, target, shown) = draw(model, ui)?;
        if let Some(number) = shown {
            ensure!(number == source(target), "stale paused image");
            break;
        }
        ensure!(Instant::now() < until, "no paused image");
        thread::sleep(private::POLL);
    }
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb, pulseaudio and libasound2-plugins"]
fn numbered_video_follows_live_loop_and_speed_changes() -> Result<()> {
    private::isolated(
        "movie::tests::interactive::numbered_video_follows_live_loop_and_speed_changes",
        exercise,
    )
}
