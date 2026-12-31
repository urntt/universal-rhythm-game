#[cfg(target_os = "linux")]
mod interactive;
mod system;

use super::*;

#[test]
fn only_playing_can_briefly_keep_a_previous_frame() {
    let mut sample = Sample {
        index: 60,
        image: Arc::new(RgbaImage::new(8, 8)),
        last: false,
    };
    assert!(sample.visible(60, false));
    assert!(!sample.visible(59, true));
    assert!(!sample.visible(61, false));
    assert!(sample.visible(63, true));
    assert!(!sample.visible(64, true));
    sample.last = true;
    assert!(sample.visible(2048, false));
    assert!(!sample.visible(59, true));
}

// Match the browser probe. Red encodes the index, blue separates adjacent
// frames even after a one-step YUV rounding error on each channel.
fn numbered_pixel(frame: u8) -> [u8; 4] {
    [frame, 250 - frame, 65 + 16 * (frame % 4), 255]
}

// Encode only synthetic, numbered frames.
// A 24 fps source forces fractional boundaries on a 30 fps output grid.
pub(crate) fn numbered_clip(webm: bool) -> anyhow::Result<Arc<[u8]>> {
    encode_numbers(webm, (64, 36), 90)
}

fn encode_numbers(webm: bool, size: (u32, u32), frames: u8) -> anyhow::Result<Arc<[u8]>> {
    encode_at_rate(webm, size, frames, 24, &["-an"])
}

fn encode_at_rate(
    webm: bool,
    (w, h): (u32, u32),
    frames: u8,
    rate: u32,
    options: &[&str],
) -> anyhow::Result<Arc<[u8]>> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let dir = tempfile::tempdir()?;
    let path = dir.path().join(if webm { "sample.webm" } else { "sample.mp4" });
    let program = ffmpeg::installed().map_err(|_| anyhow::anyhow!("install FFmpeg or set URG_FFMPEG"))?;
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .env_remove("FFREPORT")
        .args([
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-s",
            "64x36",
            "-r",
            &rate.to_string(),
            "-pix_fmt",
            "rgb24",
            "-i",
            "pipe:0",
        ])
        .args(options)
        .args(["-threads", "1", "-g", "30"]);
    if (w, h) != (64, 36) {
        cmd.args(["-filter_threads", "1", "-vf"])
            .arg(format!("scale={w}:{h}:flags=neighbor"));
    }
    if webm {
        cmd.args([
            "-c:v",
            "libvpx-vp9",
            "-lossless",
            "1",
            "-pix_fmt",
            "gbrp",
            "-row-mt",
            "0",
        ]);
    } else {
        cmd.args(["-c:v", "libx264rgb", "-crf", "0", "-preset", "ultrafast"]);
    }
    let mut child = cmd.arg(&path).spawn()?;
    let mut input = child.stdin.take().expect("piped input");
    for frame in 0..frames {
        input.write_all(&numbered_pixel(frame)[..3].repeat(64 * 36))?;
    }
    drop(input);
    anyhow::ensure!(child.wait()?.success(), "could not encode the test video");
    Ok(std::fs::read(path)?.into())
}

