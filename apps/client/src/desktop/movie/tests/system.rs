//! The system's own decoder and the switch to it from a failing FFmpeg (D833). These run without FFmpeg, so the
//! clips are stored: 60 pictures at 24 a second, 128 × 72, each with a white bar two pixels wide at twice its number.
//! On Linux they need GStreamer with its base, good and libav plugins.

use super::*;

const BARS_MP4: &[u8] = include_bytes!("../../../../tests/video/bars.mp4");
const BARS_WEBM: &[u8] = include_bytes!("../../../../tests/video/bars.webm");

/// The number a stored picture shows: where its bar is.
fn bar(image: &RgbaImage) -> u32 {
    let (width, height) = image.dimensions();
    let brightness = |x| (0..height).map(|y| u32::from(image.get_pixel(x, y)[1])).sum::<u32>();
    let brightest = (0..width).max_by_key(|&x| brightness(x)).unwrap_or(0);
    // The bar covers columns 2n and 2n + 1; scaling or a soft edge can make either the brightest.
    brightest / 2
}

/// The picture a 30 Hz grid slot shows from a 24 fps clip: the last one whose time, rounded up to the grid, came.
/// The MP4's clock counts each picture exactly; WebM's counts milliseconds, which moves some pictures a slot later,
/// as it does for FFmpeg.
fn expected(slot: u64, milliseconds: bool) -> u32 {
    let starts = |n: u32| {
        if milliseconds {
            let ms = (n * 1000 + 12) / 24;
            (ms * 30).div_ceil(1000)
        } else {
            (n * 30).div_ceil(24)
        }
    };
    (0..60_u32).rev().find(|&n| starts(n) <= slot as u32).unwrap_or(0)
}

fn read(decoder: &mut decoder::Decoder, slot: u64) -> Result<Sample, Issue> {
    decoder.read(slot, None, || false, |_| {})
}

fn check(source: backend::Source, milliseconds: bool) -> anyhow::Result<()> {
    let mut decoder = decoder::Decoder::new(source, true);
    let mut shown = Vec::new();
    for slot in 0..75 {
        let sample = read(&mut decoder, slot).map_err(|issue| anyhow::anyhow!("slot {slot}: {issue:?}"))?;
        anyhow::ensure!(
            sample.image.dimensions() == (128, 72),
            "size {:?}",
            sample.image.dimensions()
        );
        shown.push(bar(&sample.image));
    }
    let wanted: Vec<u32> = (0..75).map(|slot| expected(slot, milliseconds)).collect();
    anyhow::ensure!(shown == wanted, "continuous {shown:?}");
    // Jumps back and forth reopen at whole seconds and keep the phase.
    for slot in [40, 3, 62, 31, 0, 70] {
        let sample = read(&mut decoder, slot).map_err(|issue| anyhow::anyhow!("jump {slot}: {issue:?}"))?;
        anyhow::ensure!(
            bar(&sample.image) == expected(slot, milliseconds),
            "jump to {slot}: {}",
            bar(&sample.image)
        );
    }
    // Past the end, the last picture stays.
    let sample = read(&mut decoder, 200).map_err(|issue| anyhow::anyhow!("tail: {issue:?}"))?;
    anyhow::ensure!(sample.last && bar(&sample.image) == 59, "tail {}", bar(&sample.image));
    Ok(())
}

#[test]
fn the_system_decoder_fills_the_grid_as_ffmpeg_does() -> anyhow::Result<()> {
    check(
        backend::Source::system(Arc::from(BARS_MP4)).map_err(|issue| anyhow::anyhow!("{issue:?}"))?,
        false,
    )
}

#[test]
fn a_failing_ffmpeg_hands_the_clip_to_the_system_decoder() -> anyhow::Result<()> {
    let bytes = Arc::<[u8]>::from(BARS_MP4);
    let broken = ffmpeg::Source::failing(&bytes).map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    let source = backend::Source::with_ffmpeg(broken, bytes);
    let mut decoder = decoder::Decoder::new(source, false);
    let sample = read(&mut decoder, 30).map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    anyhow::ensure!(bar(&sample.image) == expected(30, false));
    anyhow::ensure!(decoder.uses_system());
    Ok(())
}

#[test]
fn a_webm_the_system_cannot_read_says_so_and_one_it_can_plays_right() -> anyhow::Result<()> {
    // macOS has no WebM reader, and Windows reads VP9 only with its extension installed.
    match backend::Source::system(Arc::from(BARS_WEBM)) {
        Ok(source) => check(source, true),
        Err(Issue::Codec) => Ok(()),
        Err(issue) => anyhow::bail!("{issue:?}"),
    }
}

#[test]
fn every_issue_tells_what_to_install_or_why() {
    for issue in [Issue::Missing, Issue::Codec] {
        for language in [Language::Chinese, Language::English] {
            let message = issue.message(language);
            assert!(message.contains("FFmpeg"), "{message}");
        }
    }
    // FFmpeg being installed already makes a codec the system can't read a plain decode failure.
    let source = backend::Source::with_ffmpeg_flag(true);
    assert_eq!(source.reported(Issue::Codec), Issue::Decode);
    assert_eq!(
        backend::Source::with_ffmpeg_flag(false).reported(Issue::Codec),
        Issue::Codec
    );
}

#[test]
#[ignore = "requires FFmpeg"]
fn ffmpeg_fills_the_same_grid_from_the_stored_clips() -> anyhow::Result<()> {
    for (bytes, milliseconds) in [(BARS_MP4, false), (BARS_WEBM, true)] {
        let source = ffmpeg::Source::stage(bytes, false, || false).map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
        check(backend::Source::ffmpeg(source), milliseconds)?;
    }
    Ok(())
}
