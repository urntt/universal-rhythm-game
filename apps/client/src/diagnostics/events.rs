//! Fixed vocabulary shared with the browser. The host cannot provide arbitrary log messages.

use serde::{Deserialize, Serialize};
use urg_logging::{Entry, Level};

macro_rules! events {
    ($($name:ident, $level:ident, $module:literal, $message:literal;)+) => {
        /// A loggable transition. The stable, serialized name is the only payload stored with a time.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub enum Event {
            $(
                #[doc = $message]
                $name,
            )+
        }

        impl Event {
            /// All known event types, in declaration order.
            pub const ALL: &[Self] = &[$(Self::$name,)+];

            /// The severity, module and message, without host- or document-controlled data.
            pub const fn description(self) -> (Level, &'static str, &'static str) {
                match self {
                    $(Self::$name => (Level::$level, $module, $message),)+
                }
            }
        }
    }
}

events! {
    Started, Info, "app", "Player started.";
    UncleanExit, Warn, "app", "The previous run ended unexpectedly.";
    LaunchUnavailable, Warn, "app", "Local startup history unavailable.";
    SettingsChanged, Debug, "app", "Playback or display setting changed.";
    SettingsUnavailable, Warn, "app", "Settings unavailable. Using session defaults.";
    SettingsFailed, Error, "app", "Could not save settings.";
    ActionFailed, Error, "app", "Action failed.";
    Terminated, Error, "app", "The player could not continue.";
    RendererReady, Info, "graphics", "Renderer initialized.";
    Fallback, Warn, "graphics", "Using the compatibility renderer.";
    SyncFallback, Warn, "graphics", "Requested presentation mode unavailable. Using a supported mode.";
    DeviceLost, Error, "graphics", "Graphics device lost.";
    PresentationFailed, Error, "graphics", "Could not present a frame. Rebuilding the renderer.";
    Loaded, Info, "player", "Preview loaded.";
    LoadFailed, Error, "player", "Could not open preview.";
    Layout, Info, "player", "Switched view.";
    Approximation, Warn, "player", "Using an approximate mapping.";
    Play, Debug, "player", "Playback started.";
    Pause, Debug, "player", "Playback paused.";
    Seek, Trace, "player", "Position changed.";
    Loop, Debug, "player", "Loop changed.";
    Speed, Debug, "player", "Playback speed changed.";
    MediaSkipped, Warn, "media", "Media unavailable. Continuing preview.";
    MusicRecovered, Warn, "media", "Loaded a temporary PCM copy after a music decoding problem.";
    MusicShort, Warn, "media", "Kept the original music. Audio may be missing at the end.";
    MusicSeekCopy, Info, "media", "Opened a local PCM copy for variable bitrate MP3 seeking.";
    MusicSeekFallback, Warn, "media", "Kept the original MP3. Playback may be offset after seeking.";
    VideoRateLimited, Warn, "media", "Video rate correction unavailable. Using position changes to synchronize.";
    OutputLost, Warn, "media", "Audio output unavailable.";
    Calibrated, Info, "media", "Visual offset applied.";
    LibraryReady, Info, "library", "Local library opened.";
    LibraryUnavailable, Warn, "library", "Local library unavailable.";
    LibraryUpdated, Debug, "library", "Local index updated.";
    StorageFailed, Error, "library", "Could not save local changes.";
    BackupReady, Info, "backup", "Backup created.";
    Inspected, Debug, "backup", "Backup inspected.";
    Restored, Info, "backup", "Restore completed.";
    BackupFailed, Error, "backup", "Backup operation failed.";
    ConversionStarted, Debug, "converter", "Conversion started.";
    Converted, Info, "converter", "Conversion completed.";
    ConversionFailed, Error, "converter", "Conversion failed.";
    Readback, Trace, "converter", "Reopened the converted result.";
}

/// The complete stored log representation. No paths, account data, user text or arbitrary metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// UTC milliseconds since the Unix epoch.
    pub at: i64,
    /// A recognized event.
    pub event: Event,
}

impl Record {
    /// Expand a stored event for a diagnostic report or the viewer.
    pub fn entry(self) -> Entry {
        let (level, module, message) = self.event.description();
        Entry {
            at: self.at,
            level,
            module: module.to_owned(),
            message: message.to_owned(),
        }
    }
}
