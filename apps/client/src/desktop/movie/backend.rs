//! Picks the video decoder: FFmpeg when it is installed, otherwise the system's own decoder, and the system's
//! decoder again when FFmpeg fails partway. With neither, the issue says what is missing (D833).

use std::sync::Arc;

use image::RgbaImage;

use super::Issue;
use super::ffmpeg;
use super::system;

pub(super) use ffmpeg::Start;

enum Backend {
    Ffmpeg(ffmpeg::Source),
    System(system::Source),
}

/// A staged clip and the decoder that reads it.
pub(super) struct Source {
    backend: Backend,
    bytes: Arc<[u8]>,
    // FFmpeg was found, so an issue of the system decoder is no reason to install it.
    had_ffmpeg: bool,
}

impl Source {
    pub(super) fn stage(
        bytes: Arc<[u8]>,
        preserve_timestamps: bool,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, Issue> {
        match ffmpeg::Source::stage(&bytes, preserve_timestamps, &cancelled) {
            Ok(source) => Ok(Self {
                backend: Backend::Ffmpeg(source),
                bytes,
                had_ffmpeg: true,
            }),
            Err(Issue::Missing) => {
                let source = system::Source::stage(&bytes, &cancelled)?;
                Ok(Self {
                    backend: Backend::System(source),
                    bytes,
                    had_ffmpeg: false,
                })
            }
            Err(issue) => Err(issue),
        }
    }

    /// Wraps an FFmpeg source, as the tests of FFmpeg's own behavior stage it.
    #[cfg(test)]
    pub(super) fn ffmpeg(source: ffmpeg::Source) -> Self {
        Self {
            backend: Backend::Ffmpeg(source),
            bytes: Arc::from(&[][..]),
            had_ffmpeg: true,
        }
    }

    #[cfg(test)]
    pub(super) fn system(bytes: Arc<[u8]>) -> Result<Self, Issue> {
        Ok(Self {
            backend: Backend::System(system::Source::stage(&bytes, || false)?),
            bytes,
            had_ffmpeg: false,
        })
    }

    /// An FFmpeg source over `bytes`, which a fall back stages again for the system decoder.
    #[cfg(test)]
    pub(super) fn with_ffmpeg(source: ffmpeg::Source, bytes: Arc<[u8]>) -> Self {
        Self {
            backend: Backend::Ffmpeg(source),
            bytes,
            had_ffmpeg: true,
        }
    }

    /// A source that only knows whether FFmpeg was found, for the issue it reports.
    #[cfg(test)]
    pub(super) fn with_ffmpeg_flag(had_ffmpeg: bool) -> Self {
        Self {
            backend: Backend::System(system::Source::empty()),
            bytes: Arc::from(&[][..]),
            had_ffmpeg,
        }
    }

    #[cfg(test)]
    pub(super) fn is_system(&self) -> bool {
        matches!(self.backend, Backend::System(_))
    }

    pub(super) fn confirm_queue(&mut self) {
        if let Backend::Ffmpeg(source) = &mut self.backend {
            source.confirm_queue();
        }
    }

    pub(super) fn retry_default_queue(&mut self) -> bool {
        match &mut self.backend {
            Backend::Ffmpeg(source) => source.retry_default_queue(),
            Backend::System(_) => false,
        }
    }

    pub(super) fn open(&self, start: Start, hardware: bool) -> Result<Stream, Issue> {
        match &self.backend {
            Backend::Ffmpeg(source) => source.open(start, hardware).map(Stream::Ffmpeg),
            Backend::System(source) => Ok(Stream::System(source.open(start, hardware))),
        }
    }

    /// After FFmpeg fails, read the clip with the system's decoder instead. Returns whether it switched.
    pub(super) fn fall_back(&mut self) -> bool {
        if !matches!(self.backend, Backend::Ffmpeg(_)) {
            return false;
        }
        match system::Source::stage(&self.bytes, || false) {
            Ok(source) => {
                self.backend = Backend::System(source);
                true
            }
            Err(_) => false,
        }
    }

    /// The issue to report once every decoder has failed. A codec the system can't read is only worth installing
    /// FFmpeg for when it isn't installed already.
    pub(super) fn reported(&self, issue: Issue) -> Issue {
        match issue {
            Issue::Codec if self.had_ffmpeg => Issue::Decode,
            issue => issue,
        }
    }
}

pub(super) enum Stream {
    Ffmpeg(ffmpeg::Stream),
    System(system::Stream),
}

impl Stream {
    pub(super) fn next(&mut self, cancelled: impl Fn() -> bool) -> Result<Option<RgbaImage>, Issue> {
        match self {
            Self::Ffmpeg(stream) => stream.next(cancelled),
            Self::System(stream) => stream.next(cancelled),
        }
    }
}
