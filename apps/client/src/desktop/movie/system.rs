//! The operating system's own video decoder from `urg-video-system`: Media Foundation on Windows, AVFoundation on
//! macOS and GStreamer on Linux (D833). It decodes pictures with their timestamps; this module turns them into the
//! same grid of images the FFmpeg backend writes, so the decoder above treats both alike.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use image::RgbaImage;
use image::imageops::{FilterType, resize};
use tempfile::TempDir;
use urg_video::grid::Grid;

use super::Issue;
use super::ffmpeg::{Container, Start};

/// The largest picture the stage takes, as for FFmpeg.
pub(super) const WIDTH: u32 = 1280;
pub(super) const HEIGHT: u32 = 720;
const POLL: Duration = Duration::from_millis(16);
// The system decoder runs in this process, so a first picture may need a little longer than FFmpeg's.
const STALL: Duration = Duration::from_secs(8);
// A clip's last picture is looked for this long before its end.
const TAIL_SECONDS: f64 = 1.0;
// Pictures are compared with grid slots this close to a boundary, so 1/30 s steps are not lost to rounding.
const EPSILON: f64 = 1e-6;

/// One decoded picture, at its presentation time on the clip's own clock.
pub(super) struct Frame {
    pub pts: f64,
    pub image: RgbaImage,
}

/// A platform decoder opened on a staged clip, reading forward from a keyframe.
pub(super) trait Reader: Sized {
    /// Opens the clip, asking for pictures of `size` where the platform can scale them itself.
    fn open(path: &Path, size: (u32, u32), hardware: bool) -> Result<Self, Issue>;
    /// The clip's own picture size, before any scaling.
    fn natural_size(&self) -> (u32, u32);
    fn duration(&self) -> Option<f64>;
    /// Moves to the keyframe at or before `seconds`, as FFmpeg's inexact seek does.
    fn seek(&mut self, seconds: f64) -> Result<(), Issue>;
    /// The next picture in presentation order, or `None` at the end.
    fn next(&mut self) -> Result<Option<Frame>, Issue>;
}

/// The picture size that fits the stage, keeping the clip's shape.
pub(super) fn fit(size: (u32, u32)) -> (u32, u32) {
    urg_video_system::fit(size, (WIDTH, HEIGHT))
}

/// The system decoder, as this module reads it.
struct Platform(urg_video_system::Decoder);

fn issue(error: urg_video_system::Error) -> Issue {
    match error {
        urg_video_system::Error::Missing => Issue::Missing,
        urg_video_system::Error::Codec => Issue::Codec,
        urg_video_system::Error::Decode => Issue::Decode,
        urg_video_system::Error::Path => Issue::Storage,
    }
}

impl Reader for Platform {
    fn open(path: &Path, size: (u32, u32), hardware: bool) -> Result<Self, Issue> {
        urg_video_system::Decoder::open(path, size, hardware)
            .map(Self)
            .map_err(issue)
    }
    fn natural_size(&self) -> (u32, u32) {
        self.0.size()
    }
    fn duration(&self) -> Option<f64> {
        self.0.duration()
    }
    fn seek(&mut self, seconds: f64) -> Result<(), Issue> {
        self.0.seek(seconds).map_err(issue)
    }
    fn next(&mut self) -> Result<Option<Frame>, Issue> {
        let Some(picture) = self.0.next_picture().map_err(issue)? else {
            return Ok(None);
        };
        let image = RgbaImage::from_raw(picture.width, picture.height, picture.rgba).ok_or(Issue::Decode)?;
        Ok(Some(Frame {
            pts: picture.time,
            image,
        }))
    }
}

/// A clip copied where the system decoder can open it by name, with the extension it picks a demuxer by.
pub(super) struct Source {
    // Removed once the source and every reader thread are gone, since Windows can't remove a file still open.
    dir: Arc<TempDir>,
    path: PathBuf,
    size: (u32, u32),
    delay: f64,
}

impl Source {
    pub(super) fn stage(bytes: &[u8], cancelled: impl Fn() -> bool) -> Result<Self, Issue> {
        let container = Container::identify(bytes)?;
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let dir = builder.prefix("urg-video-").tempdir().map_err(|_| Issue::Storage)?;
        let path = dir.path().join(format!("clip.{}", container.extension()));
        let mut file = File::create_new(&path).map_err(|_| Issue::Storage)?;
        for chunk in bytes.chunks(256 * 1024) {
            if cancelled() {
                return Err(Issue::Stopped);
            }
            file.write_all(chunk).map_err(|_| Issue::Storage)?;
        }
        drop(file);
        // Opening once tells a missing decoder or codec apart from a later failure, and finds the size to ask for.
        let (size, first) = probe(&path)?;
        // Some readers apply an empty edit themselves, others start at zero. Only add the missing time.
        let delay = super::video_delay(bytes).map_or(0.0, |start| (start - first).max(0.0));
        Ok(Self {
            dir: Arc::new(dir),
            path,
            size,
            delay,
        })
    }

