//! A background decoder driven by the same sample as the note layer. Playback submits
//! just the latest position. Only a headless snapshot waits for an exact image.

mod backend;
mod cache;
mod decoder;
mod ffmpeg;
mod system;
#[cfg(test)]
pub(crate) mod tests;

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use image::RgbaImage;
use urg_playback::LoopRange;
use urg_video::grid::Grid;

use crate::Language;

const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(14);
const MAX_LAG: f64 = 0.1;
const PREROLL_SECONDS: f64 = 0.5;
const LOOKAHEAD: usize = 2;
// At 4x on a 30 Hz display, a draw just across a grid boundary can advance five slots.
const MAX_LOOKAHEAD: usize = 5;
const CATCH_UP_SECONDS: u64 = 3;

fn initial_stride(rate: f64) -> usize {
    (rate.ceil() as usize).min(MAX_LOOKAHEAD)
}

fn can_follow(from: u64, to: u64) -> bool {
    to.checked_sub(from)
        .is_some_and(|distance| distance <= CATCH_UP_SECONDS * u64::from(Grid::default().fps()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Issue {
    Absent,
    /// Neither FFmpeg nor a system decoder can be used (D833).
    Missing,
    /// The system decoder can't read this clip's codec, and FFmpeg isn't installed (D833).
    Codec,
    Unsupported,
    Storage,
    Decode,
    Timeout,
    Stopped,
}

// What to install where neither FFmpeg nor the system can play a video, by platform (D833).
#[cfg(windows)]
const MISSING: (&str, &str) = (
    "没有可用的视频解码器，改用静态背景。\
     可安装 FFmpeg（如 winget install ffmpeg）或 Windows 的媒体功能包，再重新打开谱面",
    "No video decoder. Using a static background. Install FFmpeg (winget install ffmpeg) or the Windows Media \
     Feature Pack, then reopen the chart.",
);
#[cfg(target_os = "macos")]
const MISSING: (&str, &str) = (
    "没有可用的视频解码器，改用静态背景。\
     可安装 FFmpeg（如 brew install ffmpeg），再重新打开谱面",
    "No video decoder. Using a static background. Install FFmpeg (brew install ffmpeg), then reopen the chart.",
);
#[cfg(not(any(windows, target_os = "macos")))]
const MISSING: (&str, &str) = (
    "没有可用的视频解码器，改用静态背景。\
     可安装 FFmpeg（如 sudo apt install ffmpeg）或 GStreamer 的解码插件，再重新打开谱面",
    "No video decoder. Using a static background. Install FFmpeg (sudo apt install ffmpeg) or GStreamer's \
     decoder plugins, then reopen the chart.",
);
#[cfg(windows)]
const CODEC: (&str, &str) = (
    "系统解码器不支持这个视频的编码，改用静态背景。\
     可安装 FFmpeg（如 winget install ffmpeg），再重新打开谱面",
    "The system can't decode this video. Using a static background. Install FFmpeg (winget install ffmpeg), then \
     reopen the chart.",
);
#[cfg(target_os = "macos")]
const CODEC: (&str, &str) = (
    "系统解码器不支持这个视频的编码，改用静态背景。\
     可安装 FFmpeg（如 brew install ffmpeg），再重新打开谱面",
    "The system can't decode this video. Using a static background. Install FFmpeg (brew install ffmpeg), then \
     reopen the chart.",
);
#[cfg(not(any(windows, target_os = "macos")))]
const CODEC: (&str, &str) = (
    "系统解码器不支持这个视频的编码，改用静态背景。\
     可安装 FFmpeg（如 sudo apt install ffmpeg），再重新打开谱面",
    "The system can't decode this video. Using a static background. Install FFmpeg (sudo apt install ffmpeg), \
     then reopen the chart.",
);

impl Issue {
    pub(super) fn message(self, language: Language) -> &'static str {
        let (zh, en) = match self {
            Self::Absent => ("找不到视频，改用静态背景", "Video missing. Using a static background."),
            Self::Missing => MISSING,
            Self::Codec => CODEC,
            Self::Unsupported => (
                "视频容器无法识别，改用静态背景",
                "Unknown video container. Using a static background.",
            ),
            Self::Storage => (
                "无法暂存视频，请检查临时目录",
                "Could not stage video. Check temporary storage.",
            ),
            Self::Decode | Self::Stopped => (
                "视频解码失败，改用静态背景",
                "Video decode failed. Using a static background.",
            ),
            Self::Timeout => (
                "视频解码超时，改用静态背景",
                "Video decoder timed out. Using a static background.",
            ),
        };
        if language == Language::Chinese { zh } else { en }
    }
}

#[derive(Clone)]
struct Sample {
    index: u64,
    image: Arc<RgbaImage>,
    last: bool,
}

impl Sample {
    fn matches(&self, target: u64) -> bool {
        self.index == target || (self.last && self.index < target)
    }

    fn visible(&self, target: u64, playing: bool) -> bool {
        self.matches(target)
            || (playing
                && target
                    .checked_sub(self.index)
                    .is_some_and(|lag| Grid::default().time(lag) <= MAX_LAG))
    }
}

#[derive(Clone, Copy)]
struct LoopRead {
    first_needed: u64,
    last: u64,
}

#[derive(Default)]
struct Slot {
    target: Option<u64>,
    // Last requested playhead and rate. The decoder may be ahead or restarting a loop.
    playing: Option<(u64, f64)>,
    advances: [usize; 2],
    // Earliest request since playback started or last jumped.
    follow_from: Option<u64>,
    sample: Option<Sample>,
    // Keep drawable frames here instead of queuing them in the pipe.
    recent: [Option<Sample>; MAX_LOOKAHEAD],
    cache: cache::LoopFrames,
    displayed_in_loop: Option<u64>,
    stopped: bool,
    issue: Option<Issue>,
    changed: bool,
}

impl Slot {
    fn observe(&mut self, draw: Option<(u64, f64)>) {
        // Decoder notifications can redraw the same position. Only count distinct
        // draws, keeping both strides when 2.5x alternates between two and three.
        if draw == self.playing {
            return;
        }
        self.advances = match (self.playing, draw) {
            // After starting or changing speed, allow for a 30 Hz draw cadence.
            // Actual strides replace this estimate within two distinct draws.
            (old, Some((_, rate))) if old.is_none_or(|(_, previous)| previous != rate) => [initial_stride(rate), 0],
            (Some((old, _)), Some((now, _))) if now > old && now - old <= MAX_LOOKAHEAD as u64 => {
                [(now - old) as usize, self.advances[0]]
            }
            _ => [0; 2],
        };
        self.playing = draw;
    }

    fn lookahead(&self) -> usize {
        let observed = LOOKAHEAD.max(self.advances[0]).max(self.advances[1]);
        // Higher refresh rates shorten the stride, not the time needed to open
        // the decoder. Near B allow the same preparation time as at 30 Hz.
        if let Some((index, rate)) = self.playing
            && let Some(end) = self.cache.end_frame()
            && end.saturating_sub(index) < MAX_LOOKAHEAD as u64
        {
            return observed.max(initial_stride(rate));
        }
        observed
    }

    fn select_loop(&mut self, range: Option<LoopRange>) {
        let was_linear = self.cache.end_frame().is_none();
        if self.cache.select(range) {
            // A paused playhead can be behind the newest decoded image. Let a
            // newly selected loop keep those exact frames before clearing lookahead.
            if was_linear {
                for frame in self.recent.iter().flatten() {
                    self.cache.insert(frame);
                }
            }
            self.recent.fill(None);
            self.observe(None);
            self.displayed_in_loop = None;
            self.follow_from = None;
        }
        // Setting A while paused can leave the current frame unchanged, so
        // there may be no new decoder result to seed the beginning of the lap.
        if let Some(current) = &self.sample {
            self.cache.insert(current);
        }
    }

    fn visible(&self, index: u64, playing: bool) -> Option<Sample> {
        self.cache.get(index).or_else(|| {
            // The decoder can still be at the end of the previous lap. Let a
            // displayed cache hit take part in the usual short playback hold
            // without turning it into an exact hit or replacing the cursor.
            let held = self
                .displayed_in_loop
                .filter(|_| playing)
                .and_then(|i| self.cache.get(i));
            self.sample
                .iter()
                .chain(held.iter())
                .chain(self.recent.iter().flatten())
                .filter(|s| s.visible(index, playing))
                .max_by_key(|s| s.index)
                .cloned()
        })
    }

    // Read one frame at a time even when a previous scrub moved the decoder
    // past the playhead. Seeking directly to the last prefetch slot can omit
    // the frame immediately before a whole-second boundary.
    fn linear_target(&self, index: u64) -> u64 {
        let Some(sample) = &self.sample else { return index };
        let limit = index.saturating_add(self.lookahead() as u64);
        if !(index..=limit).contains(&sample.index) || self.visible(index, false).is_none() {
            return index;
        }
        if sample.last || sample.index == limit {
            return sample.index;
        }
        sample.index + 1
    }

    fn tail_ready(&self, index: u64, end: u64, next: u64) -> bool {
        let keep = self.lookahead();
        if end.saturating_sub(index) >= keep as u64 {
            return false;
        }
        if keep == LOOKAHEAD {
            // The normal two-frame window still waits for an explicit draw near B.
            return self.visible(end, false).is_some();
        }
        // Publishing the first gap pushes the newest sample into recent and may
        // evict a cached image. Require every remaining slot to survive that push.
        if self.sample.as_ref().is_some_and(|s| s.matches(next)) {
            return (index..=end).all(|i| self.visible(i, false).is_some());
        }
        let retained = self.sample.iter().chain(self.recent[..keep - 1].iter().flatten());
        (index..=end).all(|i| retained.clone().any(|s| s.matches(i)))
    }

    fn request_index(&self, index: u64) -> u64 {
        let Some(next) = self.cache.first_needed(index) else {
            return index;
        };
        let Some(end) = self.cache.end_frame() else {
            return index;
        };
        let ahead = index.saturating_add(self.lookahead() as u64).min(end);
        // Approach the first uncached frame while playing the prefix. Once it
        // arrives, the next draw can already be several frames beyond it.
        if next > index && (next >= ahead || self.visible(next, false).is_none()) {
            return next;
        }
        // Wait for an exact frame after a seek even when the decoder is slightly ahead.
        if self.visible(index, false).is_none() {
            return index;
        }
        if next < index && self.tail_ready(index, end, next) {
            return next;
        }
        if self
            .sample
            .as_ref()
            .is_some_and(|s| !s.last && (index..=ahead).contains(&s.index))
        {
            return ahead;
        }
        index
    }

    fn publish(&mut self, sample: Sample) -> bool {
        // A scrub back to an existing image can supersede an in-flight read.
        let Some(target) = self.target else { return false };
        if !self.pending() || sample.index > target {
            return false;
        }
        // Restarting while the tail is visible reserves just one slot. Earlier
        // images may enter the loop cache but must not displace a remaining frame.
        if self.playing.is_some_and(|(display, _)| target < display) && !sample.matches(target) {
            return false;
        }
        if (self.playing.is_some() || self.cache.end_frame().is_some())
            && self.sample.as_ref().is_some_and(|s| s.index != sample.index)
        {
            let keep = self.lookahead();
            self.recent[..keep].rotate_right(1);
            self.recent[keep..].fill(None);
            self.recent[0] = self.sample.take();
        }
        let index = sample.index;
        self.sample = Some(sample);
        // Complete the bounded lookahead even when the next draw isn't due yet.
        if let Some((display, _)) = self.playing
            && target == index
        {
            if self.cache.end_frame().is_none() {
                self.target = Some(self.linear_target(display));
            } else if (display..display + self.lookahead() as u64).contains(&index) {
                // At high speed the next draw may already be in the next lap.
                // Only the complete tail can trigger a single read of its first gap.
                let ahead = self.request_index(display);
                let restart = self.lookahead() > LOOKAHEAD && ahead < display && self.cache.end_frame() == Some(index);
                if restart || (ahead > index && ahead <= display + self.lookahead() as u64) {
                    self.target = Some(ahead);
                }
            }
        }
        self.changed = true;
        true
    }

    fn loop_read(&self, target: u64) -> Option<LoopRead> {
        Some(LoopRead {
            first_needed: self.cache.first_needed(target)?,
            last: self.cache.end_frame()?,
        })
    }

    fn read_index(&self, next: Option<u64>) -> Option<u64> {
        let target = self.target?;
        // A loop can restart while the previous lap is still on screen. Read
        // the prefetch in order, even without a usable pipe cursor. Otherwise
        // the next draw can cancel the open, or a whole-second seek can skip
        // the last frame of the preceding second.
        if let Some((display, _)) = self.playing
            && self.cache.end_frame().is_some()
            && display < target
            && target - display <= self.lookahead() as u64
            && let Some(missing) = (display + 1..target).find(|&i| self.visible(i, false).is_none())
        {
            return Some(missing);
        }
        // While FFmpeg opens, many small advances can add up to more than
        // the seek threshold. Keep reading an open stream in the same run.
        // A deliberate seek still goes directly to the latest target.
        if let (Some(next), Some(first)) = (next, self.follow_from)
            && next > first
            && next < target
            && can_follow(next - 1, target)
        {
            return Some(next);
        }
        Some(target)
    }

    fn pending(&self) -> bool {
        let Some(target) = self.target else { return false };
        if self.stopped || self.issue.is_some() || self.sample.as_ref().is_some_and(|s| s.matches(target)) {
            return false;
        }
        // A pause needs the exact displayed frame, even when the decoder is several
        // frames ahead. Loop requests can also be filling a hole in the cache.
        self.cache.end_frame().is_some() || !self.recent.iter().flatten().any(|s| s.matches(target))
    }
}

#[derive(Default)]
struct Shared {
    slot: Mutex<Slot>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run(&self, clip: Clip, hardware: bool) -> Result<(), Issue> {
        let source = backend::Source::stage(clip.bytes.clone(), clip.start > 0.0, || self.lock().stopped)?;
        let mut decoder = decoder::Decoder::new(source, hardware);
        loop {
            let (target, window) = {
                let state = self
                    .wake
                    .wait_while(self.lock(), |s| !s.stopped && !s.pending())
                    .map_err(|_| Issue::Stopped)?;
                if state.stopped {
                    return Ok(());
                }
                let target = state.read_index(decoder.next_index()).ok_or(Issue::Stopped)?;
                (target, state.loop_read(target))
            };
            let cancelled = || {
                let state = self.lock();
                // Let small advances finish while the process is starting. Repeatedly
                // restarting for normal playback could otherwise starve a slow machine.
                state.stopped || state.target.is_none_or(|now| !can_follow(target, now))
            };
            let retain = |sample: &Sample| {
                if window.is_some() {
                    let mut slot = self.lock();
                    slot.cache.insert(sample);
                    if sample.index != target && slot.publish(sample.clone()) {
                        self.wake.notify_all();
                    }
                }
            };
            match decoder.read(target, window, cancelled, retain) {
                Ok(sample) => {
                    if self.lock().publish(sample) {
                        self.wake.notify_all();
                    }
                }
                Err(Issue::Stopped) => continue,
                Err(issue) => return Err(issue),
            }
        }
    }
}

struct Session {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl Session {
    fn start(clip: Clip, hardware: bool) -> Result<Self, Issue> {
        let shared = Arc::new(Shared::default());
        let thread = shared.clone();
        let worker = thread::Builder::new()
            .name("background video".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(|| thread.run(clip, hardware)).unwrap_or(Err(Issue::Stopped));
                let mut state = thread.lock();
                if !state.stopped {
                    state.issue = Some(result.err().unwrap_or(Issue::Stopped));
                    state.changed = true;
                    thread.wake.notify_all();
                }
            })
            .map_err(|_| Issue::Decode)?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    fn request(
        &self,
        target: u64,
        rate: Option<f64>,
        sync: bool,
        range: Option<LoopRange>,
    ) -> Result<Option<Arc<RgbaImage>>, Issue> {
        let mut slot = self.shared.lock();
        slot.changed = false;
        slot.select_loop(range);
        let rate = rate.filter(|_| !sync);
        let playing = rate.is_some();
        slot.observe(rate.map(|speed| (target, speed)));
        let requested = if !playing {
            target
        } else if range.is_some() {
            slot.request_index(target)
        } else {
            slot.linear_target(target)
        };
        // Only a loop selects a replacement from its cache. In linear playback
        // keep the newest sample so resuming never seeks back into the lookahead.
        if range.is_some()
            && requested == target
            && let Some(hit) = slot.visible(target, false)
        {
            slot.sample = Some(hit);
        }
        if !playing {
            slot.follow_from = None;
        } else if slot.follow_from.is_none() || Grid::default().read(slot.target, requested).restart.is_some() {
            slot.follow_from = Some(requested);
        }
        if slot.target != Some(requested) {
            slot.target = Some(requested);
            if slot.pending() {
                self.shared.wake.notify_all();
            }
        }
        if sync && slot.pending() {
            (slot, _) = self
                .shared
                .wake
                .wait_timeout_while(slot, SNAPSHOT_TIMEOUT, |s| s.pending())
                .map_err(|_| Issue::Stopped)?;
            if slot.pending() {
                return Err(Issue::Timeout);
            }
        }
        if let Some(issue) = slot.issue {
            return Err(issue);
        }
        let image = slot.visible(target, playing);
        slot.displayed_in_loop = if playing && range.is_some() {
            image.as_ref().map(|s| s.index)
        } else {
            None
        };
        Ok(image.map(|s| s.image))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.lock().stopped = true;
        self.shared.wake.notify_all();
        if let Some(thread) = self.worker.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Clone)]
struct Clip {
    bytes: Arc<[u8]>,
    start: f64,
}

pub(super) struct Movie {
    clip: Clip,
    session: Option<Session>,
    failed: bool,
    sync: bool,
}

fn video_delay(bytes: &[u8]) -> Option<f64> {
    urg_video::webm::video_delay(bytes).or_else(|| urg_video::mp4::video_delay(bytes))
}

impl Movie {
    pub(super) fn new(bytes: Arc<[u8]>, sync: bool) -> Self {
        let start = video_delay(&bytes).unwrap_or(0.0);
        Self {
            clip: Clip { bytes, start },
            session: None,
            failed: false,
            sync,
        }
    }

    pub(super) fn reset(&mut self) {
        self.session = None;
        self.failed = false;
    }

    pub(super) fn frame(
        &mut self,
        seconds: f64,
        rate: Option<f64>,
        software: bool,
        range: Option<LoopRange>,
    ) -> Result<Option<Arc<RgbaImage>>, Issue> {
        if self.failed {
            return Ok(None);
        }
        // The first picture can start between two grid ticks. Compare the original
        // clock first, including on a rewind into the same slot as picture zero.
        let start = self.clip.start;
        // The decoder needs wall time. At 4x, half a song second would only leave 125 ms.
        let preparing = !self.sync
            && rate.is_some_and(|speed| (start - PREROLL_SECONDS * speed..start).contains(&seconds))
            && range.is_none_or(|r| r.end() > start || seconds >= r.end());
        // Cache only the part that can be displayed. Keep both the playhead
        // and the loop on the song grid, so fractional delays do not shift it.
        let range = range.and_then(|r| LoopRange::new(r.start().max(start), r.end()).ok());
        let time = if preparing { start } else { seconds };
        let Some(index) = Grid::default().frame_at(time).filter(|_| time >= start) else {
            if let Some(session) = &self.session {
                let mut slot = session.shared.lock();
                slot.target = None;
                slot.observe(None);
                slot.displayed_in_loop = None;
                slot.follow_from = None;
                slot.select_loop(range);
                slot.changed = false;
            }
            return Ok(None);
        };
        let range = if self.sync { None } else { range };
        let result = (|| {
            if self.session.is_none() {
                self.session = Some(Session::start(self.clip.clone(), !software)?);
            }
            self.session
                .as_ref()
                .ok_or(Issue::Stopped)?
                .request(index, rate, self.sync, range)
        })();
        if result.is_err() {
            self.session = None;
            self.failed = true;
        }
        result.map(|frame| if preparing { None } else { frame })
    }

    pub(super) fn pending(&self) -> bool {
        self.session.as_ref().is_some_and(|session| {
            let state = session.shared.lock();
            state.changed || state.pending()
        })
    }

    pub(super) fn poll(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| std::mem::take(&mut session.shared.lock().changed))
    }
}