fn check_grid(bytes: Arc<[u8]>) {
    let mut movie = Movie::new(bytes.clone(), true);
    let grid = Grid::default();
    let mut read = |index| {
        let image = movie
            .frame(grid.time(index), None, true, None)
            .expect("request")
            .expect("image");
        assert_eq!(image.dimensions(), (64, 36));
        image.get_pixel(0, 0).0
    };
    let continuous = (0..120_u64).map(&mut read).collect::<Vec<_>>();
    assert_eq!(continuous[0], numbered_pixel(0));
    assert_eq!(continuous[39], numbered_pixel(31));
    assert_eq!(continuous[119], numbered_pixel(89));
    for index in [39, 31, 0, 82, 10, 67, 30, 89, 98, 109, 117, 61, 1] {
        assert_eq!(read(index), continuous[index as usize], "jump to frame {index}");
    }

    // Starting past EOF uses a separate tail lookup. It must not poison a subsequent rewind.
    let mut end = Movie::new(bytes, true);
    let last = end.frame(120.0, None, true, None).expect("request").expect("image");
    assert_eq!(last.get_pixel(0, 0).0, continuous[119]);
    let held = end.frame(125.0, None, true, None).expect("request").expect("image");
    assert!(Arc::ptr_eq(&held, &last));
    let earlier = end.frame(1.3, None, true, None).expect("rewind").expect("image");
    assert_eq!(earlier.get_pixel(0, 0).0, continuous[39]);
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn seeks_match_sequential_mp4_and_hold_the_last_frame() -> anyhow::Result<()> {
    check_grid(numbered_clip(false)?);
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libvpx-vp9"]
fn seeks_match_sequential_webm_and_hold_the_last_frame() -> anyhow::Result<()> {
    check_grid(numbered_clip(true)?);
    Ok(())
}

// Some source times fall between slots and some on exact boundaries.
const VARIABLE_FRAMES: [u8; 23] = [
    0, 1, 4, 5, 14, 29, 42, 59, 61, 65, 66, 67, 87, 91, 115, 118, 121, 142, 143, 147, 161, 174, 179,
];

fn variable_rate_clip(webm: bool) -> anyhow::Result<Arc<[u8]>> {
    let keep = VARIABLE_FRAMES.map(|n| format!("eq(n,{n})")).join("+");
    let filter = format!("select='{keep}'");
    encode_at_rate(
        webm,
        (64, 36),
        180,
        60,
        &["-an", "-vf", &filter, "-fps_mode", "passthrough"],
    )
}

fn check_final_grid(webm: bool) -> anyhow::Result<()> {
    let bytes = variable_rate_clip(webm)?;
    let grid = Grid::default();
    let check = |movie: &mut Movie, index| {
        let image = movie
            .frame(grid.time(index), None, true, None)
            .expect("request")
            .expect("image");
        let frame = VARIABLE_FRAMES
            .into_iter()
            .rev()
            .find(|&n| {
                // WebM rounds timestamps to the nearest millisecond. MP4 keeps 1/60 s exactly.
                let millis = (u64::from(n) * 1000 + 30) / 60;
                if webm {
                    millis * 30 <= index * 1000
                } else {
                    u64::from(n) <= index * 2
                }
            })
            .expect("initial frame");
        assert_eq!(image.get_pixel(0, 0).0, numbered_pixel(frame), "grid slot {index}");
        image
    };
    let mut movie = Movie::new(bytes.clone(), true);
    for index in 0..=90 {
        check(&mut movie, index);
    }
    // The last source image falls *after* slot 89. Rewinding to it must restore the earlier image.
    for index in [89, 90, 31, 87, 91, 29, 60, 30, 89, 90] {
        check(&mut movie, index);
    }
    let mut jump = Movie::new(bytes, true);
    let end = check(&mut jump, 3600);
    assert!(Arc::ptr_eq(&end, &check(&mut jump, 3700)));
    check(&mut jump, 89);
    // The first empty slot can now be established more precisely, with no second tail decode.
    assert!(Arc::ptr_eq(&end, &check(&mut jump, 90)));
    check(&mut jump, 60);
    assert!(Arc::ptr_eq(&end, &check(&mut jump, 120)));
    check(&mut jump, 0);
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn variable_rate_mp4_preserves_the_last_image_and_earlier_slots() -> anyhow::Result<()> {
    check_final_grid(false)
}

#[test]
#[ignore = "requires FFmpeg with libvpx-vp9"]
fn variable_rate_webm_preserves_the_last_image_and_earlier_slots() -> anyhow::Result<()> {
    check_final_grid(true)
}

fn delayed_clip(webm: bool, audio: bool, wait: u32) -> anyhow::Result<Arc<[u8]>> {
    let keep = VARIABLE_FRAMES.map(|n| format!("eq(n,{n})")).join("+");
    let filter = format!("select='{keep}',setpts=PTS+{wait}");
    let mut options = Vec::new();
    if audio {
        let codec = if webm { "libopus" } else { "aac" };
        options.extend(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=mono:d=9", "-c:a", codec]);
    }
    options.extend(["-vf", &filter, "-fps_mode", "passthrough"]);
    encode_at_rate(webm, (64, 36), 180, 60, &options)
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb and AAC"]
fn delayed_mp4_waits_for_the_first_picture_after_a_rewind_with_or_without_audio() -> anyhow::Result<()> {
    check_delayed_clip(false)
}

#[test]
#[ignore = "requires FFmpeg with libvpx-vp9 and libopus"]
fn delayed_webm_respects_the_first_block_with_or_without_audio() -> anyhow::Result<()> {
    check_delayed_clip(true)
}

fn check_delayed_clip(webm: bool) -> anyhow::Result<()> {
    for audio in [true, false] {
        let bytes = delayed_clip(webm, audio, 15)?;
        let mut movie = Movie::new(bytes.clone(), true);
        for seconds in [0.0, 0.125, 0.25_f64.next_down()] {
            assert!(matches!(movie.frame(seconds, None, true, None), Ok(None)), "{seconds}");
            assert!(movie.session.is_none());
        }
        let check = |movie: &mut Movie, seconds, frame| {
            let image = movie.frame(seconds, None, true, None).expect("request").expect("image");
            assert_eq!(
                image.get_pixel(0, 0).0,
                numbered_pixel(frame),
                "{seconds}, audio {audio}"
            );
        };
        // Slot 8 is exactly 8/30 s. WebM's millisecond timestamps place picture 1 at 267 ms,
        // just after that boundary, whereas this MP4 has picture 1 exactly on it.
        let eighth = if webm { 0 } else { 1 };
        for (seconds, frame) in [(0.25, 0), (0.28, eighth), (0.3, 1), (1.55, 67), (3.85, 179)] {
            check(&mut movie, seconds, frame);
        }
        assert_eq!(movie.frame(0.125, None, true, None), Ok(None));
        assert!(!movie.pending());
        check(&mut movie, 0.25, 0);
        let mut direct = Movie::new(bytes, true);
        check(&mut direct, 1.55, 67);
        check(&mut direct, 0.3, 1);
        check(&mut direct, 0.28, eighth);
    }
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn delayed_mp4_prepares_only_the_visible_part_of_a_loop() -> anyhow::Result<()> {
    check_delayed_loop(false)
}

#[test]
#[ignore = "requires FFmpeg with libvpx-vp9"]
fn delayed_webm_prepares_only_the_visible_part_of_a_loop() -> anyhow::Result<()> {
    check_delayed_loop(true)
}

fn check_delayed_loop(webm: bool) -> anyhow::Result<()> {
    let bytes = delayed_clip(webm, false, 75)?;
    let mut movie = Movie::new(bytes, false);
    let before = Some(LoopRange::new(0.8, 1.25)?);
    for (seconds, playing, range) in [(0.74, true, None), (1.2, false, None), (1.2, true, before)] {
        assert_eq!(movie.frame(seconds, playing.then_some(1.0), true, range), Ok(None));
        assert!(movie.session.is_none());
    }
    let crossing = Some(LoopRange::new(0.8, 1.3)?);
    assert_eq!(movie.frame(0.8, Some(1.0), true, crossing), Ok(None));
    {
        let slot = ready_slot(&movie)?;
        assert!(slot.cache.get(36).is_none());
        assert!(slot.cache.get(37).is_some());
        assert_eq!(slot.cache.end_frame(), Some(38));
    }
    for (seconds, frame) in [(1.25, 0), (1.28, if webm { 0 } else { 1 })] {
        let _ = movie.frame(seconds, Some(1.0), true, crossing).expect("play");
        drop(ready_slot(&movie)?);
        let image = movie
            .frame(seconds, None, true, crossing)
            .expect("pause")
            .expect("cached");
        assert_eq!(image.get_pixel(0, 0).0, numbered_pixel(frame));
    }
    assert!(ready_slot(&movie)?.cache.complete());
    for playing in [true, false] {
        assert_eq!(
            movie.frame(1.25_f64.next_down(), playing.then_some(1.0), true, crossing),
            Ok(None)
        );
        assert!(!movie.pending());
    }
    let image = movie
        .frame(1.25, Some(1.0), true, crossing)
        .expect("wrap")
        .expect("cached");
    assert_eq!(image.get_pixel(0, 0).0, numbered_pixel(0));
    assert!(!movie.pending());
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn a_loop_across_eof_can_pause_rewind_and_resume_without_another_request() -> anyhow::Result<()> {
    let mut movie = Movie::new(variable_rate_clip(false)?, false);
    let grid = Grid::default();
    let range = Some(LoopRange::new(grid.time(86), grid.time(96))?);
    for index in 86..=90 {
        let _ = movie.frame(grid.time(index), Some(1.0), true, range).expect("play");
        drop(ready_slot(&movie)?);
    }
    // Pausing at A replaces the current sample. The loop should still know the whole ending.
    for (index, playing, frame) in [
        (86, false, 161),
        (95, false, 179),
        (89, true, 174),
        (90, true, 179),
        (94, true, 179),
        (95, true, 179),
        (86, true, 161),
    ] {
        let image = movie
            .frame(grid.time(index), playing.then_some(1.0), true, range)
            .expect("request")
            .ok_or_else(|| anyhow::anyhow!("missing cached slot {index}"))?;
        assert_eq!(image.get_pixel(0, 0).0, numbered_pixel(frame), "slot {index}");
        assert!(!movie.pending(), "another request at slot {index}");
    }
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb and AAC"]
fn the_last_image_survives_a_longer_audio_track() -> anyhow::Result<()> {
    let bytes = encode_at_rate(
        false,
        (64, 36),
        180,
        60,
        &["-f", "lavfi", "-i", "anullsrc=r=48000:cl=mono:d=9", "-c:a", "aac"],
    )?;
    let mut movie = Movie::new(bytes, true);
    for (time, frame) in [(8.0, 179), (120.0, 179), (2.5, 150), (3.0, 179), (0.0, 0)] {
        let image = movie.frame(time, None, true, None).expect("request").expect("image");
        assert_eq!(image.get_pixel(0, 0).0, numbered_pixel(frame), "time {time}");
    }
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn interactive_scrubs_finish_the_last_request_and_stop_cleanly() -> anyhow::Result<()> {
    let mut movie = Movie::new(numbered_clip(false)?, false);
    let start = std::time::Instant::now();
    for n in 0..120 {
        let at = if n % 2 == 0 { 3.5 } else { 0.1 };
        let _ = movie.frame(at, None, true, None).expect("request");
    }
    // A picture for an earlier request can still land first and mark the movie as changed, so wait for the
    // last request's own picture rather than for the first change.
    let ready = loop {
        if let Some(image) = movie.frame(1.3, None, true, None).expect("fetch") {
            break image;
        }
        assert!(start.elapsed() < SNAPSHOT_TIMEOUT, "ready image");
        movie.poll();
        thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(ready.get_pixel(0, 0).0, numbered_pixel(31));
    assert!(!movie.pending());
    assert!(movie.frame(0.0, None, true, None).expect("rewind").is_none());
    movie.reset();
    assert!(!movie.pending());
    assert!(movie.session.is_none());
    Ok(())
}

#[test]
fn bad_input_reports_once_and_stays_idle_until_explicit_retry() {
    let mut movie = Movie::new(Arc::from(&b"#EXTM3U"[..]), true);
    for time in [-1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(movie.frame(time, None, false, None), Ok(None));
        assert!(movie.session.is_none());
    }
    assert_eq!(movie.frame(0.0, None, false, None), Err(Issue::Unsupported));
    assert_eq!(movie.frame(0.0, None, false, None), Ok(None));
    assert!(!movie.pending());
    assert!(movie.session.is_none());
    movie.reset();
    assert_eq!(movie.frame(0.0, None, false, None), Err(Issue::Unsupported));
}

fn simai_clip(root: &std::path::Path, extra: &[&str]) -> anyhow::Result<crate::model::Model> {
    use crate::Options;
    use clap::Parser;

    let chart = root.join("maidata.txt");
    let clip = root.join("pv.mp4");
    std::fs::write(&chart, b"&title=Frame study\n&inote_5=(120){4}1,2,3,4,5,6,7,8,E")?;
    std::fs::write(&clip, numbered_clip(false)?)?;
    let args = ["urg-player", "--software", "--snapshot", "unused.png"];
    let mut options = Options::try_parse_from(args.into_iter().chain(extra.iter().copied()))?;
    options.files = vec![clip, chart];
    crate::model::Model::new(&options)
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn fast_preroll_prepares_the_first_two_draws_in_wall_time() -> anyhow::Result<()> {
    use anyhow::Context;

    let scratch = tempfile::tempdir()?;
    let mut model = simai_clip(scratch.path(), &[])?;
    fn video(model: &crate::model::Model) -> anyhow::Result<&Movie> {
        model.song.as_ref().and_then(|s| s.movie.as_ref()).context("movie")
    }
    // A typed rate can fall between the listed ones (D814).
    for (rate, stride) in [(4.0, 4), (2.5, 3), (1.37, 2), (0.83, 2), (0.25, 2)] {
        let song = model.song.as_mut().context("song")?;
        song.player.set_rate(0.0, rate)?;
        let movie = song.movie.as_mut().context("movie")?;
        movie.reset();
        movie.sync = false;
        let first = -PREROLL_SECONDS * rate;
        assert!(model.movie_frame(first.next_down(), true).is_none());
        assert!(model.movie_frame(first, false).is_none());
        assert!(video(&model)?.session.is_none());
        assert!(model.movie_frame(first, true).is_none());
        let slot = ready_slot(video(&model)?)?;
        assert_eq!(slot.target, Some(stride));
        let expected = slot.visible(stride, false).context("next draw")?;
        assert!(slot.visible(stride + 1, false).is_none());
        drop(slot);
        assert!(model.movie_frame(-0.001, true).is_none());
        let first = model.movie_frame(0.0, true).context("first image")?;
        assert_eq!(first.get_pixel(0, 0).0, numbered_pixel(0));
        let shown = model
            .movie_frame(Grid::default().time(stride), true)
            .context("second image")?;
        assert!(Arc::ptr_eq(&expected.image, &shown));
    }
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn simai_video_uses_the_sampled_position_and_respects_host_settings() -> anyhow::Result<()> {
    use crate::model::{Action, Model, Setting};
    use crate::scene::Layer;
    use crate::ui::Ui;

    let scratch = tempfile::tempdir()?;
    let mut model = simai_clip(scratch.path(), &["--no-video", "--at", "1.3"])?;
    let mut ui = Ui::default();
    let check = |model: &mut Model, ui: &mut Ui| -> anyhow::Result<_> {
        ui.render(model, [800.0, 540.0])?;
        Ok(ui.scene.layers.iter().find_map(|layer| match layer {
            Layer::Picture(picture) => Some((picture.image.get_pixel(0, 0).0, picture.gain)),
            _ => None,
        }))
    };
    assert_eq!(check(&mut model, &mut ui)?, None);
    model.apply(Action::Adjust(Setting::Brightness), false, Some(0.25))?;
    model.apply(Action::Adjust(Setting::Video), false, None)?;
    assert_eq!(check(&mut model, &mut ui)?, Some((numbered_pixel(31), 0.25)));
    model.apply(Action::Adjust(Setting::Compatibility), false, None)?;
    assert!(model.settings.video);
    assert_eq!(check(&mut model, &mut ui)?, None);
    model.apply(Action::Adjust(Setting::Compatibility), false, None)?;
    assert_eq!(check(&mut model, &mut ui)?, Some((numbered_pixel(31), 0.25)));
    model.apply(Action::Adjust(Setting::Brightness), false, Some(0.0))?;
    assert_eq!(check(&mut model, &mut ui)?, None);
    let movie = model
        .song
        .as_ref()
        .and_then(|s| s.movie.as_ref())
        .expect("attached movie");
    assert!(movie.session.is_none());
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn the_stage_video_and_timeline_share_a_single_observation_after_a_wrap() -> anyhow::Result<()> {
    use crate::model::{Action, Model};
    use crate::scene::Layer;
    use crate::ui::Ui;
    use anyhow::Context;
    use urg_client::stage::Stage;

    let scratch = tempfile::tempdir()?;
    let mut model = simai_clip(scratch.path(), &[])?;
    let mut ui = Ui::default();
    let mut render = |model: &mut Model, size| -> anyhow::Result<_> {
        model.sample_draw = true;
        ui.render(model, size)?;
        let sample = ui.scene.stage_time.context("stage timestamp")?;
        let grid = Grid::default();
        let index = grid.frame_at(sample.visual).context("video time")?;
        let source = (index * 24 / u64::from(grid.fps())).min(89) as u8;
        let frame = ui.scene.layers.iter().find_map(|layer| match layer {
            Layer::Picture(picture) => Some(picture.image.get_pixel(0, 0).0),
            _ => None,
        });
        assert_eq!(frame, Some(numbered_pixel(source)), "video frame {index}");
        let stage = ui
            .scene
            .layers
            .iter()
            .find_map(|layer| match layer {
                Layer::Stage(r, _) => Some([f64::from(r.w), f64::from(r.h)]),
                _ => None,
            })
            .context("playfield")?;
        let player = &model.song.as_ref().context("song")?.player;
        let mut direct = player.for_difficulty(player.id())?;
        direct.seek(0.0, sample.visual)?;
        let mut expected = Stage::default();
        expected.draw(
            &direct,
            direct.sample(0.0, None, 0.0).visual,
            stage,
            model.settings.active_layers(),
        );
        assert!(expected == ui.scene.stage, "different stage at {}", sample.visual);

        let elapsed = ui
            .scene
            .words
            .iter()
            .find_map(|w| w.value.strip_prefix("0:"))
            .context("elapsed time")?;
        Ok((sample, elapsed.parse::<f64>()?))
    };

    // Start a full lap in the past. Opening the decoder can advance the wall clock
    // significantly, but the footer must still show the time of this particular draw.
    let start = model.clock() - 0.5;
    model.settings.rate = 2.0;
    let player = &mut model.song.as_mut().context("song")?.player;
    player.set_rate(start, model.settings.rate)?;
    player.begin_loop(start, 0.5, 1.5)?;
    player.play(start);
    let (sample, at) = render(&mut model, [800.0, 540.0])?;
    assert!(sample.laps >= 1);
    assert_eq!((at * 100.0).round(), (sample.visual * 100.0).round());

    // Before a future anchor the clock holds the requested start. Only the picture
    // and the notes should get the offset, scaled by the new playback rate.
    let anchor = model.clock() + 60.0;
    model.settings.rate = 0.5;
    model.settings.offset_ms = 100;
    let player = &mut model.song.as_mut().context("song")?.player;
    player.pause(anchor);
    player.set_loop(anchor, None)?;
    player.set_rate(anchor, model.settings.rate)?;
    player.seek(anchor, 1.25)?;
    player.play(anchor);
    let (sample, at) = render(&mut model, [320.0, 280.0])?;
    assert_eq!((sample.visual, at), (1.3, 1.25));

    model.song.as_mut().context("song")?.player.pause(anchor);
    for target in [1.25, 3.5, 0.25, 2.0, 0.0] {
        model.timeline = [0.0, 4.0];
        model.apply(Action::Seek, false, Some(target / 4.0))?;
        let (sample, at) = render(&mut model, [800.0, 540.0])?;
        assert_eq!((sample.visual, at), (target, target));
    }
    Ok(())
}

#[test]
fn missing_and_broken_video_keep_the_cover_behind_the_playfield_after_a_seek() -> anyhow::Result<()> {
    use crate::Options;
    use crate::model::{Action, Model};
    use crate::scene::Layer;
    use crate::ui::Ui;
    use anyhow::Context;
    use clap::Parser;

    let root = tempfile::tempdir()?;
    let chart = root.path().join("maidata.txt");
    let cover = root.path().join("bg.png");
    let broken = root.path().join("pv.mp4");
    let color = image::Rgba([17, 42, 188, 255]);
    std::fs::write(&chart, b"&title=Cover\n&inote_5=(120){4}1,2,3,4,E")?;
    RgbaImage::from_pixel(4, 4, color).save(&cover)?;
    std::fs::write(&broken, b"not a movie")?;
    let mut options = Options::try_parse_from(["urg-player", "--snapshot", "unused.png", "--language", "en"])?;
    options.files = vec![chart, cover];
    let mut ui = Ui::default();
    for damaged in [false, true] {
        if damaged {
            options.files.push(broken.clone());
        }
        let mut model = Model::new(&options)?;
        for target in [0.5, 1.25, 0.0] {
            model.timeline = [0.0, 2.0];
            model.apply(Action::Seek, false, Some(target / 2.0))?;
            model.sample_draw = true;
            ui.render(&mut model, [800.0, 540.0])?;
            let sample = ui.scene.stage_time.context("stage timestamp")?;
            assert_eq!(sample.visual, target);
            assert!(ui.scene.stage.batch.instances() > 0);
            // Ignore the small duplicate of this cover next to the song title.
            let background = ui.scene.layers.iter().find_map(|layer| match layer {
                Layer::Picture(picture) if picture.area.w > 700.0 => Some(picture.image.get_pixel(0, 0)),
                _ => None,
            });
            assert_eq!(background, Some(&color));
            let issue = model.song.as_ref().context("song")?.issues.video;
            assert_eq!(issue, damaged.then_some(Issue::Unsupported));
        }
    }
    Ok(())
}

#[test]
fn loop_hits_can_cover_a_restart_without_stopping_forward_decoding() -> anyhow::Result<()> {
    let session = Session {
        shared: Arc::new(Shared::default()),
        worker: None,
    };
    let range = Some(LoopRange::new(0.5, 0.6)?);
    let image = Arc::new(RgbaImage::new(2, 2));
    let sample = |index| Sample {
        index,
        image: image.clone(),
        last: false,
    };
    {
        let mut slot = session.shared.lock();
        slot.sample = Some(sample(15));
    }
    let request = |target, playing: bool, range| {
        session
            .request(target, playing.then_some(1.0), false, range)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))
    };
    assert!(request(15, false, range)?.is_some());
    assert!(!session.shared.lock().pending());
    session.shared.lock().sample = Some(sample(17));
    assert!(request(17, true, range)?.is_some());
    assert!(request(15, true, range)?.is_some_and(|frame| Arc::ptr_eq(&image, &frame)));
    assert!(session.shared.lock().pending(), "partial loop must keep decoding");
    assert_eq!(session.shared.lock().target, Some(16));
    assert!(request(15, false, range)?.is_some());
    assert!(!session.shared.lock().pending(), "no decoding needed while paused");

    session.shared.lock().cache.insert(&sample(16));
    for target in [17, 15, 16, 17, 15] {
        assert!(request(target, true, range)?.is_some());
        assert!(!session.shared.lock().pending(), "a complete loop should not reopen");
    }
    assert!(request(17, false, None)?.is_none());
    assert!(session.shared.lock().pending());
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn restarting_near_the_end_of_a_second_only_reads_the_requested_frame() -> anyhow::Result<()> {
    use std::cell::Cell;

    let clip = numbered_clip(false)?;
    let source = ffmpeg::Source::stage(&clip, false, || false).map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    let mut decoder = decoder::Decoder::new(backend::Source::ffmpeg(source), false);
    let count = Cell::new(0);
    let received = |_: &Sample| count.set(count.get() + 1);
    let target = decoder
        .read(59, None, || false, received)
        .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    assert_eq!(target.image.get_pixel(0, 0).0, numbered_pixel(47));
    assert_eq!(count.get(), 1);
    // A new loop can still need slots before the current draw, especially
    // after an expensive open or when playback advances by more than one frame.
    count.set(0);
    let earlier = decoder
        .read(
            28,
            Some(LoopRead {
                first_needed: 25,
                last: 44,
            }),
            || false,
            received,
        )
        .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    assert_eq!(earlier.image.get_pixel(0, 0).0, numbered_pixel(22));
    assert_eq!(count.get(), 4);
    let following = decoder
        .read(30, None, || false, received)
        .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    assert_eq!(following.image.get_pixel(0, 0).0, numbered_pixel(24));
    assert_eq!(count.get(), 6);
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn a_seek_beyond_a_subsecond_clip_still_finds_its_last_frame() -> anyhow::Result<()> {
    let mut movie = Movie::new(encode_numbers(false, (64, 36), 6)?, true);
    for (slot, expected) in [(29, 5), (59, 5), (2, 1), (0, 0)] {
        let frame = movie
            .frame(Grid::default().time(slot), None, true, None)
            .map_err(|issue| anyhow::anyhow!("frame {slot}: {issue:?}"))?
            .ok_or_else(|| anyhow::anyhow!("missing frame {slot}"))?;
        assert_eq!(frame.get_pixel(0, 0).0, numbered_pixel(expected));
    }
    Ok(())
}

fn ready_slot(movie: &Movie) -> anyhow::Result<MutexGuard<'_, Slot>> {
    let shared = &movie
        .session
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("no video session"))?
        .shared;
    let (slot, _) = shared
        .wake
        .wait_timeout_while(shared.lock(), SNAPSHOT_TIMEOUT, |s| s.pending())
        .map_err(|_| anyhow::anyhow!("worker stopped"))?;
    assert!(!slot.pending());
    assert_eq!(slot.issue, None);
    Ok(slot)
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn preroll_prepares_the_first_image_but_never_draws_it_early() -> anyhow::Result<()> {
    let bytes = numbered_clip(false)?;
    let mut snapshot = Movie::new(bytes.clone(), true);
    assert_eq!(snapshot.frame(-0.1, Some(1.0), true, None), Ok(None));
    assert!(snapshot.session.is_none());

    let mut movie = Movie::new(bytes, false);
    let negative = Some(LoopRange::new(-0.6, -0.1)?);
    for (seconds, playing, range) in [
        (-0.501, true, None),
        (-0.2, false, None),
        (-0.2, true, negative),
        (f64::NAN, true, None),
    ] {
        assert_eq!(movie.frame(seconds, playing.then_some(1.0), true, range), Ok(None));
        assert!(movie.session.is_none());
    }
    assert_eq!(movie.frame(-0.5, Some(1.0), true, None), Ok(None));
    let ready = ready_slot(&movie)?
        .visible(0, false)
        .ok_or_else(|| anyhow::anyhow!("no first frame"))?;
    assert_eq!(movie.frame(-0.1, Some(1.0), true, None), Ok(None));
    assert_eq!(movie.frame(-0.01, None, true, None), Ok(None));
    let image = movie
        .frame(0.0, Some(1.0), true, None)
        .map_err(|e| anyhow::anyhow!("{e:?}"))?
        .ok_or_else(|| anyhow::anyhow!("missing frame at zero"))?;
    assert!(Arc::ptr_eq(&ready.image, &image));
    assert_eq!(image.get_pixel(0, 0).0, numbered_pixel(0));
    Ok(())
}

fn partial_loop() -> anyhow::Result<(Session, Option<LoopRange>)> {
    let session = Session {
        shared: Arc::new(Shared::default()),
        worker: None,
    };
    let range = Some(LoopRange::new(0.5, 1.5)?);
    {
        let mut slot = session.shared.lock();
        slot.select_loop(range);
        for index in 15..24 {
            slot.cache.insert(&sample(index));
        }
        assert_eq!(slot.cache.first_needed(15), Some(24));
    }
    Ok((session, range))
}

fn sample(index: u64) -> Sample {
    Sample {
        index,
        image: Arc::new(RgbaImage::new(1280, 720)),
        last: false,
    }
}

// Finish each pending read between draws, without an actual process or scheduler.
// Use distinct 720p images so a full loop prefix cannot absorb the test window.
fn finish_reads(session: &Session) {
    let mut slot = session.shared.lock();
    for _ in 0..=MAX_LOOKAHEAD {
        if !slot.pending() {
            return;
        }
        let index = slot.read_index(None).expect("pending read");
        let frame = sample(index);
        slot.cache.insert(&frame);
        assert!(slot.publish(frame));
    }
    assert!(!slot.pending(), "unbounded prefetch");
}

fn draw_steps(session: &Session, range: Option<LoopRange>, indices: &[u64]) -> anyhow::Result<()> {
    for (draw, &index) in indices.iter().enumerate() {
        let exact = session.shared.lock().visible(index, false);
        let image = session
            .request(index, Some(1.0), false, range)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
        if draw >= 3 {
            let frame =
                exact.ok_or_else(|| anyhow::anyhow!("missed exact frame {index} after {:?}", &indices[..draw]))?;
            assert!(image.is_some_and(|shown| Arc::ptr_eq(&shown, &frame.image)));
        }
        finish_reads(session);
    }
    Ok(())
}

#[test]
fn changing_speed_during_preroll_revises_the_first_estimate() -> anyhow::Result<()> {
    let session = Session {
        shared: Arc::new(Shared::default()),
        worker: None,
    };
    for (index, speed, last) in [
        (60, 1.0, 62),
        (60, 4.0, 64),
        (61, 4.0, 65),
        (62, 4.0, 65),
        (63, 4.0, 65),
    ] {
        session
            .request(index, Some(speed), false, None)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
        finish_reads(&session);
        let slot = session.shared.lock();
        assert!(slot.visible(index, false).is_some());
        assert_eq!(slot.sample.as_ref().map(|frame| frame.index), Some(last));
        assert!(!slot.pending());
    }
    Ok(())
}

#[test]
fn a_jittery_four_slot_cadence_does_not_restart_lookahead_on_every_other_draw() -> anyhow::Result<()> {
    let session = Session {
        shared: Arc::new(Shared::default()),
        worker: None,
    };
    // At 4x and 30 Hz a draw just before a grid boundary can turn 4 + 4 into 3 + 5.
    for index in [20, 23, 28, 31, 36, 39, 44, 47, 52] {
        let exact = session.shared.lock().visible(index, false);
        let image = session
            .request(index, Some(4.0), false, None)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
        if index >= 31 {
            let frame = exact.ok_or_else(|| anyhow::anyhow!("missed exact frame {index}"))?;
            assert!(image.is_some_and(|shown| Arc::ptr_eq(&shown, &frame.image)));
        }
        finish_reads(&session);
        let slot = session.shared.lock();
        assert!(slot.visible(index, false).is_some());
        assert!(slot.visible(index + 6, false).is_none());
    }
    for index in [56, 60] {
        session
            .request(index, Some(4.0), false, None)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
        finish_reads(&session);
    }
    let slot = session.shared.lock();
    assert_eq!(slot.target, Some(64));
    assert_eq!(slot.recent.iter().flatten().count(), 4);
    Ok(())
}

#[test]
fn fast_playback_can_prepare_the_next_lap_between_short_draws() -> anyhow::Result<()> {
    let (session, range) = partial_loop()?;
    // 60 Hz draws advance two slots each, but at 4x the loop prefix still lasts only 75 ms.
    for index in [33, 35, 37, 39, 41] {
        session
            .request(index, Some(4.0), false, range)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
        finish_reads(&session);
    }
    let slot = session.shared.lock();
    assert_eq!(slot.target, Some(24));
    assert!(slot.visible(24, false).is_some());
    for index in 41..=44 {
        assert!(slot.visible(index, false).is_some());
    }
    Ok(())
}

#[test]
fn fast_linear_draws_receive_exact_images_even_with_alternating_steps() -> anyhow::Result<()> {
    for indices in [
        [20, 23, 26, 29, 32, 35, 38, 41],
        [20, 24, 28, 32, 36, 40, 44, 48],
        [20, 22, 25, 27, 30, 32, 35, 37],
    ] {
        let session = Session {
            shared: Arc::new(Shared::default()),
            worker: None,
        };
        draw_steps(&session, None, &indices)?;
    }
    Ok(())
}

#[test]
fn extra_video_slots_survive_duplicate_draws_and_retire_at_normal_speed() -> anyhow::Result<()> {
    let session = Session {
        shared: Arc::new(Shared::default()),
        worker: None,
    };
    let draw = |index, playing: bool| {
        session
            .request(index, playing.then_some(1.0), false, None)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))
    };
    draw_steps(&session, None, &[12, 16, 16, 20, 20])?;
    {
        let slot = session.shared.lock();
        assert_eq!(slot.target, Some(24));
        for index in 20..=24 {
            assert!(slot.visible(index, false).is_some());
        }
        assert!(slot.visible(19, false).is_none());
        assert!(slot.visible(25, false).is_none());
    }
    // A pause can inspect the entire prepared window without moving the decoder.
    for index in [20, 23, 24, 20] {
        let frame = session.shared.lock().visible(index, false).expect("prepared image");
        assert!(draw(index, false)?.is_some_and(|image| Arc::ptr_eq(&frame.image, &image)));
        assert!(!session.shared.lock().pending());
    }
    draw_steps(&session, None, &[20, 21, 22, 23])?;
    {
        let slot = session.shared.lock();
        assert_eq!(slot.target, Some(25));
        assert_eq!(slot.recent.iter().flatten().count(), LOOKAHEAD);
        assert!(slot.visible(22, false).is_none());
        assert!(slot.visible(23, false).is_some());
    }
    assert!(draw(26, false)?.is_none(), "a paused draw may not hold an older image");
    finish_reads(&session);
    assert_eq!(session.shared.lock().target, Some(26));
    // Slowing down without pausing also releases the extra images.
    draw_steps(&session, None, &[26, 30, 34, 35, 36, 37, 38])?;
    assert_eq!(session.shared.lock().target, Some(40));
    assert_eq!(session.shared.lock().recent.iter().flatten().count(), LOOKAHEAD);
    for seek in [84, 24] {
        let _ = draw(seek, true)?;
        finish_reads(&session);
        assert_eq!(session.shared.lock().target, Some(seek + LOOKAHEAD as u64));
    }
    Ok(())
}

#[test]
fn fast_loop_draws_read_beyond_the_cached_prefix_before_crossing_it() -> anyhow::Result<()> {
    let (session, range) = partial_loop()?;
    draw_steps(&session, range, &[15, 19, 23, 27, 31, 35, 39, 43, 15, 19, 23, 27])?;
    let slot = session.shared.lock();
    assert_eq!(slot.cache.first_needed(15), Some(24));
    assert!(slot.visible(27, false).is_some());
    assert!(slot.visible(31, false).is_some());
    assert!(slot.visible(32, false).is_none());
    Ok(())
}

#[test]
fn a_complete_fast_tail_can_start_the_next_lap_before_another_draw() -> anyhow::Result<()> {
    for (previous, current) in [(37, 41), (39, 42)] {
        let (session, range) = partial_loop()?;
        draw_steps(&session, range, &[previous, current])?;
        let slot = session.shared.lock();
        assert_eq!(slot.target, Some(24), "waited for a second draw at {current}");
        assert_eq!(slot.sample.as_ref().map(|s| s.index), Some(24));
        assert!(!slot.pending(), "the restart should only load the first gap");
        let tail: Vec<_> = (current..=44)
            .map(|index| slot.visible(index, false).expect("retained image"))
            .collect();
        drop(slot);
        for frame in tail {
            let shown = session
                .request(frame.index, Some(1.0), false, range)
                .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
            assert!(shown.is_some_and(|image| Arc::ptr_eq(&frame.image, &image)));
            let slot = session.shared.lock();
            assert_eq!(slot.target, Some(24));
            assert!(!slot.pending());
        }
        draw_steps(&session, range, &[15, 19, 23, 27])?;
    }
    Ok(())
}

#[test]
fn restarting_a_fast_loop_must_not_drop_an_intermediate_or_visible_image() -> anyhow::Result<()> {
    let (session, _) = partial_loop()?;
    let mut slot = session.shared.lock();
    slot.observe(Some((37, 1.0)));
    slot.observe(Some((41, 1.0)));
    slot.sample = Some(sample(44));
    slot.recent[..4].clone_from_slice(&[43, 42, 41, 40].map(|i| Some(sample(i))));
    assert!(
        slot.request_index(40) >= 40,
        "five tail images cannot survive the restart"
    );
    for indices in [[43, 41, 40, 39], [43, 42, 40, 41]] {
        // First 42 is missing. Then 41 would be evicted by publishing 24.
        slot.recent[..4].clone_from_slice(&indices.map(|i| Some(sample(i))));
        assert!(slot.request_index(41) >= 41, "unsafe restart with {indices:?}");
    }
    Ok(())
}

#[test]
fn frames_before_the_first_gap_cannot_displace_the_tail_during_a_restart() -> anyhow::Result<()> {
    for terminal in [false, true] {
        let (session, _) = partial_loop()?;
        let mut slot = session.shared.lock();
        slot.observe(Some((37, 1.0)));
        slot.observe(Some((41, 1.0)));
        slot.sample = Some(sample(44));
        slot.recent[..4].clone_from_slice(&[43, 42, 41, 40].map(|i| Some(sample(i))));
        slot.target = Some(slot.request_index(41));
        assert_eq!(slot.target, Some(24));
        // A retained stream can first deliver an earlier image. Only the
        // requested frame or an EOF image covering it may take a slot.
        let mut earlier = sample(23);
        earlier.last = terminal;
        assert_eq!(slot.publish(earlier), terminal);
        if !terminal {
            assert!(slot.publish(sample(24)));
        }
        assert!(!slot.pending());
        for index in 41..=44 {
            assert_eq!(slot.visible(index, false).map(|s| s.index), Some(index));
        }
    }
    Ok(())
}

#[test]
fn the_worker_can_restart_before_the_last_loop_frame_leaves_the_screen() -> anyhow::Result<()> {
    let (session, range) = partial_loop()?;
    let draw = |index, playing: bool| {
        session
            .request(index, playing.then_some(1.0), false, range)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))
    };
    let a = sample(43);
    let b = sample(44);
    let next = sample(24);
    {
        let mut slot = session.shared.lock();
        slot.sample = Some(a.clone());
        slot.target = Some(44);
        assert!(slot.publish(b.clone()));
    }
    assert!(draw(43, true)?.is_some_and(|image| Arc::ptr_eq(&image, &a.image)));
    {
        let mut slot = session.shared.lock();
        assert_eq!(slot.target, Some(24), "restart before the visible wrap");
        assert!(slot.pending());
        assert!(slot.publish(next.clone()));
    }
    for frame in [&a, &b] {
        assert!(draw(frame.index, true)?.is_some_and(|image| Arc::ptr_eq(&image, &frame.image)));
    }
    assert!(draw(15, true)?.is_some_and(|image| !Arc::ptr_eq(&image, &next.image)));
    assert!(draw(24, true)?.is_some_and(|image| Arc::ptr_eq(&image, &next.image)));
    {
        let mut slot = session.shared.lock();
        assert_eq!(slot.target, Some(26));
        assert!(slot.publish(sample(25)));
        assert!(slot.publish(sample(26)));
    }
    assert!(draw(24, true)?.is_some_and(|image| Arc::ptr_eq(&image, &next.image)));
    assert!(draw(24, false)?.is_some_and(|image| Arc::ptr_eq(&image, &next.image)));
    assert!(!session.shared.lock().pending());
    assert!(draw(31, false)?.is_none());
    assert!(session.shared.lock().pending());
    Ok(())
}

#[test]
fn the_last_displayed_loop_hit_can_cover_a_brief_restart_delay() -> anyhow::Result<()> {
    let (session, range) = partial_loop()?;
    session.shared.lock().sample = Some(sample(44));
    let draw = |index, playing: bool| {
        session
            .request(index, playing.then_some(1.0), false, range)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))
    };
    let hit = draw(23, true)?.expect("last cached frame");
    for index in 24..=26 {
        assert!(
            draw(index, true)?.is_some_and(|image| Arc::ptr_eq(&image, &hit)),
            "gap at {index}"
        );
        let slot = session.shared.lock();
        assert_eq!(slot.target, Some(index));
        assert!(slot.pending());
        assert!(slot.visible(index, false).is_none());
    }
    assert!(draw(27, true)?.is_none(), "older than the playback allowance");
    assert!(draw(23, true)?.is_some());
    assert!(draw(24, false)?.is_none(), "do not hold a frame on pause");
    assert!(draw(24, true)?.is_none(), "resuming after a seek needs a fresh image");
    Ok(())
}

#[test]
fn a_cached_hold_never_replaces_a_newer_frame_or_survives_a_loop_change() -> anyhow::Result<()> {
    let (session, range) = partial_loop()?;
    session.shared.lock().sample = Some(sample(44));
    let draw = |index, range| {
        session
            .request(index, Some(1.0), false, range)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))
    };
    let hit = draw(22, range)?.expect("cached frame");
    assert!(draw(24, range)?.is_some_and(|image| Arc::ptr_eq(&image, &hit)));
    let next = sample(24);
    assert!(session.shared.lock().publish(next.clone()));
    for index in [24, 25] {
        assert!(draw(index, range)?.is_some_and(|image| Arc::ptr_eq(&image, &next.image)));
    }

    // Another lap followed by a new selection must not keep a stale cached hit.
    let _ = draw(23, range)?;
    session.shared.lock().sample = Some(sample(44));
    assert!(draw(24, Some(LoopRange::new(0.8, 1.5)?))?.is_none());
    Ok(())
}

#[test]
fn a_loop_prefetch_cannot_skip_the_next_display_or_cancel_on_its_arrival() -> anyhow::Result<()> {
    for index in [27, 28, 29, 42] {
        let (session, range) = partial_loop()?;
        let draw = |at| {
            session
                .request(at, Some(1.0), false, range)
                .map_err(|issue| anyhow::anyhow!("{issue:?}"))
        };
        session.shared.lock().sample = Some(sample(index));
        assert!(draw(index)?.is_some());
        let read = {
            let slot = session.shared.lock();
            assert_eq!(slot.target, Some(index + 2));
            assert_eq!(slot.read_index(None), Some(index + 1), "opening at {index}");
            assert_eq!(slot.read_index(Some(45)), Some(index + 1), "rewind at {index}");
            slot.read_index(Some(index + 1)).expect("forward read")
        };
        // A draw while opening the pipe asks for the first prefetch slot.
        let _ = draw(index + 1)?;
        let next = sample(index + 1);
        {
            let mut slot = session.shared.lock();
            assert!(can_follow(read, slot.target.expect("pending")));
            assert!(slot.publish(next.clone()));
        }
        assert!(draw(index + 1)?.is_some_and(|image| Arc::ptr_eq(&image, &next.image)));
    }
    Ok(())
}

#[test]
fn a_loop_catches_up_after_a_miss_without_waiting_for_a_duplicate_draw() -> anyhow::Result<()> {
    let (session, range) = partial_loop()?;
    let draw = |index, playing: bool| {
        session
            .request(index, playing.then_some(1.0), false, range)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))
    };
    // At high playback rates each grid slot may be requested only once.
    assert!(draw(28, true)?.is_none());
    {
        let mut slot = session.shared.lock();
        assert!(slot.publish(sample(28)));
        for next in 29..=30 {
            assert!(slot.pending(), "no prefetch for {next} after the first exact image");
            assert_eq!(slot.read_index(None), Some(next));
            assert!(slot.publish(sample(next)));
        }
        assert!(!slot.pending());
        for index in 28..=30 {
            assert!(slot.visible(index, false).is_some());
        }
    }
    assert!(draw(29, true)?.is_some());
    assert!(draw(31, false)?.is_none());
    let mut slot = session.shared.lock();
    assert!(slot.publish(sample(31)));
    assert!(!slot.pending(), "a paused seek needs only one frame");
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn a_single_loop_draw_fills_only_the_visible_window_after_a_seek() -> anyhow::Result<()> {
    let grid = Grid::default();
    let range = Some(LoopRange::new(0.5, 1.5)?);
    // Nine distinct 720p images fill the cache before the first seek target.
    // The small clip also exercises an empty prefix that grows as frames arrive.
    for size in [(64, 36), (1280, 720)] {
        let mut movie = Movie::new(encode_numbers(false, size, 90)?, false);
        for first in [28, 36, 43] {
            let _ = movie.frame(grid.time(first), Some(1.0), true, range).expect("seek");
            let last = (first + LOOKAHEAD as u64).min(44);
            let slot = ready_slot(&movie)?;
            assert_eq!(slot.sample.as_ref().map(|s| s.index), Some(last));
            for index in first..=last {
                let frame = slot.visible(index, false).expect("missing exact loop image");
                let source = (index * 24 / u64::from(grid.fps())) as u8;
                assert_eq!(frame.image.get_pixel(0, 0).0, numbered_pixel(source));
            }
            assert!(slot.visible(last + 1, false).is_none(), "unbounded loop prefetch");
            drop(slot);
            assert!(
                movie
                    .frame(grid.time(first), None, true, range)
                    .expect("pause")
                    .is_some()
            );
            assert!(!movie.pending());
        }
    }
    Ok(())
}

#[test]
fn a_single_draw_orders_both_loop_prefetch_slots_across_a_second() -> anyhow::Result<()> {
    let (session, range) = partial_loop()?;
    let first = sample(28);
    session.shared.lock().sample = Some(first.clone());
    let _ = session
        .request(28, Some(1.0), false, range)
        .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    let mut slot = session.shared.lock();
    for index in [29, 30] {
        assert_eq!(slot.read_index(None), Some(index));
        assert!(slot.publish(sample(index)));
    }
    assert!(!slot.pending());
    assert!(
        slot.visible(28, false)
            .is_some_and(|s| Arc::ptr_eq(&s.image, &first.image))
    );
    assert!(slot.visible(29, false).is_some());
    assert!(slot.visible(30, false).is_some());
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn opening_a_loop_pipe_survives_a_draw_before_its_first_frame() -> anyhow::Result<()> {
    use std::cell::Cell;

    let source =
        ffmpeg::Source::stage(&numbered_clip(false)?, false, || false).map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    let mut decoder = decoder::Decoder::new(backend::Source::ffmpeg(source), false);
    let (session, range) = partial_loop()?;
    let draw = |index| {
        session
            .request(index, Some(1.0), false, range)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))
    };
    for index in [27, 28] {
        let ready = decoder
            .read(index, None, || false, |_| {})
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
        session.shared.lock().sample = Some(ready);
        // Simulate a read at the other end of the lap that did not reach the presentation slot.
        decoder
            .read(44, None, || false, |_| {})
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
        assert!(draw(index)?.is_some());
        let (read, first) = {
            let slot = session.shared.lock();
            let read = slot.read_index(decoder.next_index()).expect("prefetch");
            (read, slot.loop_read(read))
        };
        let opened = Cell::new(false);
        let cancel = || {
            // Decoder::decode polls before opening the stream, then again before taking a frame.
            if opened.replace(true) && session.shared.lock().target == Some(index + 2) {
                let _ = draw(index + 1).expect("advance one display slot");
            }
            !can_follow(read, session.shared.lock().target.expect("pending request"))
        };
        let frame = decoder
            .read(read, first, cancel, |_| {})
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
        assert_eq!(frame.index, index + 1);
        let expected = ((index + 1) * 24 / u64::from(Grid::default().fps())) as u8;
        assert_eq!(frame.image.get_pixel(0, 0).0, numbered_pixel(expected));
        assert!(session.shared.lock().publish(frame.clone()));
        assert!(draw(index + 1)?.is_some_and(|image| Arc::ptr_eq(&image, &frame.image)));
        assert_eq!(decoder.next_index(), Some(index + 2));
    }
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn a_loop_stops_at_its_last_grid_slot_without_becoming_the_end_of_the_clip() -> anyhow::Result<()> {
    let clip = numbered_clip(false)?;
    for (start, last) in [(15, 44), (27, 44), (29, 29), (30, 30), (59, 62)] {
        let source = ffmpeg::Source::stage(&clip, false, || false).map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
        let mut decoder = decoder::Decoder::new(backend::Source::ffmpeg(source), false);
        let window = Some(LoopRead {
            first_needed: start,
            last,
        });
        let read = |decoder: &mut decoder::Decoder, index, window| {
            let frame = decoder
                .read(index, window, || false, |_| {})
                .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
            let expected = (index * 24 / u64::from(Grid::default().fps())) as u8;
            assert_eq!(frame.image.get_pixel(0, 0).0, numbered_pixel(expected));
            assert!(!frame.last);
            Ok::<_, anyhow::Error>(frame)
        };
        read(&mut decoder, start, window)?;
        for index in start + 1..=last {
            assert_eq!(decoder.next_index(), Some(index));
            read(&mut decoder, index, window)?;
        }
        assert_eq!(decoder.next_index(), None, "unneeded slot beyond B");
        let held = read(&mut decoder, last, window)?;
        assert!(Arc::ptr_eq(&held.image, &read(&mut decoder, last, None)?.image));
        read(&mut decoder, last + 1, None)?;
        read(&mut decoder, start, window)?;
        // Extend B while the old pipe still has unread frames.
        read(
            &mut decoder,
            last + 4,
            Some(LoopRead {
                first_needed: start,
                last: last + 4,
            }),
        )?;
        assert_eq!(decoder.next_index(), None);
    }
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb and libvpx-vp9"]
fn activating_or_shortening_a_loop_retires_an_older_pipe_at_the_new_end() -> anyhow::Result<()> {
    for webm in [false, true] {
        let clip = variable_rate_clip(webm)?;
        for limit in [None, Some(95)] {
            let source = ffmpeg::Source::stage(&clip, false, || false).map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
            let mut decoder = decoder::Decoder::new(backend::Source::ffmpeg(source), false);
            let mut read = |index, end: Option<u64>| {
                let window = end.map(|last| LoopRead { first_needed: 85, last });
                let frame = decoder
                    .read(index, window, || false, |_| {})
                    .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
                Ok::<_, anyhow::Error>((frame, decoder.next_index()))
            };
            assert_eq!(read(85, limit)?.1, Some(86));
            assert_eq!(read(88, Some(89))?.1, Some(89));
            let (before_end, next) = read(89, Some(89))?;
            assert_eq!(next, None);
            assert_eq!(before_end.image.get_pixel(0, 0).0, numbered_pixel(174));
            assert!(!before_end.last);
            // The last source image begins after this grid slot, before the true EOF.
            let (end, next) = read(90, None)?;
            assert_eq!(next, None);
            assert_eq!(end.image.get_pixel(0, 0).0, numbered_pixel(179));
            assert!(end.last);
            assert!(Arc::ptr_eq(&end.image, &read(96, None)?.0.image));
        }
    }
    Ok(())
}

#[test]
fn loop_reads_keep_the_inclusive_end_separate_from_cache_holes() -> anyhow::Result<()> {
    let (session, range) = partial_loop()?;
    let mut slot = session.shared.lock();
    let window = slot.loop_read(27).expect("missing frames");
    assert_eq!((window.first_needed, window.last), (24, 44));
    assert!(slot.loop_read(45).is_none());
    slot.select_loop(Some(LoopRange::new(0.5, 1.501)?));
    let changed = slot.loop_read(31).expect("new interval");
    assert_eq!((changed.first_needed, changed.last), (15, 45));
    slot.select_loop(None);
    assert!(slot.loop_read(27).is_none());
    slot.select_loop(range);
    assert_eq!(slot.loop_read(27).expect("new selection").last, 44);
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn a_trimmed_output_stops_after_the_requested_number_of_grid_slots() -> anyhow::Result<()> {
    let clip = numbered_clip(false)?;
    let mut source = ffmpeg::Source::stage(&clip, false, || false).map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    // Exercise the actual pipe directly, including on versions with no output queue option.
    assert!(source.retry_default_queue());
    let start = ffmpeg::Start::At {
        second: 1,
        skip: 27,
        frames: Some(5),
    };
    let mut pipe = source
        .open(start, false)
        .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    for index in 57..62 {
        let image = pipe.next(|| false).expect("read").expect("frame");
        let expected = (index * 24 / Grid::default().fps()) as u8;
        assert_eq!(image.get_pixel(0, 0).0, numbered_pixel(expected));
    }
    assert!(pipe.next(|| false).expect("clean end").is_none());
    Ok(())
}

#[test]
fn a_small_backward_seek_needs_an_exact_frame_before_looking_ahead() -> anyhow::Result<()> {
    let (session, range) = partial_loop()?;
    session.shared.lock().sample = Some(sample(28));
    let image = session
        .request(26, Some(1.0), false, range)
        .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    assert!(image.is_none());
    let mut slot = session.shared.lock();
    assert_eq!(slot.target, Some(26));
    assert!(slot.pending());
    assert!(slot.publish(sample(26)));
    assert!(slot.visible(28, false).is_some());
    slot.select_loop(None);
    assert!(slot.visible(28, false).is_none());
    Ok(())
}

#[test]
fn forward_playback_reads_ahead_after_the_requested_image_arrives() -> anyhow::Result<()> {
    let session = Session {
        shared: Arc::new(Shared::default()),
        worker: None,
    };
    let draw = |index, playing: bool| {
        session
            .request(index, playing.then_some(1.0), false, None)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))
    };
    let start = sample(29);
    let second = sample(30);
    assert!(draw(29, true)?.is_none());
    {
        let mut slot = session.shared.lock();
        assert_eq!(slot.target, Some(29));
        assert!(slot.publish(start.clone()));
        assert_eq!(slot.target, Some(30), "start reading ahead before the next draw");
        assert!(slot.publish(second.clone()));
        assert_eq!(slot.target, Some(31));
        assert!(slot.publish(sample(31)));
        assert!(!slot.pending());
    }
    assert!(draw(29, true)?.is_some_and(|im| Arc::ptr_eq(&im, &start.image)));
    assert!(draw(30, true)?.is_some_and(|im| Arc::ptr_eq(&im, &second.image)));
    assert_eq!(session.shared.lock().target, Some(32));
    assert!(draw(30, false)?.is_some_and(|im| Arc::ptr_eq(&im, &second.image)));
    assert!(!session.shared.lock().publish(sample(32)));
    assert!(draw(28, true)?.is_none());
    assert_eq!(session.shared.lock().target, Some(28));
    assert!(draw(12, false)?.is_none());
    {
        let mut slot = session.shared.lock();
        assert!(slot.publish(sample(12)));
        assert_eq!(slot.target, Some(12), "paused requests may not run ahead");
    }
    assert!(draw(88, true)?.is_none());
    let mut end = sample(88);
    end.last = true;
    assert!(session.shared.lock().publish(end.clone()));
    assert!(draw(93, true)?.is_some_and(|im| Arc::ptr_eq(&im, &end.image)));
    assert!(!session.shared.lock().pending());
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn a_single_playing_draw_prefetches_consecutive_frames_across_seconds_and_seeks() -> anyhow::Result<()> {
    let mut movie = Movie::new(numbered_clip(false)?, false);
    let grid = Grid::default();
    for first in [28, 59, 29, 111, 28] {
        let _ = movie
            .frame(grid.time(first), Some(1.0), true, None)
            .map_err(|e| anyhow::anyhow!("{e:?}"))?;
        // Do not drive the worker with extra draws. The entire window should
        // arrive even if the UI is busy or displaying at a lower frame rate.
        let slot = ready_slot(&movie)?;
        for index in first..=first + LOOKAHEAD as u64 {
            let sample = slot
                .visible(index, false)
                .ok_or_else(|| anyhow::anyhow!("missing frame {index} after {first}"))?;
            let expected = (index * 24 / u64::from(grid.fps())).min(89) as u8;
            assert_eq!(
                sample.image.get_pixel(0, 0).0,
                numbered_pixel(expected),
                "frame {index}"
            );
        }
        drop(slot);
        let paused = movie
            .frame(grid.time(first), None, true, None)
            .map_err(|e| anyhow::anyhow!("{e:?}"))?;
        assert!(paused.is_some());
        assert!(!movie.pending());
    }
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn consecutive_grid_slots_share_only_identical_decoded_images() -> anyhow::Result<()> {
    let bytes = encode_numbers(false, (1280, 720), 24)?;
    let source = ffmpeg::Source::stage(&bytes, false, || false).map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    let mut decoder = decoder::Decoder::new(backend::Source::ffmpeg(source), false);
    let mut cache = cache::LoopFrames::default();
    cache.select(Some(LoopRange::new(0.5, 1.5)?));
    let mut previous: Option<Sample> = None;
    // The 30 Hz grid repeats source frames 12, 16 and 20. Nine distinct
    // 720p images fit in 32 MiB, so the first uncovered slot should be 27.
    for index in 15..=27 {
        let sample = decoder
            .read(index, None, || false, |_| {})
            .map_err(|issue| anyhow::anyhow!("frame {index}: {issue:?}"))?;
        assert_eq!(sample.index, index);
        assert_eq!(sample.image.dimensions(), (1280, 720));
        let expected = (index * 24 / u64::from(Grid::default().fps())) as u8;
        assert_eq!(sample.image.get_pixel(0, 0).0, numbered_pixel(expected));
        if let Some(prior) = previous {
            let repeated = matches!(index, 16 | 21 | 26);
            assert_eq!(Arc::ptr_eq(&sample.image, &prior.image), repeated, "grid frame {index}");
        }
        cache.insert(&sample);
        previous = Some(sample);
    }
    assert_eq!(cache.first_needed(15), Some(27));
    assert!(cache.get(26).is_some());
    assert!(cache.get(27).is_none());
    Ok(())
}

#[test]
fn slow_video_startup_keeps_the_open_stream_while_playback_advances() -> anyhow::Result<()> {
    for range in [None, Some(LoopRange::new(0.0, 3.0)?)] {
        let session = Session {
            shared: Arc::new(Shared::default()),
            worker: None,
        };
        let draw = |index, playing: bool| {
            session
                .request(index, playing.then_some(1.0), false, range)
                .map_err(|issue| anyhow::anyhow!("{issue:?}"))
        };
        // Advance the UI in short steps without letting the worker return
        // its first frame. Jumping to the latest request would reopen FFmpeg.
        for index in 0..=19 {
            assert!(draw(index, true)?.is_none());
        }
        assert!(Grid::default().read(Some(1), 19).restart.is_some());
        {
            let mut slot = session.shared.lock();
            assert!(slot.publish(sample(0)));
            assert_eq!(slot.read_index(None), Some(19));
            for index in 1..=19 {
                assert_eq!(slot.read_index(Some(index)), Some(index), "catch up from slot {index}");
                assert!(slot.publish(sample(index)));
            }
        }
        assert!(draw(19, true)?.is_some());
        // A real seek followed by another small advance still needs a restart.
        assert!(draw(65, true)?.is_none());
        assert!(draw(66, true)?.is_none());
        assert_eq!(session.shared.lock().read_index(Some(20)), Some(66));
        assert!(draw(33, true)?.is_none());
        assert_eq!(session.shared.lock().read_index(Some(20)), Some(33));
        assert!(draw(34, false)?.is_none());
        assert_eq!(session.shared.lock().read_index(Some(33)), Some(34));
    }
    Ok(())
}

#[test]
fn a_stalled_decoder_cannot_accumulate_unbounded_catch_up_work() -> anyhow::Result<()> {
    let session = Session {
        shared: Arc::new(Shared::default()),
        worker: None,
    };
    let target = u64::from(Grid::default().fps()) * 3 + 1;
    for index in 0..=target {
        let _ = session
            .request(index, Some(1.0), false, None)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    }
    assert_eq!(session.shared.lock().read_index(Some(1)), Some(target));
    Ok(())
}

#[test]
fn pause_and_resume_keep_the_prefetched_video_window() -> anyhow::Result<()> {
    let session = Session {
        shared: Arc::new(Shared::default()),
        worker: None,
    };
    let draw = |index, playing: bool| {
        session
            .request(index, playing.then_some(1.0), false, None)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))
    };
    assert!(draw(29, true)?.is_none());
    let images = [sample(29), sample(30), sample(31)];
    {
        let mut slot = session.shared.lock();
        for frame in &images {
            assert!(slot.publish(frame.clone()));
        }
    }
    for at in [29, 30, 29] {
        let paused = draw(at, false)?.expect("a buffered image");
        assert!(Arc::ptr_eq(&paused, &images[(at - 29) as usize].image));
        let slot = session.shared.lock();
        assert!(!slot.pending());
        for frame in &images {
            assert!(
                slot.visible(frame.index, false)
                    .is_some_and(|s| Arc::ptr_eq(&s.image, &frame.image)),
                "lost buffered frame {} when pausing at {at}",
                frame.index
            );
        }
    }
    assert!(draw(29, true)?.is_some());
    assert!(!session.shared.lock().pending(), "resuming must not rewind the decoder");
    assert!(draw(30, true)?.is_some());
    {
        let mut slot = session.shared.lock();
        assert_eq!(slot.target, Some(32));
        assert!(slot.publish(sample(32)));
    }
    assert!(draw(31, false)?.is_some_and(|image| Arc::ptr_eq(&image, &images[2].image)));
    assert!(draw(29, false)?.is_none(), "the oldest slot should have expired");
    assert!(session.shared.lock().pending());
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn interrupted_video_read_continues_at_the_first_unread_frame() -> anyhow::Result<()> {
    use std::cell::Cell;
    let source =
        ffmpeg::Source::stage(&numbered_clip(false)?, false, || false).map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    let mut decoder = decoder::Decoder::new(backend::Source::ffmpeg(source), false);
    decoder
        .read(29, None, || false, |_| {})
        .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    // A pause can interrupt a single-frame prefetch or the middle of a short catch-up.
    for completed in [0, 2] {
        let first = decoder.next_index().expect("open stream");
        let remaining = Cell::new(completed);
        let read = decoder.read(
            first + completed,
            None,
            || remaining.get() == 0,
            |_| remaining.set(remaining.get() - 1),
        );
        assert!(matches!(read, Err(Issue::Stopped)));
        let next = first + completed;
        assert_eq!(decoder.next_index(), Some(next), "a pause discarded the open stream");
        let frame = decoder
            .read(next, None, || false, |_| {})
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
        assert_eq!(frame.index, next);
        let expected = (next * 24 / u64::from(Grid::default().fps())) as u8;
        assert_eq!(frame.image.get_pixel(0, 0).0, numbered_pixel(expected));
    }
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn resuming_a_numbered_video_reuses_the_whole_prefetched_window() -> anyhow::Result<()> {
    use std::time::Instant;

    let mut movie = Movie::new(numbered_clip(false)?, false);
    let grid = Grid::default();
    let step = |movie: &mut Movie, index, playing: bool| {
        movie
            .frame(grid.time(index), playing.then_some(1.0), true, None)
            .map_err(|e| anyhow::anyhow!("frame {index}: {e:?}"))
    };
    let mut cold = Duration::ZERO;
    let mut resumed = Duration::ZERO;
    let mut reused = 0;
    let starts = 26..34;
    for start in starts.clone() {
        let play = Instant::now();
        let _ = step(&mut movie, start, true)?;
        let window: Vec<_> = {
            let slot = ready_slot(&movie)?;
            if start == starts.start {
                cold = play.elapsed();
            }
            (start..=start + LOOKAHEAD as u64)
                .map(|index| slot.visible(index, false).expect("prefetch"))
                .collect()
        };
        let paused = step(&mut movie, start, false)?.expect("paused frame");
        assert!(Arc::ptr_eq(&paused, &window[0].image));
        let resume = Instant::now();
        let shown = step(&mut movie, start, true)?.expect("resumed frame");
        assert!(Arc::ptr_eq(&shown, &window[0].image));
        let slot = ready_slot(&movie)?;
        resumed += resume.elapsed();
        for original in &window {
            let now = slot.visible(original.index, false).expect("full window");
            let source = (original.index * 24 / u64::from(grid.fps())) as u8;
            assert_eq!(now.image.get_pixel(0, 0).0, numbered_pixel(source));
            reused += usize::from(Arc::ptr_eq(&original.image, &now.image));
        }
    }
    let slots = starts.count() * (1 + LOOKAHEAD);
    println!("Video prefetch: cold={cold:?} resumes={resumed:?} reused={reused}/{slots}");
    assert_eq!(reused, slots);
    Ok(())
}

#[test]
fn switching_a_paused_video_to_a_loop_keeps_the_displayed_and_prefetched_frames() -> anyhow::Result<()> {
    let session = Session {
        shared: Arc::new(Shared::default()),
        worker: None,
    };
    let draw = |index, playing: bool, range| {
        session
            .request(index, playing.then_some(1.0), false, range)
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))
    };
    let grid = Grid::default();
    assert!(draw(29, true, None)?.is_none());
    for index in 29..32 {
        assert!(session.shared.lock().publish(sample(index)));
    }
    let paused = draw(29, false, None)?.expect("paused image");
    let range = Some(LoopRange::new(grid.time(29), grid.time(32))?);
    assert!(draw(29, false, range)?.is_some_and(|img| Arc::ptr_eq(&img, &paused)));
    for index in [29, 30, 31, 29] {
        assert!(draw(index, true, range)?.is_some());
        assert!(!session.shared.lock().pending(), "no need to reopen for {index}");
    }
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn the_next_lap_reads_from_a_process_opened_before_the_loop_end() -> anyhow::Result<()> {
    let clip = numbered_clip(false)?;
    let source = ffmpeg::Source::stage(&clip, false, || false).map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    let mut decoder = decoder::Decoder::new(backend::Source::ffmpeg(source), false);
    let window = Some(LoopRead {
        first_needed: 25,
        last: 44,
    });
    let read = |decoder: &mut decoder::Decoder, index| {
        decoder
            .read(index, window, || false, |_: &Sample| {})
            .map_err(|issue| anyhow::anyhow!("{issue:?}"))
    };
    read(&mut decoder, 25)?;
    // The first lap's own reopen leaves no spare until the stream passes the lap's start.
    assert!(!decoder.has_spare());
    let end = read(&mut decoder, 44)?;
    assert_eq!(end.image.get_pixel(0, 0).0, numbered_pixel(35));
    assert!(decoder.has_spare());
    for (index, frame) in [(25, 20), (30, 24), (44, 35)] {
        let sample = read(&mut decoder, index)?;
        assert_eq!(sample.image.get_pixel(0, 0).0, numbered_pixel(frame), "slot {index}");
        if index == 25 {
            assert!(!decoder.has_spare());
        }
    }
    assert!(decoder.has_spare());
    // Leaving the loop retires the waiting process.
    read_linear(&mut decoder, 45)?;
    assert!(!decoder.has_spare());
    Ok(())
}

fn read_linear(decoder: &mut decoder::Decoder, index: u64) -> anyhow::Result<Sample> {
    decoder
        .read(index, None, || false, |_: &Sample| {})
        .map_err(|issue| anyhow::anyhow!("{issue:?}"))
}
