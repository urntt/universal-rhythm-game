//! Minimal local crash history. Treat data read back from the profile as untrusted.
//! Neither an exception message nor any raw backtrace, URL or diagnostic draft belongs in a record.

use serde::{Deserialize, Serialize};
use urg_logging::report::{Kind, Report};

use super::{Draft, END_OF_YEAR_9999, Environment, Record, Renderer, diagnostic, timestamp};

/// Maximum recognized source locations per saved crash.
pub const MAX_FRAMES: usize = 32;
/// Reject larger database records before attempting JSON decoding.
pub const CRASH_BYTES: usize = 8192;
/// Number of saved reports read per page. Age, not page size, determines retention.
pub const CRASH_PAGE: usize = 20;

/// Stable script names for player stack frames. Never include a complete script URL.
pub const WEB_SOURCES: &[&str] = &[
    "aac.mjs",
    "app.mjs",
    "archives.mjs",
    "backups.mjs",
    "calibration.mjs",
    "catalog.mjs",
    "client.mjs",
    "convert.mjs",
    "cover.mjs",
    "database.mjs",
    "diagnostics.mjs",
    "draw.mjs",
    "extra-videos.mjs",
    "faults.mjs",
    "fixed-layer.mjs",
    "gpu-timer.mjs",
    "hints.mjs",
    "hit-levels.mjs",
    "input-markers.mjs",
    "hud-layout.mjs",
    "install.mjs",
    "journal.mjs",
    "library.mjs",
    "loop-audio.mjs",
    "loop-pictures.mjs",
    "media-clock.mjs",
    "media.mjs",
    "music-level.mjs",
    "monitor.mjs",
    "mp3.mjs",
    "offline.mjs",
    "offsets.mjs",
    "options.mjs",
    "originals.mjs",
    "pcm.mjs",
    "player.mjs",
    "results.mjs",
    "ring-layout.mjs",
    "screen-effects.mjs",
    "settings.mjs",
    "skin-audio.mjs",
    "skins.mjs",
    "sha256.mjs",
    "site-storage.mjs",
    "song-grid.mjs",
    "speed.mjs",
    "sync-readings.mjs",
    "sync-view.mjs",
    "timeline.mjs",
    "tint.mjs",
    "transfer.mjs",
    "ui.mjs",
    "video-sync.mjs",
    "vorbis.mjs",
    "webm.mjs", // Earlier offline players logged this module before WebM indexing moved into Wasm.
    "worker.mjs",
];