    /// A source with no clip, for tests of what it reports.
    #[cfg(test)]
    pub(super) fn empty() -> Self {
        let dir = tempfile::tempdir().expect("temporary directory");
        let path = dir.path().join("clip.mp4");
        Self {
            dir: Arc::new(dir),
            path,
            size: (WIDTH, HEIGHT),
            delay: 0.0,
        }
    }

    pub(super) fn open(&self, start: Start, hardware: bool) -> Stream {
        let (send, receive) = mpsc::sync_channel(0);
        let (path, size, dir) = (self.path.clone(), self.size, self.dir.clone());
        let delay = self.delay;
        let spawned = thread::Builder::new().name("system video".into()).spawn(move || {
            let _dir = dir;
            // A reader that fails to open reports it as the stream's first result.
            let result =
                Platform::open(&path, size, hardware).and_then(|mut reader| grid(&mut reader, start, delay, &send));
            if let Err(issue) = result {
                let _ = send.send(Err(issue));
            }
        });
        Stream {
            receive: spawned.ok().map(|_| receive),
        }
    }
}

fn probe(path: &Path) -> Result<((u32, u32), f64), Issue> {
    let path = path.to_owned();
    // Platforms that need per-thread setup, such as COM, get a thread of their own, as every stream does.
    thread::Builder::new()
        .name("system video probe".into())
        .spawn(move || {
            let mut reader = Platform::open(&path, (WIDTH, HEIGHT), false)?;
            let size = fit(reader.natural_size());
            // The first picture proves the codec can be decoded, not just the container read.
            let first = reader.next()?.ok_or(Issue::Decode)?;
            Ok((size, first.pts))
        })
        .map_err(|_| Issue::Decode)?
        .join()
        .unwrap_or(Err(Issue::Decode))
}

type Decoded = Result<Option<RgbaImage>, Issue>;

/// Sends one image for each grid slot from `start`, like FFmpeg's `fps` filter with upward rounding: a slot shows
/// the latest picture whose time, rounded up to the grid, has come.
fn grid<R: Reader>(reader: &mut R, start: Start, delay: f64, send: &SyncSender<Decoded>) -> Result<(), Issue> {
    let fps = f64::from(Grid::default().fps());
    // The tolerance is in seconds, including when subtracting two stamps rounded to 100 ns by Media Foundation.
    let slot_of = |pts: f64| ((pts + delay - EPSILON) * fps).ceil() as i64;
    // A platform that can't scale its pictures hands them over at their own size.
    let image = |frame: &Frame| -> RgbaImage {
        let (width, height) = frame.image.dimensions();
        if width <= WIDTH && height <= HEIGHT {
            frame.image.clone()
        } else {
            let (width, height) = fit((width, height));
            resize(&frame.image, width, height, FilterType::Triangle)
        }
    };
    let (second, skip, frames) = match start {
        Start::At { second, skip, frames } => (second, skip, frames),
        Start::Tail => {
            let end = reader.duration().unwrap_or(0.0);
            reader.seek((end - delay - TAIL_SECONDS).max(0.0))?;
            let mut last = None;
            while let Some(frame) = reader.next()? {
                last = Some(frame);
            }
            let last = last.ok_or(Issue::Decode)?;
            send.send(Ok(Some(image(&last)))).map_err(|_| Issue::Stopped)?;
            let _ = send.send(Ok(None));
            return Ok(());
        }
    };
    reader.seek((second as f64 - delay).max(0.0))?;
    let mut slot = i64::try_from(second.saturating_mul(fps as u64).saturating_add(skip)).map_err(|_| Issue::Decode)?;
    let end = frames.and_then(|n| slot.checked_add(i64::try_from(n).ok()?));
    let mut current: Option<Frame> = None;
    let mut ahead: Option<Frame> = None;
    let mut ended = false;
    // The step between the last two pictures, which the last one is shown for after the end.
    let mut step = 1.0 / fps;
    loop {
        if end.is_some_and(|end| slot >= end) {
            break;
        }
        // Read until the next picture belongs to a later slot.
        while !ended && ahead.as_ref().is_none_or(|next| slot_of(next.pts) <= slot) {
            if let Some(next) = ahead.take() {
                if let Some(shown) = &current {
                    step = (next.pts - shown.pts).max(EPSILON);
                }
                current = Some(next);
            }
            match reader.next()? {
                Some(frame) => ahead = Some(frame),
                None => ended = true,
            }
        }
        if ended && let Some(next) = ahead.take() {
            if let Some(shown) = &current {
                step = (next.pts - shown.pts).max(EPSILON);
            }
            current = Some(next);
        }
        // Slots before the first picture show it, as FFmpeg's filter starts at the requested time.
        let Some(shown) = current.as_ref().or(ahead.as_ref()) else {
            break;
        };
        if ended && slot >= slot_of(shown.pts + step) {
            break;
        }
        send.send(Ok(Some(image(shown)))).map_err(|_| Issue::Stopped)?;
        slot += 1;
    }
    let _ = send.send(Ok(None));
    Ok(())
}

