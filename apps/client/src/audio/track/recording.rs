//! Share an immutable recording and optional whole-track PCM with the waveform worker.

use std::num::NonZeroU32;
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result, ensure};
use urg_audio::analysis::Waveform;
use urg_audio::loading::{Limits, Strategy};
use urg_audio::loudness::TrackLevel;
use urg_audio::stretch::Stereo;

use super::{Cache, Reader, Stream, Track, automatic, scan};

/// How to prepare the current music, independent of output device settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loading {
    /// `None` uses the automatic preview policy.
    pub strategy: Option<Strategy>,
    /// Byte limit for retained stereo PCM, excluding the sliding window and waveform.
    /// Auto also uses this to cap the loop length it can keep beyond a single chunk.
    pub budget: usize,
}

impl Default for Loading {
    fn default() -> Self {
        Self {
            strategy: None,
            budget: Limits::default().decode_bytes as usize,
        }
    }
}

/// How this recording can be played right now. All fallback states allow streaming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadStatus {
    /// Keep the normal sliding playback window only.
    Streaming,
    /// Keep recently used chunks in addition to the playback window.
    Cached,
    /// Stream until the waveform worker finishes.
    Preparing,
    /// Full stereo PCM is available to all playback instances.
    Ready,
    /// A full decode was requested without a usable header length.
    UnknownLength,
    /// The full recording or one chunk would exceed the memory budget.
    TooLarge,
    /// Preparing or allocating optional PCM failed.
    Unavailable,
}

// Arc<Vec<_>> shares the allocation filled on the scan thread. Converting the
// Vec into an Arc slice would briefly require a second full-sized allocation.
pub(super) type Samples = Arc<Vec<Stereo>>;

/// An immutable local recording shared between a waveform scan and any playback streams.
pub struct Recording {
    bytes: Arc<[u8]>,
    rate: NonZeroU32,
    length: Option<usize>,
    loading: Loading,
    prepared: OnceLock<Result<Samples, LoadStatus>>,
    level: Arc<OnceLock<TrackLevel>>,
}

impl Recording {
    /// Check the header and first packet without waiting for a full decode.
    ///
    /// # Errors
    ///
    /// Reports an unsupported, empty or unreadable recording.
    pub fn open(bytes: Arc<[u8]>, loading: Loading) -> Result<Self> {
        let mut stream = Stream::open(bytes.clone())?;
        let first = stream.next()?.context("empty recording")?;
        ensure!(first <= stream.rate.get() as usize, "discontinuity in audio timestamps");
        Ok(Self {
            bytes,
            rate: stream.rate,
            length: stream.length,
            loading,
            prepared: OnceLock::new(),
            level: Arc::default(),
        })
    }

    /// Integrated music loudness and peak after a successful scan of this recording.
    /// Returns `None` during analysis and if the measurement is unavailable.
    pub fn level(&self) -> Option<TrackLevel> {
        self.level.get().copied()
    }

    /// Whether another difficulty refers to the exact same immutable input.
    pub fn uses(&self, bytes: &Arc<[u8]>) -> bool {
        Arc::ptr_eq(&self.bytes, bytes)
    }

    /// Duration in seconds, if available.
    pub fn duration(&self) -> Option<f64> {
        let frames = self.ready().map(|samples| samples.len()).or(self.length)?;
        Some(frames as f64 / f64::from(self.rate.get()))
    }

    /// Stereo bytes needed for a full recording, using the header until a scan completes.
    pub fn decoded_bytes(&self) -> Option<usize> {
        let frames = self.ready().map(|samples| samples.len()).or(self.length)?;
        frames.checked_mul(size_of::<Stereo>())
    }

    /// Change policy without rereading the header. Reuse a ready allocation only if it still fits.
    pub fn with_loading(&self, loading: Loading) -> Self {
        let new = Self {
            bytes: self.bytes.clone(),
            rate: self.rate,
            length: self.length,
            loading,
            prepared: OnceLock::new(),
            level: self.level.clone(),
        };
        if new.status() == LoadStatus::Preparing
            && let Some(samples) = self.ready()
            && samples.capacity() <= loading.budget / size_of::<Stereo>()
        {
            new.prepared.get_or_init(|| Ok(samples.clone()));
        }
        new
    }

    /// Report the chosen strategy or the reason a request fell back to streaming.
    pub fn status(&self) -> LoadStatus {
        if let Some(result) = self.prepared.get() {
            return match result {
                Ok(_) => LoadStatus::Ready,
                Err(status) => *status,
            };
        }
        match self
            .loading
            .strategy
            .unwrap_or_else(|| automatic(self.rate, self.length))
        {
            Strategy::Stream => LoadStatus::Streaming,
            Strategy::Chunks => {
                if Cache::new(self.rate, self.loading.budget).is_some() {
                    LoadStatus::Cached
                } else {
                    LoadStatus::TooLarge
                }
            }
            Strategy::Decode => match self.length {
                None => LoadStatus::UnknownLength,
                Some(n) if n > self.loading.budget / size_of::<Stereo>() => LoadStatus::TooLarge,
                Some(_) => LoadStatus::Preparing,
            },
        }
    }