// This is a disclosure allowlist, not a directory scan. A name here must be safe to display
// even if a different module in a future version of the application emits the same frame.
const NATIVE_SOURCES: &[&str] = &[
    "accents.rs",
    "attach.rs",
    "audio/device.rs",
    "audio/device/clock.rs",
    "audio/device/faders.rs",
    "audio/formats.rs",
    "audio/mixer.rs",
    "audio/mixer/groups.rs",
    "audio/mixer/sustain.rs",
    "audio/mod.rs",
    "audio/routes.rs",
    "audio/track.rs",
    "audio/track/cache.rs",
    "audio/track/recording.rs",
    "backup.rs",
    "backup/export.rs",
    "backup/import.rs",
    "backup/merge.rs",
    "backup/preferences.rs",
    "backup/skins.rs",
    "calibration.rs",
    "canvas.rs",
    "choices.rs",
    "cover.rs",
    "desktop/backups.rs",
    "desktop/backups/io.rs",
    "desktop/backups/settings.rs",
    "desktop/calibrate.rs",
    "desktop/convert.rs",
    "desktop/convert/files.rs",
    "desktop/convert/form.rs",
    "desktop/convert/labels.rs",
    "desktop/database.rs",
    "desktop/diagnostics.rs",
    "desktop/diagnostics/fault.rs",
    "desktop/diagnostics/input.rs",
    "desktop/diagnostics/recorder.rs",
    "desktop/diagnostics/store.rs",
    "desktop/draw.rs",
    "desktop/editor.rs",
    "desktop/font.rs",
    "desktop/gpu.rs",
    "desktop/gpu/choice.rs",
    "desktop/gpu/recovery.rs",
    "desktop/gpu/sync.rs",
    "desktop/gpu/timing.rs",
    "desktop/icon.rs",
    "desktop/keys.rs",
    "desktop/library.rs",
    "desktop/library/browse.rs",
    "desktop/library/jobs.rs",
    "desktop/library/store.rs",
    "desktop/main.rs",
    "desktop/model.rs",
    "desktop/model/layout.rs",
    "desktop/model/loading.rs",
    "desktop/model/memory.rs",
    "desktop/model/menu.rs",
    "desktop/model/monitor.rs",
    "desktop/model/recovery.rs",
    "desktop/model/speed.rs",
    "desktop/movie.rs",
    "desktop/movie/backend.rs",
    "desktop/movie/cache.rs",
    "desktop/movie/decoder.rs",
    "desktop/movie/ffmpeg.rs",
    "desktop/movie/system.rs",
    "desktop/outputs.rs",
    "desktop/outputs/check.rs",
    "desktop/outputs/probe.rs",
    "desktop/preedit.rs",
    "desktop/preedit/line.rs",
    "desktop/profile.rs",
    "desktop/profile/devices.rs",
    "desktop/profile/offsets.rs",
    "desktop/reading.rs",
    "desktop/scene.rs",
    "desktop/screen.rs",
    "desktop/self_check.rs",
    "desktop/skins.rs",
    "desktop/skins/labels.rs",
    "desktop/skins/store.rs",
    "desktop/skins/store/backup.rs",
    "desktop/song.rs",
    "desktop/song/artwork.rs",
    "desktop/startup.rs",
    "desktop/startup/prompt.rs",
    "desktop/ui.rs",
    "desktop/ui/backups.rs",
    "desktop/ui/calibration.rs",
    "desktop/ui/controls.rs",
    "desktop/ui/convert.rs",
    "desktop/ui/convert/choices.rs", // Earlier players logged this module before its choices moved.
    "desktop/ui/convert/result.rs",
    "desktop/ui/diagnostics.rs",
    "desktop/ui/feedback.rs",
    "desktop/ui/library.rs",
    "desktop/ui/menu.rs",
    "desktop/ui/outputs.rs",
    "desktop/ui/pages.rs",
    "desktop/ui/player.rs",
    "desktop/ui/player/compact.rs",
    "desktop/ui/popup.rs",
    "desktop/ui/popup/skins.rs",
    "desktop/ui/shortcuts.rs",
    "desktop/ui/sync.rs",
    "desktop/ui/text.rs",
    "desktop/ui/tuning.rs",
    "desktop/window.rs",
    "desktop/window/finger.rs",
    "desktop/window/logs.rs",
    "desktop/window/text.rs",
    "desktop/worker.rs",
    "diagnostics.rs",
    "diagnostics/crash.rs",
    "diagnostics/events.rs",
    "diagnostics/reports.rs",
    "exchange.rs",
    "gestures.rs",
    "grades.rs",
    "hud.rs",
    "hud/difficulty.rs",
    "hud/readings.rs",
    "lib.rs",
    "music_source.rs",
    "performance.rs",
    "performance/sync.rs",
    "screen.rs",
    "slides.rs",
    "skins.rs",
    "skins/atlas.rs",
    "skins/atlas/usage.rs",
    "skins/library.rs",
    "skins/lines.rs",
    "skins/sounds.rs",
    "stage/count.rs",
    "stage/effects.rs",
    "stage/grades.rs",
    "stage/lanes.rs",
    "stage/lines.rs",
    "stage/mod.rs",
    "stage/ring.rs",
    "stage/sensors.rs",
    "stage/slides.rs",
    "stage/sprites.rs",
    "videos.rs",
    "view.rs",
    "vorbis.rs",
];

/// A bounded category for an unrecoverable host failure or uncaught script error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Cause {
    /// The main thread unwound out of the player.
    Panic,
    /// The desktop window or event loop failed.
    Window,
    /// Rendering could not continue.
    Graphics,
    /// An uncaught error reached the browser window.
    Script,
    /// An unhandled promise rejection originated in a player script.
    Rejection,
    /// A player worker reported an uncaught exception.
    Worker,
}

impl Cause {
    /// Stable English log text, with no original exception data.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Panic => "The main player thread stopped unexpectedly.",
            Self::Window => "The window or event loop failed.",
            Self::Graphics => "Rendering could not continue.",
            Self::Script => "Uncaught error in a player script.",
            Self::Rejection => "Unhandled promise rejection in the player.",
            Self::Worker => "A player worker stopped unexpectedly.",
        }
    }
}

/// A recognized program location. Discard absolute paths, function names, arguments and addresses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    source: String,
    line: u32,
    column: u32,
}

impl Frame {
    /// Project a Rust source location onto the fixed list of client modules.
    pub fn native(file: &str, line: u32, column: u32) -> Option<Self> {
        let path = file.replace('\\', "/");
        let path = path
            .strip_prefix("apps/client/src/")
            .or_else(|| path.rsplit_once("/apps/client/src/").map(|(_, suffix)| suffix))?;
        let source = NATIVE_SOURCES.iter().find(|&&name| name == path)?;
        (line > 0).then(|| Self {
            source: (*source).to_owned(),
            line,
            column,
        })
    }

    /// Parse a single Rust backtrace location, never the symbol above it.
    pub fn location(location: &str) -> Option<Self> {
        let raw = location.trim().strip_prefix("at ")?;
        let (raw, last) = raw.rsplit_once(':')?;
        let last = last.parse().ok()?;
        if let Some((path, line)) = raw.rsplit_once(':')
            && let Ok(line) = line.parse()
        {
            return Self::native(path, line, last);
        }
        Self::native(raw, last, 0)
    }

