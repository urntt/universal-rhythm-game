//! The operating system's own video decoders behind one interface: Media Foundation on Windows, AVFoundation on
//! macOS and GStreamer on Linux, which is loaded at run time.
//!
//! A [`Decoder`] opens a local file, seeks to the keyframe at or before a time and hands over its pictures in
//! presentation order as RGBA, with their times on the clip's own clock. Where the platform can scale while it
//! decodes, the pictures fit inside the size asked for, keeping their shape; elsewhere they keep their own size.
//! A decoder stays on the thread that opened it.
//!
//! ```no_run
//! use std::path::Path;
//! use urg_video_system::Decoder;
//!
//! # fn main() -> Result<(), urg_video_system::Error> {
//! let mut decoder = Decoder::open(Path::new("clip.mp4"), (1280, 720), true)?;
//! decoder.seek(12.0)?;
//! while let Some(picture) = decoder.next_picture()? {
//!     println!("{:.3} s: {} × {}", picture.time, picture.width, picture.height);
//! }
//! # Ok(())
//! # }
//! ```

use std::path::Path;

#[cfg(target_os = "macos")]
mod av_foundation;
#[cfg(target_os = "linux")]
mod gstreamer;
#[cfg(windows)]
mod media_foundation;

#[cfg(target_os = "macos")]
use av_foundation as platform;
#[cfg(target_os = "linux")]
use gstreamer as platform;
#[cfg(windows)]
use media_foundation as platform;

/// Why a clip can't be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// This system has no usable decoder: GStreamer or one of its basic plugins is missing, Media Foundation is
    /// absent (Windows N editions), or the platform has no backend here.
    #[error("no system video decoder")]
    Missing,
    /// The system can't read this clip's container or codec.
    #[error("the system can't decode this video")]
    Codec,
    /// Decoding stopped partway, or the decoder answered with something unexpected.
    #[error("video decoding failed")]
    Decode,
    /// The path can't be handed to the system decoder.
    #[error("unusable video path")]
    Path,
}

/// One decoded picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// Presentation time in seconds. Media Foundation reports this relative to the first picture so decoder
    /// reordering does not shift the stream. Hosts must preserve any explicit leading gap in the container.
    pub time: f64,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Rows of RGBA pixels, top to bottom, without padding. Alpha is always opaque.
    pub rgba: Vec<u8>,
}

/// A system decoder reading one clip forward from a keyframe.
pub struct Decoder {
    platform: platform::Decoder,
    // Set by a seek to the clip's end or past it, which reads nothing on every platform.
    ended: bool,
}

impl Decoder {
    /// Opens the video file at `path`, preferring pictures that fit in `limit` (width, height) where the system
    /// scales while it decodes, and its hardware decoders when `hardware` is set.
    ///
    /// # Errors
    ///
    /// [`Error::Missing`] when the system has no decoder, [`Error::Codec`] when it can't read this clip, and
    /// [`Error::Path`] for a path the system can't take.
    pub fn open(path: &Path, limit: (u32, u32), hardware: bool) -> Result<Self, Error> {
        platform::Decoder::open(path, limit, hardware).map(|platform| Self { platform, ended: false })
    }

    /// The size of the pictures that [`Decoder::next_picture`] returns, as far as is known before decoding.
    pub fn size(&self) -> (u32, u32) {
        self.platform.size()
    }

    /// The clip's length in seconds, when the container says.
    pub fn duration(&self) -> Option<f64> {
        self.platform.duration()
    }

    /// Moves to the keyframe at or before `seconds`. The next picture may start a little earlier than asked. At
    /// the clip's end or past it there is nothing more to read, as with FFmpeg.
    ///
    /// # Errors
    ///
    /// [`Error::Decode`] when the system refuses the seek.
    pub fn seek(&mut self, seconds: f64) -> Result<(), Error> {
        // Platforms disagree past the end: Media Foundation may refuse the seek and GStreamer replays the last
        // keyframe's pictures, so the decoder doesn't ask them.
        self.ended = self.duration().is_some_and(|duration| seconds >= duration);
        if self.ended {
            return Ok(());
        }
        self.platform.seek(seconds)
    }

    /// The next picture in presentation order, or `None` at the end of the clip.
    ///
    /// # Errors
    ///
    /// [`Error::Decode`] when decoding fails, and [`Error::Codec`] when the system turns out unable to decode the
    /// clip's pictures.
    pub fn next_picture(&mut self) -> Result<Option<Picture>, Error> {
        if self.ended {
            return Ok(None);
        }
        self.platform.next_picture()
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod platform {
    use super::{Error, Path, Picture};

    pub(crate) struct Decoder;

    impl Decoder {
        pub(crate) fn open(_: &Path, _: (u32, u32), _: bool) -> Result<Self, Error> {
            Err(Error::Missing)
        }
        pub(crate) fn size(&self) -> (u32, u32) {
            (0, 0)
        }
        pub(crate) fn duration(&self) -> Option<f64> {
            None
        }
        pub(crate) fn seek(&mut self, _: f64) -> Result<(), Error> {
            Err(Error::Missing)
        }
        pub(crate) fn next_picture(&mut self) -> Result<Option<Picture>, Error> {
            Err(Error::Missing)
        }
    }
}

/// The size inside `limit` that keeps the shape of `size`, never larger than `size` itself.
pub fn fit(size: (u32, u32), limit: (u32, u32)) -> (u32, u32) {
    let ((width, height), (most_width, most_height)) = (size, limit);
    if width == 0 || height == 0 {
        return limit;
    }
    let scale = (f64::from(most_width) / f64::from(width))
        .min(f64::from(most_height) / f64::from(height))
        .min(1.0);
    let side = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
    (side(width).min(most_width), side(height).min(most_height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitting_keeps_the_shape_and_never_grows() {
        let stage = (1280, 720);
        assert_eq!(fit((1920, 1080), stage), (1280, 720));
        assert_eq!(fit((1080, 1920), stage), (405, 720));
        assert_eq!(fit((640, 360), stage), (640, 360));
        assert_eq!(fit((4000, 1000), stage), (1280, 320));
        assert_eq!(fit((0, 0), stage), stage);
    }
}