    /// Build the waveform and, when requested, retain the same samples for playback.
    /// Run on a worker. Cancellation returns `None` without publishing partial samples.
    ///
    /// # Errors
    ///
    /// Reports unreadable audio or waveform analysis errors. Exceeding the PCM
    /// budget only disables the preload, so the waveform can still finish.
    pub fn scan(&self, cancelled: impl Fn() -> bool) -> Result<Option<Waveform>> {
        let limit = self.loading.budget / size_of::<Stereo>();
        let mut pcm = (self.status() == LoadStatus::Preparing).then(|| Ok(Vec::new()));
        let result = scan(self.bytes.clone(), cancelled, |start, packet| {
            if let Some(Ok(samples)) = &mut pcm
                && let Err(reason) = retain(samples, start, packet, self.length.unwrap_or_default(), limit)
            {
                pcm = Some(Err(reason));
            }
        });
        let analysis = result.inspect_err(|_| self.unavailable())?;
        let Some(analysis) = analysis else { return Ok(None) };
        if let Some(pcm) = pcm {
            self.prepared.get_or_init(|| pcm.map(Arc::new));
        }
        if let Some(level) = analysis.level {
            self.level.get_or_init(|| level);
        }
        Ok(Some(analysis.waveform))
    }

    /// Report a worker startup failure or unexpected exit without losing playback.
    pub fn unavailable(&self) {
        if self.status() == LoadStatus::Preparing {
            self.failed();
        }
    }

    pub(super) fn failed(&self) {
        self.prepared.get_or_init(|| Err(LoadStatus::Unavailable));
    }

    pub(super) fn ready(&self) -> Option<&Samples> {
        self.prepared.get()?.as_ref().ok()
    }

    /// Create a playback cursor without decoding the start of the song again.
    /// The first in-range [`Track::window`] reads at the actual playback position.
    /// A pending preload can take over an already playing stream.
    ///
    /// # Errors
    ///
    /// Reports errors opening the stream. Later packet errors are reported by [`Track::window`].
    pub fn track(self: &Arc<Self>) -> Result<Track> {
        // Read status first. A scan finishing between these two observations
        // either supplies the samples now or leaves us subscribed to the result.
        let status = self.status();
        if let Some(samples) = self.ready() {
            return Ok(Track::complete(self.rate, samples.clone()));
        }
        // The recording already passed the first-packet check. Filling a window
        // here would decode the intro on the UI thread even for a seek or a muted track.
        let budget = (status == LoadStatus::Cached).then_some(self.loading.budget);
        let mut reader = Reader::streaming(Stream::open(self.bytes.clone())?, budget);
        reader.set_loop_limit(self.loading);
        if matches!(status, LoadStatus::Preparing | LoadStatus::Cached) {
            reader.recording = Some(self.clone());
        }
        Ok(Track::live(reader))
    }
}

// A header is only an estimate. Check each packet, including any timestamp
// gap, before growing the buffer. Vec's usual geometric growth can exceed the limit.
fn retain(
    samples: &mut Vec<Stereo>,
    start: usize,
    packet: &[Stereo],
    estimate: usize,
    limit: usize,
) -> Result<(), LoadStatus> {
    let end = start.saturating_add(packet.len());
    if end > limit {
        return Err(LoadStatus::TooLarge);
    }
    if end > samples.capacity() {
        let target = estimate.max(end).max(samples.capacity().saturating_mul(2)).min(limit);
        samples
            .try_reserve_exact(target - samples.len())
            .map_err(|_| LoadStatus::Unavailable)?;
    }
    samples.resize(start, [0.0; 2]);
    samples.extend_from_slice(packet);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::wav;

    fn tiny() -> Result<Recording> {
        // Four 16-bit mono frames at 8 kHz. Each one takes eight bytes after stereo conversion.
        Recording::open(
            wav::pcm16(8000, 1, [3, 2, 1, 0]).into(),
            Loading {
                strategy: Some(Strategy::Decode),
                budget: 32,
            },
        )
    }

    #[test]
    fn an_unreliable_header_never_commits_over_budget_or_partial_pcm() -> Result<()> {
        for (length, budget, status) in [
            (None, 32, LoadStatus::UnknownLength),
            (Some(1), 31, LoadStatus::TooLarge),
            (Some(1), 32, LoadStatus::Ready),
        ] {
            let mut music = tiny()?;
            music.length = length;
            music.loading.budget = budget;
            let wave = music.scan(|| false)?.context("waveform")?;
            assert_eq!(wave.duration(), 4.0 / 8000.0);
            assert_eq!(music.status(), status);
            assert_eq!(music.ready().is_some(), status == LoadStatus::Ready);
        }
        Ok(())
    }

    #[test]
    fn gaps_count_toward_the_limit_and_are_silent() {
        let mut pcm = Vec::new();
        assert_eq!(retain(&mut pcm, 0, &[[1.0; 2]], 1, 4), Ok(()));
        assert_eq!(retain(&mut pcm, 3, &[[2.0; 2]], 1, 4), Ok(()));
        assert_eq!(pcm, [[1.0; 2], [0.0; 2], [0.0; 2], [2.0; 2]]);
        assert!(pcm.capacity() <= 4);
        assert_eq!(
            retain(&mut pcm, usize::MAX, &[[1.0; 2]], 1, 4),
            Err(LoadStatus::TooLarge)
        );
    }

    #[test]
    fn a_missing_worker_keeps_playback_available_and_a_ready_worker_can_share_its_result() -> Result<()> {
        let original = Arc::new(tiny()?);
        original.unavailable();
        assert_eq!(original.status(), LoadStatus::Unavailable);
        assert_eq!(original.track()?.strategy(), Strategy::Stream);
        let retry = original.with_loading(Loading::default());
        retry.scan(|| false)?;
        retry.unavailable();
        let changed = retry.with_loading(original.loading);
        assert!(Arc::ptr_eq(
            retry.ready().context("ready after retry")?,
            changed.ready().context("shared samples")?
        ));
        let chunks = retry.with_loading(Loading {
            strategy: Some(Strategy::Chunks),
            budget: 3,
        });
        assert_eq!(chunks.status(), LoadStatus::TooLarge);
        assert!(chunks.ready().is_none());
        Ok(())
    }
}