/// The pictures of one reader thread. Dropping it closes the channel, which ends the thread at its next picture.
pub(super) struct Stream {
    receive: Option<Receiver<Decoded>>,
}

impl Stream {
    pub(super) fn next(&mut self, cancelled: impl Fn() -> bool) -> Decoded {
        let Some(receive) = &self.receive else {
            return Err(Issue::Decode);
        };
        let started = Instant::now();
        loop {
            if cancelled() {
                return Err(Issue::Stopped);
            }
            if started.elapsed() >= STALL {
                return Err(Issue::Timeout);
            }
            match receive.recv_timeout(POLL) {
                Ok(Ok(None)) => {
                    self.receive = None;
                    return Ok(None);
                }
                Ok(frame) => return frame,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(Issue::Decode),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pictures at the given times, each filled with its own number.
    struct Fake {
        times: Vec<f64>,
        at: usize,
    }

    impl Reader for Fake {
        fn open(_: &Path, _: (u32, u32), _: bool) -> Result<Self, Issue> {
            unreachable!()
        }
        fn natural_size(&self) -> (u32, u32) {
            (2, 2)
        }
        fn duration(&self) -> Option<f64> {
            self.times.last().map(|last| last + 0.1)
        }
        fn seek(&mut self, seconds: f64) -> Result<(), Issue> {
            // Keyframes every second.
            let key = seconds.floor();
            self.at = self
                .times
                .iter()
                .position(|&t| t >= key - EPSILON)
                .unwrap_or(self.times.len());
            Ok(())
        }
        fn next(&mut self) -> Result<Option<Frame>, Issue> {
            let Some(&pts) = self.times.get(self.at) else {
                return Ok(None);
            };
            self.at += 1;
            let image = RgbaImage::from_pixel(2, 2, image::Rgba([self.at as u8 - 1, 0, 0, 255]));
            Ok(Some(Frame { pts, image }))
        }
    }

    fn slots(times: Vec<f64>, start: Start) -> Vec<u8> {
        delayed_slots(times, start, 0.0)
    }

    fn delayed_slots(times: Vec<f64>, start: Start, delay: f64) -> Vec<u8> {
        let mut reader = Fake { times, at: 0 };
        let (send, receive) = mpsc::sync_channel(64);
        let worker = thread::spawn(move || {
            grid(&mut reader, start, delay, &send).expect("grid");
        });
        let mut shown = Vec::new();
        while let Ok(Ok(Some(image))) = receive.recv() {
            shown.push(image.get_pixel(0, 0)[0]);
        }
        worker.join().expect("worker");
        shown
    }

    #[test]
    fn a_30_fps_clip_fills_one_slot_per_picture_and_ends_after_the_last() {
        let times: Vec<f64> = (0..6).map(|n| f64::from(n) / 30.0).collect();
        let at = |second, skip, frames| Start::At { second, skip, frames };
        assert_eq!(slots(times.clone(), at(0, 0, None)), [0, 1, 2, 3, 4, 5]);
        assert_eq!(slots(times.clone(), at(0, 2, Some(3))), [2, 3, 4]);
        assert_eq!(slots(times, Start::Tail), [5]);
    }

    #[test]
    fn a_slower_clip_repeats_pictures_and_rounds_their_times_up_to_the_grid() {
        // 24 pictures a second: picture n shows from slot ceil(n * 30 / 24).
        let times: Vec<f64> = (0..48).map(|n| f64::from(n) / 24.0).collect();
        let shown = slots(
            times,
            Start::At {
                second: 1,
                skip: 0,
                frames: Some(10),
            },
        );
        let expected: Vec<u8> = (30..40).map(|slot: u32| ((slot * 24) / 30) as u8).collect();
        assert_eq!(shown, expected);
    }

    #[test]
    fn an_authored_delay_keeps_the_same_grid_when_the_decoder_starts_at_zero() {
        let delay = 0.125;
        let times: Vec<f64> = (0..60).map(|n| f64::from(n) / 24.0).collect();
        let delayed: Vec<f64> = times.iter().map(|t| t + delay).collect();
        for second in [0, 1, 2] {
            let start = || Start::At {
                second,
                skip: 0,
                frames: Some(20),
            };
            assert_eq!(
                delayed_slots(times.clone(), start(), delay),
                slots(delayed.clone(), start())
            );
        }
    }

    #[test]
    fn slots_before_a_late_first_picture_show_it() {
        let shown = slots(
            vec![0.5, 0.6],
            Start::At {
                second: 0,
                skip: 0,
                frames: Some(3),
            },
        );
        assert_eq!(shown, [0, 0, 0]);
    }
}
