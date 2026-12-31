//! The system decoder on a stored clip: 60 pictures at 24 a second, 128 × 72. It runs where the system has a
//! decoder for H.264 in MP4 and skips elsewhere, so the same expectations hold on every platform that has one.

use std::path::{Path, PathBuf};

use urg_video_system::{Decoder, Error};

const PICTURES: usize = 60;
const RATE: f64 = 24.0;

/// A copy of the client's test clip in a directory of its own, which goes when the copy is dropped, whether the test
/// ends early, passes or fails.
struct Clip {
    dir: PathBuf,
    path: PathBuf,
}

impl Drop for Clip {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn clip() -> Option<Clip> {
    let stored = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/client/tests/video/bars.mp4");
    let bytes = std::fs::read(stored).ok()?;
    let dir = std::env::temp_dir().join(format!(
        "urg-video-system-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).ok()?;
    let clip = Clip {
        path: dir.join("bars.mp4"),
        dir,
    };
    std::fs::write(&clip.path, bytes).ok()?;
    Some(clip)
}

fn open(path: &Path) -> Option<Decoder> {
    match Decoder::open(path, (1280, 720), false) {
        Ok(decoder) => Some(decoder),
        Err(Error::Missing | Error::Codec) => None,
        Err(error) => panic!("opening the clip: {error}"),
    }
}

fn times(decoder: &mut Decoder) -> Result<Vec<f64>, Error> {
    let mut times = Vec::new();
    while let Some(picture) = decoder.next_picture()? {
        assert_eq!((picture.width, picture.height), (128, 72));
        assert_eq!(picture.rgba.len(), 128 * 72 * 4);
        times.push(picture.time);
    }
    Ok(times)
}

#[test]
fn a_clip_reads_in_order_and_a_seek_past_its_end_reads_nothing() {
    let Some(clip) = clip() else { return };
    let Some(mut decoder) = open(&clip.path) else { return };
    let duration = decoder.duration().expect("the clip's duration");
    assert!((duration - PICTURES as f64 / RATE).abs() < 0.05, "duration {duration}");
    let all = times(&mut decoder).expect("reading from the start");
    assert_eq!(all.len(), PICTURES);
    for (n, time) in all.iter().enumerate() {
        assert!((time - n as f64 / RATE).abs() < 0.002, "picture {n} at {time}");
    }
    // A seek back lands on a keyframe at or before the time and reads to the end again.
    decoder.seek(duration - 1.0).expect("seeking near the end");
    let tail = times(&mut decoder).expect("reading near the end");
    assert!(
        tail.first().is_some_and(|&first| first <= duration - 1.0 + 0.002),
        "tail {tail:?}"
    );
    assert!(
        tail.last().is_some_and(|&last| (last - 59.0 / RATE).abs() < 0.002),
        "tail {tail:?}"
    );
    // Past the end there is nothing to read, as FFmpeg gives nothing.
    decoder.seek(duration + 3.0).expect("seeking past the end");
    assert_eq!(times(&mut decoder).expect("reading past the end"), Vec::<f64>::new());
    // And a seek back after that reads again.
    decoder.seek(0.0).expect("seeking to the start");
    assert_eq!(times(&mut decoder).expect("reading again").len(), PICTURES);
}
