//! A background decoder driven by the same sample as the note layer. Playback submits
//! just the latest position. Only a headless snapshot waits for an exact image.

mod cache;
mod decoder;
mod ffmpeg;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use image::RgbaImage;
use urg_playback::LoopRange;
use urg_video::grid::Grid;

use crate::Language;

const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(14);
const MAX_LAG: f64 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Issue {
    Absent,
    Missing,
    Unsupported,
    Storage,
    Decode,
    Timeout,
    Stopped,
}

impl Issue {
    pub(super) fn message(self, language: Language) -> &'static str {
        let (zh, en) = match self {
            Self::Absent => ("找不到视频，改用静态背景", "Video missing. Using a static background."),
            Self::Missing => (
                "无法启动 FFmpeg，改用静态背景",
                "FFmpeg unavailable. Using a static background.",
            ),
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

#[derive(Default)]
struct Slot {
    target: Option<u64>,
    sample: Option<Sample>,
    cache: cache::LoopFrames,
    stopped: bool,
    issue: Option<Issue>,
    changed: bool,
}

impl Slot {
    fn select_loop(&mut self, range: Option<LoopRange>) {
        self.cache.select(range);
        // Setting A while paused can leave the current frame unchanged, so
        // there may be no new decoder result to seed the beginning of the lap.
        if let Some(current) = &self.sample {
            self.cache.insert(current);
        }
    }

    fn pending(&self) -> bool {
        !self.stopped
            && self.issue.is_none()
            && self
                .target
                .is_some_and(|target| !self.sample.as_ref().is_some_and(|s| s.matches(target)))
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

    fn run(&self, bytes: Arc<[u8]>, hardware: bool) -> Result<(), Issue> {
        let source = ffmpeg::Source::new(&bytes, || self.lock().stopped)?;
        let mut decoder = decoder::Decoder::new(source, hardware);
        loop {
            let (target, retain_from) = {
                let state = self
                    .wake
                    .wait_while(self.lock(), |s| !s.stopped && !s.pending())
                    .map_err(|_| Issue::Stopped)?;
                if state.stopped {
                    return Ok(());
                }
                let target = state.target.ok_or(Issue::Stopped)?;
                (target, state.cache.first_needed(target))
            };
            let cancelled = || {
                let state = self.lock();
                // Let small advances finish while the process is starting. Repeatedly
                // restarting for normal playback could otherwise starve a slow machine.
                state.stopped
                    || state
                        .target
                        .is_none_or(|now| now < target || now - target > 3 * u64::from(Grid::default().fps()))
            };
            let retain = |sample: &Sample| {
                if retain_from.is_some() {
                    self.lock().cache.insert(sample);
                }
            };
            match decoder.read(target, retain_from, cancelled, retain) {
                Ok(sample) => {
                    let mut slot = self.lock();
                    // A scrub back to the existing image can supersede an in-flight read.
                    if slot.pending() && slot.target.is_some_and(|now| sample.index <= now) {
                        slot.sample = Some(sample);
                        slot.changed = true;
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
    fn start(bytes: Arc<[u8]>, hardware: bool) -> Result<Self, Issue> {
        let shared = Arc::new(Shared::default());
        let thread = shared.clone();
        let worker = thread::Builder::new()
            .name("background video".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(|| thread.run(bytes, hardware)).unwrap_or(Err(Issue::Stopped));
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
        playing: bool,
        sync: bool,
        range: Option<LoopRange>,
    ) -> Result<Option<Arc<RgbaImage>>, Issue> {
        let mut slot = self.shared.lock();
        slot.changed = false;
        slot.select_loop(range);
        let cached = slot.cache.get(target);
        // While presenting the cached prefix, give the worker the first
        // missing frame. The decoder can restart before the prefix runs out.
        let mut requested = target;
        if let Some(sample) = &cached {
            if playing && let Some(next) = slot.cache.first_needed(target) {
                requested = target.max(next);
            } else {
                slot.sample = Some(sample.clone());
            }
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
        if let Some(sample) = cached {
            return Ok(Some(sample.image));
        }
        let sample = slot.sample.as_ref().filter(|s| s.visible(target, playing && !sync));
        Ok(sample.map(|s| s.image.clone()))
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

pub(super) struct Movie {
    bytes: Arc<[u8]>,
    session: Option<Session>,
    failed: bool,
    sync: bool,
}

impl Movie {
    pub(super) fn new(bytes: Arc<[u8]>, sync: bool) -> Self {
        Self {
            bytes,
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
        playing: bool,
        software: bool,
        range: Option<LoopRange>,
    ) -> Result<Option<Arc<RgbaImage>>, Issue> {
        if self.failed {
            return Ok(None);
        }
        let Some(index) = Grid::default().frame_at(seconds) else {
            if let Some(session) = &self.session {
                let mut slot = session.shared.lock();
                slot.target = None;
                slot.cache.select(range);
                slot.changed = false;
            }
            return Ok(None);
        };
        let range = if self.sync { None } else { range };
        let result = (|| {
            if self.session.is_none() {
                self.session = Some(Session::start(self.bytes.clone(), !software)?);
            }
            self.session
                .as_ref()
                .ok_or(Issue::Stopped)?
                .request(index, playing, self.sync, range)
        })();
        if result.is_err() {
            self.session = None;
            self.failed = true;
        }
        result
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