    fn valid(&self, web: bool) -> bool {
        let sources = if web { WEB_SOURCES } else { NATIVE_SOURCES };
        self.line > 0 && sources.contains(&self.source.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    at: i64,
    version: String,
    cause: Cause,
    platform: String,
    target: String,
    renderer: Renderer,
    frames: Vec<Frame>,
}

/// Validated crash context for local storage. Free text and attached logs are never persisted here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crash(Payload);

fn valid_version(version: &str) -> bool {
    let numeric = |s: &str| !s.is_empty() && s.len() <= 10 && s.bytes().all(|b| b.is_ascii_digit());
    let core = if let Some((core, suffix)) = version.split_once('-') {
        let Some((label, number)) = suffix.split_once('.') else {
            return false;
        };
        if !matches!(label, "alpha" | "beta" | "rc" | "dev") || !numeric(number) {
            return false;
        }
        core
    } else {
        version
    };
    core.split('.').count() == 3 && core.split('.').all(numeric)
}

impl Crash {
    /// Capture the current build and recognized native locations.
    pub fn native(at: i64, cause: Cause, renderer: Renderer, frames: impl IntoIterator<Item = Frame>) -> Option<Self> {
        Self::validate(Payload {
            at,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            cause,
            platform: std::env::consts::OS.to_owned(),
            target: std::env::consts::ARCH.to_owned(),
            renderer,
            frames: frames.into_iter().take(MAX_FRAMES).collect(),
        })
    }

    fn validate(payload: Payload) -> Option<Self> {
        let web = payload.platform == "web";
        let runtime = match payload.platform.as_str() {
            "web" => {
                payload.target == "wasm32"
                    && matches!(
                        payload.renderer,
                        Renderer::Unknown | Renderer::Canvas2d | Renderer::WebGl2
                    )
                    && matches!(payload.cause, Cause::Script | Cause::Rejection | Cause::Worker)
            }
            "macos" | "windows" | "linux" => {
                matches!(
                    payload.target.as_str(),
                    "x86_64" | "aarch64" | "x86" | "arm" | "riscv64"
                ) && !matches!(payload.renderer, Renderer::Canvas2d | Renderer::WebGl2)
                    && matches!(payload.cause, Cause::Panic | Cause::Window | Cause::Graphics)
            }
            _ => false,
        };
        (runtime
            && (0..=END_OF_YEAR_9999).contains(&payload.at)
            && valid_version(&payload.version)
            && payload.frames.len() <= MAX_FRAMES
            && payload.frames.iter().all(|frame| frame.valid(web)))
        .then_some(Self(payload))
    }

    /// Read a bounded database record. Reject the whole row if any field is unrecognized.
    pub fn decode(json: &str) -> Option<Self> {
        if json.len() > CRASH_BYTES {
            return None;
        }
        Self::validate(serde_json::from_str(json).ok()?)
    }

    /// Write a validated history entry, without any report attachments.
    ///
    /// # Errors
    /// Returns a serialization error if the payload cannot be encoded as JSON.
    pub fn encode(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&self.0)
    }

    /// UTC milliseconds at which the failure was recorded.
    pub fn at(&self) -> i64 {
        self.0.at
    }

    /// Whether there are any recognized frames to attach.
    pub fn has_stack(&self) -> bool {
        !self.0.frames.is_empty()
    }

    /// Whether this report originated in a browser.
    pub fn web(&self) -> bool {
        self.0.platform == "web"
    }

    fn add(&self, report: &mut Report, environment: bool, stack: bool) {
        if environment {
            report.environment.insert("platform".into(), self.0.platform.clone());
            report.environment.insert("target".into(), self.0.target.clone());
            report
                .environment
                .insert("renderer".into(), format!("{:?}", self.0.renderer));
        }
        if stack && self.has_stack() {
            let frames = self
                .0
                .frames
                .iter()
                .map(|f| format!("{}:{}:{}", f.source, f.line, f.column));
            report.stack = Some(frames.collect::<Vec<_>>().join("\n"));
        }
    }

    /// Preview the saved crash. Exporting this report does not mark it as uploaded.
    pub fn report(&self, environment: bool, stack: bool) -> Report {
        let time = self.at();
        let mut report = Report::new(&format!("crash-{time}"), Kind::Crash, time, &self.0.version);
        report.description = self.0.cause.description().to_owned();
        self.add(&mut report, environment, stack);
        report
    }

    /// Generate a new diagnostic from this crash. Only explicitly selected, still retained
    /// events up to and including the crash time can appear. The original crash stays unchanged.
    pub fn diagnostic(&self, now: i64, selected: &[Record], draft: &Draft, stack: bool) -> Option<Report> {
        let end = selected.partition_point(|r| r.at <= self.at());
        let mut report = diagnostic(now, Environment::default(), &selected[..end], draft)?;
        report.environment.clear();
        report.version.clone_from(&self.0.version);
        report.description = format!(
            "{} · {}\n{}",
            timestamp(self.at()),
            self.0.cause.description(),
            report.description
        );
        self.add(&mut report, draft.environment, stack);
        Some(report)
    }
}
