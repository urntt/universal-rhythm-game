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
fn numbered_clip(webm: bool) -> anyhow::Result<Arc<[u8]>> {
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
            "-v", "error", "-f", "rawvideo", "-s", "64x36", "-r", "24", "-pix_fmt", "rgb24", "-i", "pipe:0",
        ])
        .args(["-an", "-threads", "1", "-g", "30"]);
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
    for frame in 0..90_u8 {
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
            .frame(grid.time(index), false, true)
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
    let last = end.frame(120.0, false, true).expect("request").expect("image");
    assert_eq!(last.get_pixel(0, 0).0, continuous[119]);
    let held = end.frame(125.0, false, true).expect("request").expect("image");
    assert!(Arc::ptr_eq(&held, &last));
    let earlier = end.frame(1.3, false, true).expect("rewind").expect("image");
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

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn interactive_scrubs_finish_the_last_request_and_stop_cleanly() -> anyhow::Result<()> {
    let mut movie = Movie::new(numbered_clip(false)?, false);
    let start = std::time::Instant::now();
    for n in 0..120 {
        let at = if n % 2 == 0 { 3.5 } else { 0.1 };
        let _ = movie.frame(at, false, true).expect("request");
    }
    let _ = movie.frame(1.3, false, true).expect("last request");
    while !movie.poll() {
        assert!(start.elapsed() < SNAPSHOT_TIMEOUT);
        thread::sleep(Duration::from_millis(5));
    }
    let ready = movie.frame(1.3, false, true).expect("fetch").expect("ready image");
    assert_eq!(ready.get_pixel(0, 0).0, numbered_pixel(31));
    assert!(!movie.pending());
    assert!(movie.frame(0.0, false, true).expect("rewind").is_none());
    movie.reset();
    assert!(!movie.pending());
    assert!(movie.session.is_none());
    Ok(())
}

#[test]
fn bad_input_reports_once_and_stays_idle_until_explicit_retry() {
    let mut movie = Movie::new(Arc::from(&b"#EXTM3U"[..]), true);
    for time in [-1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(movie.frame(time, false, false), Ok(None));
        assert!(movie.session.is_none());
    }
    assert_eq!(movie.frame(0.0, false, false), Err(Issue::Unsupported));
    assert_eq!(movie.frame(0.0, false, false), Ok(None));
    assert!(!movie.pending());
    assert!(movie.session.is_none());
    movie.reset();
    assert_eq!(movie.frame(0.0, false, false), Err(Issue::Unsupported));
}

#[test]
#[ignore = "requires FFmpeg with libx264rgb"]
fn simai_video_uses_the_sampled_position_and_respects_host_settings() -> anyhow::Result<()> {
    use crate::Options;
    use crate::model::{Action, Model, Setting};
    use crate::scene::Layer;
    use crate::ui::Ui;
    use clap::Parser;

    let scratch = tempfile::tempdir()?;
    let chart = scratch.path().join("maidata.txt");
    let clip = scratch.path().join("pv.mp4");
    std::fs::write(&chart, b"&title=Frame study\n&inote_5=(120){4}1,2,3,4,5,6,7,8,E")?;
    std::fs::write(&clip, numbered_clip(false)?)?;
    let mut options = Options::try_parse_from([
        "urg-player",
        "--no-video",
        "--software",
        "--at",
        "1.3",
        "--snapshot",
        "unused.png",
    ])?;
    options.files = vec![clip, chart];
    let mut model = Model::new(&options)?;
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
