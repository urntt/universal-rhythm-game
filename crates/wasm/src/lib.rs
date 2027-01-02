//! Chart processing for web pages: the WebAssembly library of Universal Rhythm Game.
//!
//! Built for `wasm32-unknown-unknown`, the crate exports a `Chart` class and two functions to JavaScript through
//! `wasm-bindgen`; see `docs/architecture/wasm.md` for the JavaScript API. Everything works on bytes and JSON
//! strings in memory, with no file system or network access.
//!
//! On other targets the same features are available as the plain Rust API below, which the JavaScript layer wraps
//! and the tests use.
//!
//! ```
//! use urg_wasm::{Chart, Format};
//! use urg_converter::{Options, Target};
//!
//! let simai = b"&title=Demo\n&inote_5=(120){4}1,2,3,4,E\n";
//! let chart = Chart::read(simai, None)?;
//! assert_eq!(chart.format(), Format::Simai);
//!
//! let (lines, report) = chart.convert(Target::Lines, &Options::default())?;
//! assert_eq!(report.summary.source_objects, 4);
//! let (rpe, diagnostics) = lines.export(Format::Rpe, None)?;
//! assert!(diagnostics.is_empty());
//! assert_eq!(urg_wasm::detect(&rpe), Some(Format::Rpe));
//! # Ok::<(), urg_wasm::ApiError>(())
//! ```

#[cfg(all(target_arch = "wasm32", feature = "bindings"))]
mod bindings;
pub mod embed;
pub mod timing;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::sync::Arc;

use thiserror::Error;
use urg_converter::{ConversionError, Options, Report, Target};
use urg_core::{Diagnostic, Location};
use urg_editor::{ChartInfo, Edit, EditError, Project};
use urg_format_ma2::Ma2;
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::package::{self, ArchiveFiles, PackageError, UnpackLimits};
use urg_urc::source::SourcePolicy;
use urg_urc::validate::check_relative_path;
use urg_urc::{ChartFormat, Document, ExportOptions, FormatError, ObjectId, Resource, SourceMap};

/// The limits for archives read here. A WebAssembly module has at most 4 GiB of memory, and browsers often give it
/// less, while the archive itself and the resource files read from it are held there too. A package that expands
/// past these limits is refused with an error instead of stopping the module when memory runs out.
pub const LIMITS: UnpackLimits = UnpackLimits {
    max_entries: 10_000,
    max_entry_size: 512 << 20,
    max_total_size: 1 << 30,
};

// The archive and the files read from it, both at most `max_total_size`, must fit in 4 GiB with room to spare.
const _: () = assert!(LIMITS.max_entry_size <= LIMITS.max_total_size && 2 * LIMITS.max_total_size < 4 << 30);

/// A chart format the library reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// URC: `urc.json` text or a `.urc` archive.
    Urc,
    /// Simai: the text of `maidata.txt`.
    Simai,
    /// maimai MA2: the text of a `.ma2` file.
    Ma2,
    /// Re:PhiEdit JSON.
    Rpe,
    /// PhiEdit text.
    Pec,
    /// Official Phigros JSON.
    Pgr,
    /// Phira binary chart.
    Pbc,
    /// Phira package: a `.pez` archive.
    Pez,
    /// AstroDX package: an `.adx` archive.
    Adx,
}

impl Format {
    /// The name used in the JavaScript API and in the CLI: `urc`, `simai`, `ma2`, `rpe`, `pec`, `pgr`, `pbc`, `pez`
    /// or `adx`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Urc => "urc",
            Self::Simai => "simai",
            Self::Ma2 => "ma2",
            Self::Rpe => "rpe",
            Self::Pec => "pec",
            Self::Pgr => "pgr",
            Self::Pbc => "pbc",
            Self::Pez => "pez",
            Self::Adx => "adx",
        }
    }

    /// Reads a format name.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownFormat`] for any other name.
    pub fn parse(name: &str) -> Result<Self, ApiError> {
        match name {
            "urc" => Ok(Self::Urc),
            "simai" => Ok(Self::Simai),
            "ma2" => Ok(Self::Ma2),
            "rpe" => Ok(Self::Rpe),
            "pec" => Ok(Self::Pec),
            "pgr" => Ok(Self::Pgr),
            "pbc" => Ok(Self::Pbc),
            "pez" => Ok(Self::Pez),
            "adx" => Ok(Self::Adx),
            other => Err(ApiError::UnknownFormat(other.to_owned())),
        }
    }

    fn adapter(self) -> Option<&'static dyn ChartFormat> {
        match self {
            Self::Urc | Self::Pez | Self::Adx => None,
            Self::Simai => Some(&Simai),
            Self::Ma2 => Some(&Ma2),
            Self::Rpe => Some(&Rpe),
            Self::Pec => Some(&Pec),
            Self::Pgr => Some(&Pgr),
            Self::Pbc => Some(&Pbc),
        }
    }
}

/// Reads a playfield name: `ring` or `lines`.
///
/// # Errors
///
/// Returns [`ApiError::UnknownTarget`] for any other name.
pub fn parse_target(name: &str) -> Result<Target, ApiError> {
    match name {
        "ring" => Ok(Target::Ring),
        "lines" => Ok(Target::Lines),
        other => Err(ApiError::UnknownTarget(other.to_owned())),
    }
}

/// Why a request failed.
#[derive(Debug, Error)]
pub enum ApiError {
    /// The format name is not `urc`, `simai`, `ma2`, `rpe`, `pec`, `pgr`, `pbc`, `pez` or `adx`.
    #[error("unknown format `{0}`; use urc, simai, ma2, rpe, pec, pgr, pbc, pez or adx")]
    UnknownFormat(String),
    /// A file was given for a path no resource of the chart uses.
    #[error("no resource uses `{0}`; a chart without resources takes track.*, bg.* and pv.* files")]
    UnusedFile(String),
    /// Original data was given for a format that is not a package.
    #[error("only pez and adx packages can carry the original chart, not {0}")]
    SourceOutsidePackage(&'static str),
    /// A file path is absolute, leaves its folder or is otherwise unsafe.
    #[error("unsafe file path `{0}`")]
    UnsafePath(String),
    /// A level was asked for in something that is not an AstroDX package.
    #[error("a level can only be picked in an AstroDX package, not in {0}")]
    LevelOutsidePackage(&'static str),
    /// The playfield name is not `ring` or `lines`.
    #[error("unknown playfield `{0}`; use ring or lines")]
    UnknownTarget(String),
    /// The bytes look like no supported format.
    #[error("cannot tell the chart format; pass it explicitly")]
    UndetectedFormat,
    /// The conversion options are not valid JSON options.
    #[error("invalid conversion options: {0}")]
    Options(serde_json::Error),
    /// The edits are not valid JSON edits.
    #[error("invalid edits: {0}")]
    Edits(serde_json::Error),
    /// An edit could not be applied; the chart is left as it was.
    #[error(transparent)]
    Edit(#[from] EditError),
    /// A Simai or RPE chart could not be read or written.
    #[error(transparent)]
    Format(#[from] FormatError),
    /// A URC document could not be read or written.
    #[error(transparent)]
    Package(#[from] PackageError),
    /// The conversion stopped.
    #[error(transparent)]
    Conversion(#[from] ConversionError),
    /// A result could not be turned into JSON.
    #[error("cannot write JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// A saved selection, a click or library cards are not JSON as `LibrarySelection` takes them (D175).
    #[error("invalid library selection: {0}")]
    Selection(serde_json::Error),
    /// Library view settings, a viewport, sizes or a saved place are not JSON as `libraryWindow` and
    /// `restoreLibraryPlace` take them (D173).
    #[error("invalid library view: {0}")]
    Browse(serde_json::Error),
    /// A selection or a clip is not JSON as `Chart.copy` and `Chart.paste` take them (D172).
    #[error("invalid selection or clip: {0}")]
    ClipJson(serde_json::Error),
    /// A paste offset is not a beat such as `"-3/2"` (D172).
    #[error("invalid paste offset: {0}")]
    Offset(urg_core::RationalError),
    /// Copying or pasting notes and lines failed (D172).
    #[error(transparent)]
    Clip(#[from] urg_editor::clipboard::ClipError),
    /// A chart could not be copied or imported (D265).
    #[error(transparent)]
    ChartImport(#[from] urg_editor::import::ImportError),
    /// A move offset is not a beat such as `"-1/4"` (D252).
    #[error("invalid move offset: {0}")]
    MoveOffset(urg_core::RationalError),
    /// A stretch anchor or factor is not a beat such as `"1/2"` (D256).
    #[error("invalid stretch anchor or factor: {0}")]
    Stretch(urg_core::RationalError),
    /// Moving or snapping the selection failed (D252).
    #[error(transparent)]
    Nudge(#[from] urg_editor::nudge::NudgeError),
    /// What to do with the followers of deleted lines is not JSON as `urg_editor::delete::Followers` (D253).
    #[error("invalid followers choice: {0}")]
    FollowersJson(serde_json::Error),
    /// The selection cannot be deleted so (D253).
    #[error(transparent)]
    Delete(#[from] urg_editor::delete::DeleteError),
    /// A property change is not JSON as `urg_editor::properties::Change` (D255).
    #[error("invalid property change: {0}")]
    PropertiesJson(serde_json::Error),
    /// A relative change to line notes is not the JSON `adjustNotes` takes (D260).
    #[error("invalid note adjustment")]
    AdjustJson(#[source] serde_json::Error),
    /// A note length is not a beat such as `"1/2"` (D258).
    #[error("invalid note length: {0}")]
    Length(urg_core::RationalError),
    /// The selected notes cannot take the property change (D255).
    #[error(transparent)]
    Properties(#[from] urg_editor::properties::PropertyError),
    /// An area of the timeline is not JSON as `urg_editor::area::Area` (D254).
    #[error("invalid selection area: {0}")]
    AreaJson(serde_json::Error),
    /// A note filter is not JSON as `urg_editor::filter::Filter` reads it (D268).
    #[error("invalid note filter: {0}")]
    FilterJson(serde_json::Error),
    /// A selection to look within is not JSON as `urg_editor::clipboard::Selection` reads it (D268).
    #[error("invalid selection to look within: {0}")]
    WithinJson(serde_json::Error),
    /// The notes in an area cannot be listed (D254).
    #[error(transparent)]
    Area(#[from] urg_editor::area::AreaError),
    /// How to combine two selections is not `add`, `remove` or `toggle` (D254).
    #[error("unknown way to combine selections `{0}`: use add, remove or toggle")]
    Combine(String),
    /// A beat of an overlay stretch is not a beat such as `"3/2"` (D176).
    #[error("invalid overlay beat: {0}")]
    OverlayBeat(urg_core::RationalError),
    /// A bar or beat does not fit under the chart's time signatures (D240).
    #[error("the bar position does not fit: {0}")]
    Bar(urg_core::RationalError),
    /// A key is not 1 to 8 (D244).
    #[error(transparent)]
    Key(#[from] urg_urc::ring::InvalidKey),
    /// A stroke is not a JSON array of `[x, y]` points (D244).
    #[error("invalid stroke: {0}")]
    Stroke(serde_json::Error),
    /// Placing other difficulties' notes over a chart failed (D176).
    #[error(transparent)]
    Overlay(#[from] urg_editor::overlay::OverlayError),
    /// A saved undo history is not JSON as `Chart.saveHistory` writes it (D177).
    #[error("invalid saved history: {0}")]
    SavedHistoryJson(serde_json::Error),
    /// A saved undo history does not fit the chart (D177).
    #[error(transparent)]
    SavedHistory(#[from] urg_editor::HistoryError),
    /// A workbench view, a preview start or a preview is not JSON as `Chart.preview` and `Chart.leavePreview` take
    /// them (D180).
    #[error("invalid workbench view: {0}")]
    WorkbenchJson(serde_json::Error),
    /// A workbench view or a preview start cannot be used (D180).
    #[error(transparent)]
    Workbench(#[from] urg_editor::workbench::WorkbenchError),
    /// A comparison, a conflict, a choice or a batch is not JSON or a name as `importConflict` and `ImportBatch` take
    /// them (D181).
    #[error("invalid import conflict: {0}")]
    ImportJson(serde_json::Error),
    /// A choice that the duplicate import does not offer (D181).
    #[error(transparent)]
    Import(#[from] urg_library::imports::ImportError),
    /// A theme or a system brightness is not JSON or a name as `resolveTheme` takes them (D182).
    #[error("invalid theme: {0}")]
    Theme(serde_json::Error),
    /// Touch samples or a touch calibration are not JSON as `fitTouch` and `correctTouch` take them (D183).
    #[error("invalid touch calibration: {0}")]
    Touch(serde_json::Error),
    /// Self-check samples are not JSON as `syncCheck` takes them (D186).
    #[error("invalid self-check samples: {0}")]
    SyncCheck(serde_json::Error),
    /// A share link is not JSON as `shareAddress` takes it (D191).
    #[error("invalid share link: {0}")]
    ShareJson(serde_json::Error),
    /// A share link could not be written or read (D191).
    #[error(transparent)]
    Share(#[from] urg_protocol::share::ShareError),
    /// A presentation template or its values are not JSON as `instantiateTemplate` takes them (D196).
    #[error("invalid template: {0}")]
    TemplateJson(serde_json::Error),
    /// A presentation template cannot be filled in (D196).
    #[error(transparent)]
    Template(#[from] urg_editor::templates::TemplateError),
    /// A key-sound rule, note or outcome is not JSON as `planKeySound` takes it (D197).
    #[error("invalid key sound: {0}")]
    KeySound(serde_json::Error),
    /// Sync settings, a network kind or a category cannot be read (D195).
    #[error("invalid sync settings: {0}")]
    CloudSync(serde_json::Error),
    /// A chart's access or a visibility level cannot be read (D194).
    #[error("invalid chart access: {0}")]
    Access(serde_json::Error),
    /// A server directory is not JSON as `checkServers` takes it (D193).
    #[error("invalid server directory: {0}")]
    Servers(serde_json::Error),
    /// A Phira resource pack cannot be read (D192).
    #[error(transparent)]
    PhiraPack(#[from] urg_resources::phira::PackError),
    /// A `.urt` template package cannot be read (D214).
    #[error(transparent)]
    TemplatePackage(#[from] urg_editor::urt::UrtError),
    /// A `.urs` resource pack cannot be read (D208).
    #[error(transparent)]
    ResourcePack(#[from] urg_resources::urs::PackError),
    /// A skin editing session, a pack, a step or a placement is not JSON as `skinEditorStep` and `dropWidget` take
    /// them (D209).
    #[error("invalid skin edit: {0}")]
    SkinEdit(serde_json::Error),
    /// A judgment update mode is not JSON as `nextJudgeUpdate` takes it (D217).
    #[error("invalid judgment update mode: {0}")]
    UpdateMode(serde_json::Error),
    /// A mix is not JSON as `mixVoices` and `checkMix` take it (D216).
    #[error("invalid mix: {0}")]
    Mix(serde_json::Error),
    /// Lyrics are not JSON as `lyricsAt` takes them (D211).
    #[error("invalid lyrics: {0}")]
    Lyrics(serde_json::Error),
    /// A `.urs` pack description is not JSON as `hudLayout` takes it (D208).
    #[error("invalid resource pack description: {0}")]
    ResourcePackJson(serde_json::Error),
    /// The file list of a Phira resource pack is not a JSON array of names (D192).
    #[error("invalid pack file list: {0}")]
    PackFiles(serde_json::Error),
    /// A judgment preset cannot be read as `readJudgePreset` takes it (D184).
    #[error("invalid judgment preset: {0}")]
    Preset(#[from] urg_gameplay::presets::PresetError),
    /// A use to check rights for is not JSON as `Chart.checkRights` takes it (D179).
    #[error("invalid use: {0}")]
    RightsUse(serde_json::Error),
    /// A beat to snap is not a beat such as `"3/2"` (D178).
    #[error("invalid beat to snap: {0}")]
    SnapBeat(urg_core::RationalError),
    /// A drag is not JSON as `dragBeat` takes it (D178).
    #[error("invalid drag: {0}")]
    SnapDrag(serde_json::Error),
    /// Snapping a beat to the grid failed (D178).
    #[error(transparent)]
    Snap(#[from] urg_editor::snap::SnapError),
    /// No chart of the document has the ID asked for, or the document has no charts.
    #[error("no chart has the ID `{0}`")]
    UnknownChart(String),
    /// The step unit is not `seconds`, `beats`, `measures` or `frames`.
    #[error("unknown unit `{0}`; use seconds, beats, measures or frames")]
    UnknownUnit(String),
    /// A playback setting was refused.
    #[error(transparent)]
    Playback(#[from] urg_playback::PlaybackError),
    /// A judge setting or input was refused.
    #[error(transparent)]
    Judge(#[from] urg_gameplay::JudgeError),
    /// The inputs are not a JSON array of replay inputs.
    #[error("invalid inputs: {0}")]
    Inputs(serde_json::Error),
    /// The name of a tier is not `critical`, `perfect`, `great`, `good`, `bad` or `miss`.
    #[error("unknown tier `{0}`; use critical, perfect, great, good, bad or miss")]
    UnknownTier(String),
    /// The challenge conditions are not a JSON array of conditions.
    #[error("invalid challenge conditions: {0}")]
    Conditions(serde_json::Error),
    /// The name of a veil is not `hidden`, `sudden`, `fade_out` or `fade_in`.
    #[error("unknown veil `{0}`; use hidden, sudden, fade_out or fade_in")]
    UnknownVeil(String),
    /// The pace is not JSON for one.
    #[error("invalid pace: {0}")]
    PaceJson(serde_json::Error),
    /// The pace was refused.
    #[error(transparent)]
    Pace(#[from] urg_gameplay::practice::PaceError),
    /// The goals are not a JSON array of goals.
    #[error("invalid goals: {0}")]
    Goals(serde_json::Error),
    /// A judge refused an input of a replay.
    #[error(transparent)]
    Replay(#[from] urg_gameplay::replay::ReplayError),
    /// The transform or note change is not valid JSON for one.
    #[error("invalid transform: {0}")]
    TransformJson(serde_json::Error),
    /// The chart cannot take the transform; it is left as it was.
    #[error(transparent)]
    Transform(#[from] urg_converter::transform::TransformError),
    /// The selection cannot be mirrored or turned so (D250).
    #[error(transparent)]
    Flip(#[from] urg_editor::flip::FlipError),
    /// The check points are not a JSON array of note IDs.
    #[error("invalid check points: {0}")]
    CheckPoints(serde_json::Error),
    /// The play history, a run or a history filter is not JSON as `History` takes it.
    #[error("invalid play history: {0}")]
    History(serde_json::Error),
    /// Results settings are not JSON as `History.planResults` takes them (D163).
    #[error("invalid results settings: {0}")]
    Results(serde_json::Error),
    /// A score backup from another player cannot be read (D169).
    #[error(transparent)]
    Migrate(#[from] urg_gameplay::migrate::MigrateError),
    /// Chart matches for a migration are not a JSON object of strings (D169).
    #[error("invalid chart matches: {0}")]
    Matches(serde_json::Error),
    /// The mods are not a JSON array of mods.
    #[error("invalid mods: {0}")]
    Mods(serde_json::Error),
    /// A mod's settings were refused.
    #[error(transparent)]
    ModSettings(#[from] urg_gameplay::mods::ModError),
    /// The key bindings are not a JSON array of bindings or the name of a preset.
    #[error("invalid key bindings: {0}")]
    KeyBindings(String),
    /// The data files, categories or backup manifests are not JSON as `planBackup` and `planRestore` take them.
    #[error("invalid backup data: {0}")]
    BackupData(serde_json::Error),
    /// The backups cannot be planned or restored, such as a chain with a gap.
    #[error(transparent)]
    Backup(#[from] urg_storage::backup::BackupError),
    /// Log entries, a log filter, the names to hide, log files, a retention policy or a report are not JSON as
    /// `filterLog`, `redactLog`, `planLogCleanup`, `previewReport` and `reportText` take them.
    #[error("invalid log data: {0}")]
    Log(serde_json::Error),
    /// The device's capabilities or the player's choices are not JSON as `planFallbacks` takes them.
    #[error("invalid fallback data: {0}")]
    Fallback(serde_json::Error),
    /// A statistics consent or sample is not JSON as `answerStatisticsPrompt`, `statisticsAllowed` and
    /// `checkStatistics` take them.
    #[error("invalid statistics data: {0}")]
    StatisticsData(serde_json::Error),
    /// A statistics sample holds something statistics may not hold.
    #[error(transparent)]
    Statistics(#[from] urg_logging::statistics::Rejected),
    /// A feedback draft, category or visibility is not as `newFeedbackDraft`, `checkFeedback`,
    /// `setFeedbackAttachmentVisibility` and `publicFeedback` take them.
    #[error("invalid feedback draft: {0}")]
    FeedbackData(serde_json::Error),
    /// Skin components, a preset, packs, a priority or preset assignments are not JSON as `resolveSkin` and
    /// `skinPresetFor` take them.
    #[error("invalid skin data: {0}")]
    Skin(serde_json::Error),
    /// Default directories, directory settings or layouts are not JSON as `directoryLayout` and `directoryMoves`
    /// take them.
    #[error("invalid directory data: {0}")]
    DirectoryData(serde_json::Error),
    /// The chosen directories cannot be used.
    #[error(transparent)]
    Directories(#[from] urg_storage::dirs::Problem),
    /// A sound, a use, loading limits, a speed, output settings or a device profile are not as `audioLoading`,
    /// `audioChunks`, `audioProcessing`, `audioCacheKey`, `selectAudioOutput` and `checkAudioProfile` take them.
    #[error("invalid audio data: {0}")]
    Audio(serde_json::Error),
    /// A list of audio effects is not JSON as `AudioEffects` takes it (D222).
    #[error("the effects are not a list of filters, echoes and reverbs: {0}")]
    Effects(serde_json::Error),
    /// An audio effect setting is out of range (D222).
    #[error(transparent)]
    Effect(#[from] urg_audio::effects::Invalid),
    /// A list of sound cues or moments is not JSON as `audioCues` takes it (D225).
    #[error("the cues or moments are not JSON as audioCues reads them: {0}")]
    Cues(serde_json::Error),
    /// A sound cue is out of range, or too many sounds would play (D225).
    #[error(transparent)]
    Schedule(#[from] urg_audio::cues::ScheduleError),
    /// A beat to pose judgment lines at is not a finite number (D228).
    #[error("invalid beat to pose the lines at: {0}")]
    PoseBeat(urg_core::RationalError),
    /// A keyframe edit or the animation it names is not JSON as `urg_editor::keyframes` reads it (D247).
    #[error("invalid keyframe edit: {0}")]
    KeyframeJson(serde_json::Error),
    /// A keyframe edit cannot be made (D247).
    #[error(transparent)]
    Keyframe(#[from] urg_editor::keyframes::KeyframeError),
    /// A line cannot be given that parent (D248).
    #[error(transparent)]
    Reparent(#[from] urg_editor::reparent::ReparentError),
    /// A chart has no judgment line at this index (D245).
    #[error("the chart has no judgment line {0}")]
    UnknownLine(usize),
    /// A song time to draw a frame at is not a finite number (D296).
    #[error("invalid time to draw a frame at: {0}")]
    FrameTime(f64),
    /// What has happened to the notes is not a JSON object of note IDs and `holding`, `hit` or `missed` (D296).
    #[error("the notes played are not an object of note IDs and holding, hit or missed: {0}")]
    NotesPlayed(serde_json::Error),
    /// A rate to show hit effects at is not a finite number above zero (D317).
    #[error("invalid rate to show hit effects at: {0}")]
    EffectRate(f64),
    /// The hits to show effects of are not a JSON array of `{id, is_perfect, from, to}` (D317).
    #[error("the hits are not an array of id, is_perfect, from and to: {0}")]
    Hits(serde_json::Error),
    /// The size of a picture is not a finite number above zero (D320).
    #[error("invalid picture size: {0}")]
    PictureSize(f64),
    /// How far the player has passed along slide paths is not a JSON array of `{id, track, passed}` (D310).
    #[error("the slide paths passed are not an array of id, track and passed: {0}")]
    PathsPassed(serde_json::Error),
    /// The player's settings for drawing a ring chart are not JSON as `chart.ringScene()` reads them (D298).
    #[error(
        "invalid ring drawing settings: {0}; use tap_speed, touch_speed, appear_rate, slide_fade_in_offset and \
         is_star_rotation"
    )]
    RingSettings(serde_json::Error),
    /// A ring drawing setting is out of range (D343): the speeds and the fade-in offset must be finite, and the
    /// touch speed and the appear rate above zero.
    #[error(
        "ring drawing settings out of range: touch_speed and appear_rate must be above zero, and tap_speed and \
         slide_fade_in_offset finite numbers"
    )]
    RingSettingsRange,
    /// The state of play given to an expression is not JSON as expressions read it (D223).
    #[error("the inputs are not an object of b, combo, hit, miss, level, low, mid, high and onset: {0}")]
    PlayState(serde_json::Error),
    /// An audio device profile holds a value that cannot be used.
    #[error(transparent)]
    AudioProfile(#[from] urg_audio::devices::Invalid),
    /// A playback rate or pitch shift is out of range.
    #[error(transparent)]
    Speed(#[from] urg_audio::speed::Invalid),
    /// A video clip or sync thresholds are not JSON as `videoFrameAt` and `videoAction` take them.
    #[error("invalid video data: {0}")]
    Video(serde_json::Error),
    /// A note palette or background color is not JSON as `checkNoteColors` takes it, or a palette name is unknown
    /// (D160).
    #[error("invalid note colors: {0}")]
    NoteColors(String),
    /// Language lists are not JSON arrays of strings (D162).
    #[error("invalid language list: {0}")]
    Languages(serde_json::Error),
    /// Accessibility settings are not JSON as `accessibility` takes them (D161).
    #[error("invalid accessibility settings: {0}")]
    Accessibility(serde_json::Error),
    /// Shortcuts are not a JSON array of shortcuts (D159).
    #[error("invalid shortcuts: {0}")]
    Shortcuts(serde_json::Error),
    /// Controls or a direction are not JSON as `focusStep` and `tabOrder` take them (D165).
    #[error("invalid focus controls: {0}")]
    Focus(serde_json::Error),
    /// The attributes of an embedded player are not a JSON object of strings (D158).
    #[error("invalid player attributes: {0}")]
    Embed(serde_json::Error),
    /// The installed plugins or a source's releases are not such JSON (D155, D156).
    #[error("invalid plugin list: {0}")]
    Plugin(serde_json::Error),
    /// The plugin API version for a plugin check is not a semantic version (D155).
    #[error("invalid plugin API version: {0}")]
    PluginApi(#[from] urg_plugin::VersionError),
    /// A plugin package cannot be read (D207).
    #[error(transparent)]
    PluginPackage(#[from] urg_plugin::package::PackageError),
    /// A feedback draft cannot be sent, or an attachment cannot be made public.
    #[error(transparent)]
    Feedback(#[from] urg_logging::feedback::Problem),
    /// Cache entries, limits, versions or categories are not JSON as `releaseCache`, `staleCache`, `cacheUsage` and
    /// `clearCache` take them.
    #[error("invalid cache data: {0}")]
    Cache(serde_json::Error),
    /// A library entry or an action is not JSON as `planRemoval` takes them (D167).
    #[error("invalid library removal: {0}")]
    Removal(serde_json::Error),
    /// A mapped note, its mapping result or a resolution is not JSON as `syncNote` and `resolveNote` take them (D170).
    #[error("invalid synced note: {0}")]
    Sync(serde_json::Error),
    /// A library search or a server's capabilities are not JSON as `catalogQueryString` and `catalogSupport` take
    /// them (D200).
    #[error("invalid library search: {0}")]
    CatalogJson(serde_json::Error),
    /// A library search cannot be sent or read back (D200).
    #[error(transparent)]
    Catalog(#[from] urg_protocol::catalog::QueryError),
    /// Skin parts, a playfield or conversion choices are not JSON as `convertSkin` takes them (D199).
    #[error("invalid skin conversion: {0}")]
    SkinConversion(serde_json::Error),
    /// A note template is not JSON as `checkNoteTemplate` takes it (D206).
    #[error("invalid note template: {0}")]
    NoteTemplate(serde_json::Error),
    /// A compound note or its stage results are not JSON as `compoundResult` takes them (D205).
    #[error("invalid compound note: {0}")]
    Compound(serde_json::Error),
    /// A compound note's settings do not fit its stages (D205).
    #[error(transparent)]
    CompoundNote(#[from] urg_gameplay::compound::CompoundError),
    /// An action, a dispute or a step is not JSON as `rightsHandling` and `stepDispute` take them (D203).
    #[error("invalid dispute data: {0}")]
    Dispute(serde_json::Error),
    /// A dispute step does not fit where the case stands (D203).
    #[error(transparent)]
    DisputeStep(#[from] urg_protocol::disputes::DisputeError),
    /// Packing choices are not JSON as `packPlanned` and `planBundle` take them (D201).
    #[error("invalid packing choices: {0}")]
    Bundle(serde_json::Error),
    /// A version, a channel or the releases are not what `checkUpdate` and `updateRollbacks` take (D198).
    #[error("invalid update data: {0}")]
    Update(serde_json::Error),
    /// The start page setting or what the host knows at start is not JSON as `startPage` takes them (D168).
    #[error("invalid start page: {0}")]
    Start(serde_json::Error),
    /// Autosave state, versions or a backup policy are not JSON as `autosaveDue`, `cleanupVersions`,
    /// `isRepeatVersion` and `recoveryVersion` take them.
    #[error("invalid version history: {0}")]
    Versions(serde_json::Error),
    /// A quality preset, quality settings, frame caps, a screen or a vertical sync choice are not as
    /// `qualityPreset`, `matchQualityPreset`, `frameCap` and `presentMode` take them.
    #[error("invalid graphics settings: {0}")]
    Graphics(serde_json::Error),
    /// A scene, a way of leaving, an interruption, a network purpose or their settings are not as
    /// `respondToLeaving`, `respondToInterruption` and `networkDecision` take them.
    #[error("invalid background data: {0}")]
    Background(serde_json::Error),
    /// A saved launch record or a safe-mode item is not as `LaunchRecord` takes it.
    #[error("invalid launch record: {0}")]
    Launches(serde_json::Error),
    /// A benchmark report is not JSON as `compareBenchmarks` takes it.
    #[error("invalid benchmark report: {0}")]
    Benchmark(serde_json::Error),
    /// The stress chart settings are not JSON as `Chart.stress` takes them.
    #[error("invalid stress settings: {0}")]
    StressData(serde_json::Error),
    /// The stress chart cannot be built from these settings.
    #[error(transparent)]
    Stress(#[from] urg_editor::stress::StressError),
    /// The saved files or the cleanup policy are not JSON as `planCleanup` takes them.
    #[error("invalid cleanup data: {0}")]
    Cleanup(serde_json::Error),
    /// The library cards, a query, the hits, chart identities or links are not JSON as `searchLibrary`, `pickCard`,
    /// `sharedScores`, `addChartLink` and `chartLinks` take them.
    #[error("invalid library data: {0}")]
    Library(serde_json::Error),
    /// The bookmarks are not a JSON array of `{"position", "label"}` objects.
    #[error("invalid bookmarks: {0}")]
    Bookmarks(serde_json::Error),
    /// The score plan is not JSON as `conversion.scorePlan()` returns it.
    #[error("invalid score plan: {0}")]
    ScorePlan(serde_json::Error),
    /// The note zones are not a JSON array of IDs and zones.
    #[error("invalid note zones: {0}")]
    NoteZones(serde_json::Error),
    /// The kinds to play for the player are not JSON as `urg_gameplay::falling::AutoKinds` reads them (D279).
    #[error("invalid kinds to play automatically: {0}")]
    AutoKinds(serde_json::Error),
    /// The chart has no judgment lines to judge in key mode; a ring chart has to be converted first.
    #[error("chart `{0}` has no judgment lines; convert it to judgment lines first")]
    NoLines(String),
    /// The chart has no ring to judge in the key mode that keeps the chart's keys.
    #[error("chart `{0}` has no ring notes; convert it to the ring first")]
    NoRing(String),
    /// The name of a button, Touch or Slide input scheme is not one of those listed.
    #[error("unknown {kind} scheme `{name}`; use {expected}")]
    UnknownScheme {
        /// `buttons`, `touch` or `slide`.
        kind: &'static str,
        /// The name that was given.
        name: String,
        /// The names that can be used.
        expected: &'static str,
    },
    /// The name of a judge mode is neither `modern` nor `classic`.
    #[error("unknown judge mode `{0}`; use modern or classic")]
    UnknownJudgeMode(String),
    /// The name of a strictness is not `normal`, `maji`, `gachi` or `gori`.
    #[error("unknown strictness `{0}`; use normal, maji, gachi or gori")]
    UnknownStrictness(String),
}

/// Detects the format from bytes alone. ZIP entries are checked in order for a root `urc.json`, a Phira
/// information file and AstroDX's `maidata.txt`. Other ZIP archives default to URC. For loose files the order is
/// URC JSON, Simai, MA2, RPE, official Phigros JSON, PEC and Phira's binary charts.
pub fn detect(bytes: &[u8]) -> Option<Format> {
    detect_named(bytes, None)
}

/// Like [`detect`], using a case-insensitive `.pez` suffix only for ZIP archives without a known marker.
/// The PEZ reader selects and validates the chart in a package with no information file.
pub fn detect_named(bytes: &[u8], name: Option<&str>) -> Option<Format> {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    let urc_json = start.trim_start().starts_with('{') && start.contains("\"format\"") && start.contains("\"urc\"");
    if bytes.starts_with(b"PK\x03\x04") {
        let names = ArchiveFiles::open(Cursor::new(bytes), LIMITS)
            .map(|files| files.names())
            .unwrap_or_default();
        Some(if names.iter().any(|name| name == package::DOCUMENT_FILE) {
            Format::Urc
        } else if urg_format_pez::is_package(&names) {
            Format::Pez
        } else if urg_format_adx::is_package(&names) {
            Format::Adx
        } else if name
            .and_then(|path| std::path::Path::new(path).extension())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pez"))
        {
            Format::Pez
        } else {
            Format::Urc
        })
    } else if urc_json {
        Some(Format::Urc)
    } else if Simai.detect(bytes) {
        Some(Format::Simai)
    } else if Ma2.detect(bytes) {
        Some(Format::Ma2)
    } else if Rpe.detect(bytes) {
        Some(Format::Rpe)
    } else if Pgr.detect(bytes) {
        Some(Format::Pgr)
    } else if Pec.detect(bytes) {
        Some(Format::Pec)
    } else if Pbc.detect(bytes) {
        Some(Format::Pbc)
    } else {
        None
    }
}

/// The rules a player picks for a ring judge besides the Touch and slide schemes, by the names the page uses. Each
/// one left out takes its default.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RingRules<'a> {
    /// The judge mode: `modern` (the default) or `classic`.
    pub mode: Option<&'a str>,
    /// The buttons scheme: `keys` (the default, each key plays the notes of its number) or `any` (the full-screen
    /// key mode).
    pub buttons: Option<&'a str>,
    /// The strictness: `normal` (the default), `maji`, `gachi` or `gori` (see [`urg_gameplay::ring::Strictness`]).
    pub strictness: Option<&'a str>,
    /// How many times as wide every window is (see [`urg_gameplay::ring::Rules::windows`]); 1 when `None`.
    pub windows: Option<f64>,
    /// Whether a slide path followed by area may skip one area (see
    /// [`urg_gameplay::ring::Rules::is_slide_skipping`], D313); on when `None`.
    pub is_slide_skipping: Option<bool>,
}

/// Media paths referenced by one difficulty, whether or not the document holds the bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct MediaPaths<'a> {
    /// The selected music track.
    pub music: Option<&'a str>,
    /// The selected cover art.
    pub illustration: Option<&'a str>,
    /// The selected background movie.
    pub video: Option<&'a str>,
}

/// A chart read into memory, with the problems found while reading it.
#[derive(Debug, Clone)]
pub struct Chart {
    /// The document and its undo history.
    project: Project,
    source_map: SourceMap,
    // Only a converted chart carries a policy for subsequent exports. Fresh reads start permissive.
    strategy: urg_converter::Strategy,
    format: Format,
    diagnostics: Vec<Diagnostic>,
    package: Option<Package>,
    /// Safe paths that a package declared but its reader left out of the document.
    omitted: Vec<Resource>,
    /// Resource files by path. Shared, so that converting a chart does not copy its audio and video.
    files: BTreeMap<String, Arc<[u8]>>,
}

/// Where a beat falls in its bar under a chart's time signatures (`urg_urc::meter::BarPosition`, D240).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct BarPlace {
    /// The bar, counted from 0 at beat 0; negative before it.
    pub bar: i64,
    /// Beats since the bar started.
    pub beat: urg_core::Rational,
    /// How many beats the bar lasts, shorter for a bar cut short by the next signature.
    pub length: urg_core::Rational,
}

/// The transforms that [`Chart::randomize`] picked and applied, in order.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Randomized {
    /// The mirror and rotation, in the order applied.
    pub transforms: Vec<urg_converter::transform::Transform>,
    /// Ring notes kept as source text, which did not move.
    pub raw_notes: usize,
}

/// The undo and redo history of a chart, as [`Chart::history`] gives it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct History {
    /// The labels of the steps that can be undone, oldest first.
    pub undo: Vec<String>,
    /// The labels of the steps that can be redone, the next one first.
    pub redo: Vec<String>,
}

/// Where in a package the chart was read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// The folder that holds the chart, such as `Song/`, or empty for the top level. Resource paths are relative
    /// to it.
    pub root: String,
    /// For an AstroDX package, every level folder in it, in the same form.
    pub levels: Vec<String>,
}

/// Recover the ADX folder selector after a chart read fails. Keep the original read error visible.
///
/// This only inspects the package directory. Returns `None` when the requested reader is not ADX,
/// the archive fails validation, or there is no other level to try. As with [`Chart::read_level`],
/// an empty string selects the top level and omitting the level selects the first folder.
pub fn retry_levels(bytes: &[u8], name: &str, format: Option<Format>, level: Option<&str>) -> Option<Package> {
    if !bytes.starts_with(b"PK") || format.or_else(|| detect_named(bytes, Some(name))) != Some(Format::Adx) {
        return None;
    }
    let files = ArchiveFiles::open(Cursor::new(bytes), LIMITS).ok()?;
    let levels = urg_format_adx::levels(&files.names());
    if levels.len() < 2 {
        return None;
    }
    let root = match level {
        None => &levels[0],
        Some(level) => levels
            .iter()
            .find(|root| root.as_str() == level || root.strip_suffix('/') == Some(level))?,
    };
    Some(Package {
        root: root.clone(),
        levels,
    })
}

impl Chart {
    /// Reads a chart. Without `format`, the format is detected.
    ///
    /// Simai and RPE charts are read as far as possible: unreadable parts become [`Chart::diagnostics`] rather than
    /// errors.
    ///
    /// # Errors
    ///
    /// Returns an error when the format cannot be detected or the bytes cannot be read at all.
    pub fn read(bytes: &[u8], format: Option<Format>) -> Result<Self, ApiError> {
        Self::read_level(bytes, format, None)
    }

    /// Reads a chart like [`Chart::read`]. In an AstroDX package, `level` picks the level folder, such as `Song` or
    /// `Song/`, with an empty name for the top level; without it the first level is read.
    ///
    /// The resource files a package or `.urc` archive holds for the chart are read with it, so that
    /// [`Chart::export`] and [`Chart::pack`] can write them again; the document names them by paths relative to
    /// [`Package::root`]. A resource the archive does not hold gives the warning `wasm.missing_resource`.
    /// An entry that fails to read gives `wasm.unreadable_resource` without discarding the other files.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::read`], and [`ApiError::LevelOutsidePackage`] when `level` is given for any
    /// other format.
    pub fn read_level(bytes: &[u8], format: Option<Format>, level: Option<&str>) -> Result<Self, ApiError> {
        Self::read_file(bytes, None, format, level, SourcePolicy::Restore, true)
    }

    /// Reads the chart as written for a player, skipping any stored original in a PEZ or ADX package.
    ///
    /// Set `include_media` to `false` to preview an export without decompressing or retaining a second copy of the
    /// media in memory. This still checks the archive directory, paths and size limits. It does not check the
    /// contents or availability of the media. Use `true` when editing, repacking or verifying resources.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::read_level`].
    pub fn read_as_written(
        bytes: &[u8],
        format: Option<Format>,
        level: Option<&str>,
        include_media: bool,
    ) -> Result<Self, ApiError> {
        Self::read_file(bytes, None, format, level, SourcePolicy::AsWritten, include_media)
    }

    /// Reads a selected file using an explicit format or [`detect_named`] when none is given.
    /// The name is a hint only. The host supplies all bytes. See [`Chart::read_as_written`] for media handling.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::read_level`].
    pub fn read_file(
        bytes: &[u8],
        name: Option<&str>,
        format: Option<Format>,
        level: Option<&str>,
        policy: SourcePolicy,
        include_media: bool,
    ) -> Result<Self, ApiError> {
        let format = format
            .or_else(|| detect_named(bytes, name))
            .ok_or(ApiError::UndetectedFormat)?;
        if level.is_some() && format != Format::Adx {
            return Err(ApiError::LevelOutsidePackage(format.name()));
        }
        if matches!(format, Format::Pez | Format::Adx) {
            let mut archive = ArchiveFiles::open(Cursor::new(bytes), LIMITS)?;
            let names = archive.names();
            let mut read = |name: &str| archive.read(name).ok();
            let (output, root, levels, omitted) = if format == Format::Pez {
                let (imported, omitted) = urg_format_pez::import_with_missing(&names, &mut read, policy)?;
                (imported.output, imported.root, Vec::new(), omitted)
            } else {
                let imported = urg_format_adx::import_with_policy(&names, &mut read, level, policy)?;
                (
                    imported.output,
                    imported.root,
                    urg_format_adx::levels(&names),
                    Vec::new(),
                )
            };
            let mut diagnostics = output.diagnostics;
            let files = if include_media {
                resource_files(&output.document, &root, &mut archive, &mut diagnostics)
            } else {
                BTreeMap::new()
            };
            return Ok(Self {
                project: Project::new(output.document),
                source_map: output.source_map,
                strategy: Default::default(),
                format,
                diagnostics,
                package: Some(Package { root, levels }),
                omitted,
                files,
            });
        }
        match format.adapter() {
            None if bytes.starts_with(b"PK\x03\x04") => {
                let parsed = package::read_archive_with_diagnostics(Cursor::new(bytes), LIMITS)?;
                let mut diagnostics = parsed.diagnostics;
                let files = if include_media {
                    let mut archive = ArchiveFiles::open(Cursor::new(bytes), LIMITS)?;
                    resource_files(&parsed.document, "", &mut archive, &mut diagnostics)
                } else {
                    BTreeMap::new()
                };
                Ok(Self {
                    diagnostics,
                    files,
                    ..Self::from_document(parsed.document)
                })
            }
            None => {
                let parsed = package::parse_document_with_diagnostics(bytes)?;
                Ok(Self {
                    diagnostics: parsed.diagnostics,
                    ..Self::from_document(parsed.document)
                })
            }
            Some(adapter) => {
                let output = adapter.import(bytes)?;
                Ok(Self {
                    project: Project::new(output.document),
                    source_map: output.source_map,
                    strategy: Default::default(),
                    format,
                    diagnostics: output.diagnostics,
                    package: None,
                    omitted: Vec::new(),
                    files: BTreeMap::new(),
                })
            }
        }
    }

    /// A stress-test chart (`urg_editor::stress`, D137) from `settings`, a JSON object with any of the fields of
    /// [`urg_editor::stress::Stress`].
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::StressData`] for JSON that is not such settings and [`ApiError::Stress`] for settings out
    /// of range.
    pub fn stress(settings: &str) -> Result<Self, ApiError> {
        let settings: urg_editor::stress::Stress = serde_json::from_str(settings).map_err(ApiError::StressData)?;
        Ok(Self::from_document(urg_editor::stress::stress(&settings)?))
    }

    /// Wraps a URC document.
    pub fn from_document(document: Document) -> Self {
        Self {
            project: Project::new(document),
            source_map: SourceMap::new(),
            strategy: Default::default(),
            format: Format::Urc,
            diagnostics: Vec::new(),
            package: None,
            omitted: Vec::new(),
            files: BTreeMap::new(),
        }
    }

    /// For a chart read from a package, where in the package it was.
    pub fn package(&self) -> Option<&Package> {
        self.package.as_ref()
    }

    /// Returns the chart as a URC document.
    pub fn document(&self) -> &Document {
        self.project.document()
    }

    /// Returns the format the chart was read from. A converted chart is URC.
    pub fn format(&self) -> Format {
        self.format
    }

    /// Returns the problems found while reading, located in the source text where the format allows.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Summarizes the chart as `urg info --json` does: metadata, resources, and the tempo, length and note counts
    /// of each chart. For an AstroDX package it also lists the levels, with `.` for the top level.
    pub fn info(&self) -> urg_urc::summary::DocumentInfo {
        let mut info = urg_urc::summary::document_info(self.document(), self.format.name());
        if let (Format::Adx, Some(package)) = (self.format, &self.package) {
            let name = |root: &str| {
                if root.is_empty() {
                    ".".to_owned()
                } else {
                    root.to_owned()
                }
            };
            info.package_levels = package.levels.iter().map(|root| name(root)).collect();
            info.package_level = Some(name(&package.root));
        }
        info
    }

    /// Checks the document's structure and returns every problem, located in the source text where possible.
    pub fn validate(&self) -> Vec<Diagnostic> {
        let mut diagnostics = urg_urc::validate(self.document());
        self.source_map.locate(&mut diagnostics);
        diagnostics
    }

    /// Lists what differs from this chart to `other`, ignoring object IDs, as [`urg_converter::diff::diff`] does.
    pub fn diff(&self, other: &Self) -> urg_converter::diff::Diff {
        urg_converter::diff::diff(self.document(), other.document())
    }

    /// Converts every chart to `target`. The report points back into the source text where possible.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Conversion`] when a strict conversion meets content it cannot carry over exactly.
    pub fn convert(&self, target: Target, options: &Options) -> Result<(Self, Report), ApiError> {
        self.convert_selected(target, options, None)
    }

    /// Converts only the given difficulty, or all of them for `None`. Other difficulties and resource files
    /// stay available for preview and source restoration, but do not contribute to the report or strict stops.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Conversion`] for an unknown ID or a failed conversion.
    pub fn convert_selected(
        &self,
        target: Target,
        options: &Options,
        chart: Option<String>,
    ) -> Result<(Self, Report), ApiError> {
        let mut document = self.document().clone();
        let mut report = urg_converter::convert_selected_in_place(
            &mut document,
            target,
            options,
            chart.as_ref().map(std::slice::from_ref),
        )
        .map_err(|error| error.with_source_map(&self.source_map))?;
        report.locate(&self.source_map);
        Ok((
            Self {
                files: self.files.clone(),
                strategy: options.strategy,
                ..Self::from_document(document)
            },
            report,
        ))
    }

    /// Applies `edits` as one undoable step called `label` and returns the IDs of the notes and lines they created,
    /// in order. See `urg_editor::Edit` for the edits. Everything else on the chart, such as [`Chart::export`],
    /// sees the edited document; [`Chart::diagnostics`] stay as they were when the chart was read.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Edit`] when an edit cannot be applied, leaving the chart and its history as they were.
    pub fn edit(&mut self, label: &str, edits: Vec<Edit>) -> Result<Vec<ObjectId>, ApiError> {
        Ok(self.project.apply(label, edits)?)
    }

    /// The Simai note text of the chart with the ID `chart`, or the first chart, as export writes it after
    /// `&inote_N=` (`urg_format_simai::text::chart_text`, D243), for a text view of the chart.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart and [`ApiError::Format`] for a chart without a ring
    /// playfield or with a time too far in to write.
    pub fn simai_text(&self, chart: Option<&str>) -> Result<urg_format_simai::text::ChartText, ApiError> {
        Ok(urg_format_simai::text::chart_text(self.chart(chart)?)?)
    }

    /// Applies the keyframe edit `action` (JSON as `urg_editor::keyframes::Action`) to the animation that `track`
    /// names (JSON as `urg_editor::keyframes::TrackRef`) in the chart with the ID `chart`, or the first chart, as one
    /// undoable step called `label` (D247).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`], [`ApiError::KeyframeJson`] for JSON that can't be read,
    /// [`ApiError::Keyframe`] when the edit cannot be made and [`ApiError::Edit`] when the line cannot be updated.
    pub fn edit_keyframe(
        &mut self,
        label: &str,
        track: &str,
        action: &str,
        chart: Option<&str>,
    ) -> Result<(), ApiError> {
        let track = serde_json::from_str(track).map_err(ApiError::KeyframeJson)?;
        let action = serde_json::from_str(action).map_err(ApiError::KeyframeJson)?;
        let chart = self.chart(chart)?;
        let line = urg_editor::keyframes::edit_line(chart, track, action)?;
        let edit = Edit::UpdateLine {
            chart: chart.id.clone(),
            line,
        };
        self.project.apply(label, [edit])?;
        Ok(())
    }

    /// Makes the judgment line with the ID `line` follow the line `parent`, or no line when `None`, in the chart with
    /// the ID `chart`, or the first chart, without moving it on screen at the beat `keep_at`, as one undoable step
    /// called `label` (`urg_editor::reparent`, D248).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`], [`ApiError::PoseBeat`] for a `keep_at` that is not a finite number,
    /// [`ApiError::Reparent`] for an unknown line or a parent that follows the line, and [`ApiError::Edit`] when the
    /// line cannot be updated.
    pub fn reparent_line(
        &mut self,
        label: &str,
        line: u64,
        parent: Option<u64>,
        keep_at: f64,
        chart: Option<&str>,
    ) -> Result<(), ApiError> {
        let keep_at = urg_core::Rational::from_f64_decimal(keep_at).map_err(ApiError::PoseBeat)?;
        let chart = self.chart(chart)?;
        let playfield = chart
            .lines
            .as_ref()
            .ok_or(urg_editor::reparent::ReparentError::LineNotFound(line))?;
        let moved = urg_editor::reparent::reparent(playfield, ObjectId(line), parent.map(ObjectId), keep_at)?;
        let edit = Edit::UpdateLine {
            chart: chart.id.clone(),
            line: moved,
        };
        self.project.apply(label, [edit])?;
        Ok(())
    }

    /// The keyframes of the animation that `track` names (JSON as `urg_editor::keyframes::TrackRef`), each with the
    /// value there, in order of beat (D247). See [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`], [`ApiError::KeyframeJson`] for JSON that can't be read and
    /// [`ApiError::Keyframe`] for a line or layer the chart does not have.
    pub fn keyframes(&self, track: &str, chart: Option<&str>) -> Result<Vec<KeyframeView>, ApiError> {
        let track: urg_editor::keyframes::TrackRef = serde_json::from_str(track).map_err(ApiError::KeyframeJson)?;
        let events = urg_editor::keyframes::track_events(self.chart(chart)?, track)?;
        Ok(urg_editor::keyframes::keyframes(events)
            .into_iter()
            .map(|beat| KeyframeView {
                beat,
                value: urg_editor::keyframes::value_at(events, beat),
            })
            .collect())
    }

    /// Reads `text` as the Simai note text of the chart with the ID `chart`, or the first chart, and puts it in
    /// place of the chart's notes, BPM, time signatures, comments and end mark as one undoable step called `label`
    /// (`urg_format_simai::text::apply_chart_text`, D243). Notes that the text left alone or edited in place keep
    /// their IDs. Returns the problems found in the text, located by line and column in it.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart and [`ApiError::Format`] for an invalid tempo or
    /// exhausted object IDs, leaving the chart and its history unchanged.
    pub fn edit_simai_text(
        &mut self,
        label: &str,
        text: &str,
        chart: Option<&str>,
    ) -> Result<Vec<Diagnostic>, ApiError> {
        let original = self.chart(chart)?;
        let last = self.project.last_object_id(&original.id);
        let edited = urg_format_simai::text::apply_chart_text_after(original, text, last)?;
        self.project
            .apply(label, [Edit::ReplaceChart(Box::new(edited.chart))])?;
        Ok(edited.diagnostics)
    }

    /// The notes of the chart with the ID `chart`, or the first chart, in `area` (`urg_editor::area`, D254).
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart and [`ApiError::Area`] for an area that ends before
    /// it starts, a line the chart does not have, or a note whose end does not fit.
    pub fn select_area(
        &self,
        chart: Option<&str>,
        area: &urg_editor::area::Area,
    ) -> Result<urg_editor::clipboard::Selection, ApiError> {
        Ok(urg_editor::area::select(self.chart(chart)?, area)?)
    }

    /// The notes of the chart with the ID `chart`, or the first chart, that `filter` takes, among those `within`
    /// selects when given (`urg_editor::filter`, D268).
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart.
    pub fn select_matching(
        &self,
        chart: Option<&str>,
        filter: &urg_editor::filter::Filter,
        within: Option<&urg_editor::clipboard::Selection>,
    ) -> Result<urg_editor::clipboard::Selection, ApiError> {
        Ok(urg_editor::filter::select(self.chart(chart)?, filter, within))
    }

    /// Copies the `selection` out of the chart with the ID `chart`, or the first chart (`urg_editor::clipboard`,
    /// D172).
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart and [`ApiError::Clip`] for a selected ID the chart
    /// does not have.
    pub fn copy(
        &self,
        chart: Option<&str>,
        selection: &urg_editor::clipboard::Selection,
    ) -> Result<urg_editor::clipboard::Clip, ApiError> {
        Ok(urg_editor::clipboard::copy(self.chart(chart)?, selection)?)
    }

    /// Pastes `clip` into the chart with the ID `chart`, or the first chart, with every beat moved by `offset` and
    /// line notes copied on their own put on `line`, as one undoable step called `label`, and returns the IDs of the
    /// notes and lines it created, in order (`urg_editor::clipboard`, D172).
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart, [`ApiError::Clip`] when the clip cannot be pasted
    /// so, and [`ApiError::Edit`] when an edit cannot be applied, leaving the chart as it was.
    pub fn paste(
        &mut self,
        label: &str,
        chart: Option<&str>,
        clip: &urg_editor::clipboard::Clip,
        line: Option<ObjectId>,
        offset: urg_core::Rational,
    ) -> Result<Vec<ObjectId>, ApiError> {
        let chart = self.chart(chart)?.id.clone();
        let edits = urg_editor::clipboard::paste(clip, &chart, line, offset)?;
        self.edit(label, edits)
    }

    /// Copies the chart `chart` of `source`, or of this document when `source` is `None`, into this document as
    /// one undoable step called `label` (`urg_editor::import`, D265), under the ID `id` or its own, numbered when
    /// taken, and returns the plan it applied. A copy within the document uses its resources. A chart from another
    /// document brings every file it uses, with the bytes `source` holds for them; a file it lacks is left for
    /// [`Self::missing_resources`] to report. The copied bytes stay when the step is undone, as files given with
    /// [`Self::set_file`] do.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::ChartImport`] for a chart the source lacks, an empty ID or a resource the source lacks,
    /// and [`ApiError::Edit`] for an edit that cannot be applied, leaving the document and its files as they were.
    pub fn import_chart(
        &mut self,
        label: &str,
        source: Option<&Self>,
        chart: &str,
        id: Option<&str>,
    ) -> Result<urg_editor::import::Import, ApiError> {
        let (document, files) = match source {
            Some(source) => (source.document(), urg_editor::import::Files::Separate),
            None => (self.document(), urg_editor::import::Files::Shared),
        };
        let plan = urg_editor::import::import(self.document(), document, chart, id, files)?;
        let bytes: Vec<(String, Arc<[u8]>)> = source
            .map(|source| {
                plan.files
                    .iter()
                    .filter_map(|copy| Some((copy.to.clone(), source.files.get(&copy.from)?.clone())))
                    .collect()
            })
            .unwrap_or_default();
        self.edit(label, plan.edits.clone())?;
        self.files.extend(bytes);
        Ok(plan)
    }

    /// A new document of the chart `chart` alone (`urg_editor::import::extract`, D266), with the song information,
    /// the resources the chart uses and the bytes this chart holds for its files, with a fresh history.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::ChartImport`] for an unknown chart or a resource the document lacks.
    pub fn extract_chart(&self, chart: &str) -> Result<Self, ApiError> {
        let (document, files) = urg_editor::import::extract(self.document(), chart)?;
        let mut extracted = Self::from_document(document);
        extracted.files = files
            .iter()
            .filter_map(|copy| Some((copy.to.clone(), self.files.get(&copy.from)?.clone())))
            .collect();
        Ok(extracted)
    }

    /// The notes of the charts `others` from beat `from` up to beat `to` of the chart with the ID `chart`, or the
    /// first chart, placed by the time they are heard (`urg_editor::overlay`, D176).
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart being edited and [`ApiError::Overlay`] for an unknown
    /// other chart or a stretch that does not fit in seconds.
    pub fn overlay(
        &self,
        chart: Option<&str>,
        others: &[&str],
        from: urg_core::Rational,
        to: urg_core::Rational,
    ) -> Result<Vec<urg_editor::overlay::Layer>, ApiError> {
        let chart = self.chart(chart)?.id.clone();
        Ok(urg_editor::overlay::overlay(self.document(), &chart, others, from, to)?)
    }

    /// Leaves a test playback or a test play started with [`urg_editor::workbench::View::preview`] and returns the
    /// view from before, keeping only the selected objects the document still has (`urg_editor::workbench`, D180).
    pub fn leave_preview(&self, preview: urg_editor::workbench::Preview) -> urg_editor::workbench::Restored {
        preview.leave(self.document())
    }

    /// Mirrors or rotates the chart with the ID `chart`, or the first chart, as one undoable step called `label`, and
    /// returns what the transform left as it was. Only notes and lines that change become edits.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart and [`ApiError::Transform`] for a transform the
    /// chart cannot take.
    pub fn transform(
        &mut self,
        label: &str,
        chart: Option<&str>,
        transform: urg_converter::transform::Transform,
    ) -> Result<urg_converter::transform::Applied, ApiError> {
        let source = self.chart(chart)?;
        let mut turned = source.clone();
        let applied = urg_converter::transform::apply(&mut turned, transform)?;
        self.apply_changed(label, &turned, applied)
    }

    /// Deletes the `selection` of the chart with the ID `chart`, or the first chart, as one undoable step called
    /// `label`, doing with lines that follow a deleted line what `followers` says (`urg_editor::delete`, D253). An
    /// empty selection adds no step.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart, [`ApiError::Delete`] for a selected ID the chart
    /// does not have or a followed line under `Followers::Refuse`, and [`ApiError::Edit`] when an edit cannot be
    /// applied, leaving the chart as it was.
    pub fn delete_selection(
        &mut self,
        label: &str,
        chart: Option<&str>,
        selection: &urg_editor::clipboard::Selection,
        followers: urg_editor::delete::Followers,
    ) -> Result<(), ApiError> {
        let edits = urg_editor::delete::delete(self.chart(chart)?, selection, followers)?;
        if !edits.is_empty() {
            self.edit(label, edits)?;
        }
        Ok(())
    }

    /// Moves the `selection` of the chart with the ID `chart`, or the first chart, by `offset` beats as one undoable
    /// step called `label` (`urg_editor::nudge::move_by`, D252). A zero offset adds no step.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart, [`ApiError::Nudge`] for a selected ID the chart does
    /// not have or a move before beat 0, and [`ApiError::Edit`] when an edit cannot be applied, leaving the chart as
    /// it was.
    pub fn move_selection(
        &mut self,
        label: &str,
        chart: Option<&str>,
        selection: &urg_editor::clipboard::Selection,
        offset: urg_core::Rational,
    ) -> Result<(), ApiError> {
        let edits = urg_editor::nudge::move_by(self.chart(chart)?, selection, offset)?;
        if !edits.is_empty() {
            self.edit(label, edits)?;
        }
        Ok(())
    }

    /// Stretches the time of the `selection` of the chart with the ID `chart`, or the first chart, by `factor` around
    /// the beat `anchor`, as one undoable step called `label` (`urg_editor::nudge::stretch`, D256). A factor of 1
    /// adds no step.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart, [`ApiError::Nudge`] for a factor of 0 or less, a
    /// selected ID the chart does not have or a stretch before beat 0, and [`ApiError::Edit`] when an edit cannot be
    /// applied, leaving the chart as it was.
    pub fn stretch_selection(
        &mut self,
        label: &str,
        chart: Option<&str>,
        selection: &urg_editor::clipboard::Selection,
        anchor: urg_core::Rational,
        factor: urg_core::Rational,
    ) -> Result<(), ApiError> {
        let edits = urg_editor::nudge::stretch(self.chart(chart)?, selection, anchor, factor)?;
        if !edits.is_empty() {
            self.edit(label, edits)?;
        }
        Ok(())
    }

    /// Snaps the selected notes of the chart with the ID `chart`, or the first chart, to a grid of `divisions` per
    /// beat counted from each bar, as one undoable step called `label`, and returns how many notes moved
    /// (`urg_editor::nudge::quantize`, D252). When none moves, no step is added.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart, [`ApiError::Snap`] for a grid out of range,
    /// [`ApiError::Nudge`] for a selected ID the chart does not have, and [`ApiError::Edit`] when an edit cannot be
    /// applied, leaving the chart as it was.
    pub fn quantize_selection(
        &mut self,
        label: &str,
        chart: Option<&str>,
        selection: &urg_editor::clipboard::Selection,
        divisions: u32,
    ) -> Result<usize, ApiError> {
        let grid = urg_editor::snap::Grid::new(divisions)?;
        let edits = urg_editor::nudge::quantize(self.chart(chart)?, selection, grid)?;
        let moved = edits.len();
        if moved > 0 {
            self.edit(label, edits)?;
        }
        Ok(moved)
    }

    /// Sets `what` on the selected notes of the chart with the ID `chart`, or the first chart, as one undoable step
    /// called `label`, and returns how many notes changed (`urg_editor::properties`, D255). When none changes, no
    /// step is added.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart, [`ApiError::Properties`] for a selected ID the chart
    /// does not have, a number out of range or a note without a length made a hold, and [`ApiError::Edit`] when an
    /// edit cannot be applied, leaving the chart as it was.
    pub fn change_properties(
        &mut self,
        label: &str,
        chart: Option<&str>,
        selection: &urg_editor::clipboard::Selection,
        what: &urg_editor::properties::Change,
    ) -> Result<usize, ApiError> {
        let edits = urg_editor::properties::change(self.chart(chart)?, selection, what)?;
        let changed = edits.len();
        if changed > 0 {
            self.edit(label, edits)?;
        }
        Ok(changed)
    }

    /// Changes the numbers of the selected line notes of the chart with the ID `chart`, or the first chart, relative to
    /// their own, as one undoable step called `label`, and returns how many notes changed
    /// (`urg_editor::properties::adjust`, D260). When none changes, no step is added.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart, [`ApiError::Properties`] for an amount out of range or
    /// a selected ID the chart does not have, and [`ApiError::Edit`] when an edit cannot be applied, leaving the
    /// chart as it was.
    pub fn adjust_notes(
        &mut self,
        label: &str,
        chart: Option<&str>,
        selection: &urg_editor::clipboard::Selection,
        how: &urg_editor::properties::Adjust,
    ) -> Result<usize, ApiError> {
        let edits = urg_editor::properties::adjust(self.chart(chart)?, selection, how)?;
        let changed = edits.len();
        if changed > 0 {
            self.edit(label, edits)?;
        }
        Ok(changed)
    }

    /// Gives the selected notes of the chart with the ID `chart`, or the first chart, a length of `beats`, turning them
    /// into holds or back, as one undoable step called `label`, and returns how many notes changed
    /// (`urg_editor::properties::set_length`, D258). When none changes, no step is added.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart, [`ApiError::Properties`] for a negative length, a
    /// selected ID the chart does not have or an end that does not fit, and [`ApiError::Edit`] when an edit cannot be
    /// applied, leaving the chart as it was.
    pub fn set_length(
        &mut self,
        label: &str,
        chart: Option<&str>,
        selection: &urg_editor::clipboard::Selection,
        beats: urg_core::Rational,
    ) -> Result<usize, ApiError> {
        let edits = urg_editor::properties::set_length(self.chart(chart)?, selection, beats)?;
        let changed = edits.len();
        if changed > 0 {
            self.edit(label, edits)?;
        }
        Ok(changed)
    }

    /// Mirrors or rotates the `selection` of the chart with the ID `chart`, or the first chart, as one undoable step
    /// called `label`, and returns the selected ring notes kept as source text, which stay where they are
    /// (`urg_editor::flip`, D250). A selected line takes the lines that follow it. A flip that changes nothing adds
    /// no step.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart, [`ApiError::Flip`] for a selected ID the chart does
    /// not have or a turn that lines cannot take, and [`ApiError::Edit`] when an edit cannot be applied, leaving the
    /// chart as it was.
    pub fn flip(
        &mut self,
        label: &str,
        chart: Option<&str>,
        selection: &urg_editor::clipboard::Selection,
        transform: urg_converter::transform::Transform,
    ) -> Result<Vec<ObjectId>, ApiError> {
        let flipped = urg_editor::flip::flip(self.chart(chart)?, selection, transform)?;
        if !flipped.edits.is_empty() {
            self.edit(label, flipped.edits)?;
        }
        Ok(flipped.raw_notes)
    }

    /// Mirrors or rotates the chart with the ID `chart`, or the first chart, in a way picked from `seed` by
    /// [`urg_converter::transform::random`], as one undoable step called `label`, and returns the transforms it
    /// picked.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart.
    pub fn randomize(&mut self, label: &str, chart: Option<&str>, seed: u64) -> Result<Randomized, ApiError> {
        let source = self.chart(chart)?;
        let transforms = urg_converter::transform::random(source, seed);
        let mut turned = source.clone();
        let mut applied = urg_converter::transform::Applied::default();
        for transform in &transforms {
            applied.raw_notes = urg_converter::transform::apply(&mut turned, *transform)?.raw_notes;
        }
        let applied = self.apply_changed(label, &turned, applied)?;
        Ok(Randomized {
            transforms,
            raw_notes: applied.raw_notes,
        })
    }

    /// Moves each ring note of the chart with the ID `chart`, or the first chart, on its own as S-Random picks
    /// from `seed` (`urg_converter::transform::shuffle`, D185), as one undoable step called `label`, and returns what
    /// it left as it was.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart.
    pub fn shuffle(
        &mut self,
        label: &str,
        chart: Option<&str>,
        seed: u64,
    ) -> Result<urg_converter::transform::Applied, ApiError> {
        let mut shuffled = self.chart(chart)?.clone();
        let applied = urg_converter::transform::shuffle(&mut shuffled, seed);
        self.apply_changed(label, &shuffled, applied)
    }

    /// Turns each phrase of the chart with the ID `chart`, or the first chart, its own way, picked from `seed`, so
    /// every pattern stays as playable as in the original (`urg_converter::transform::phrase_shuffle` with its default
    /// half-second rest, D271; a line chart's phrases are mirrored or not, D272), as one undoable step called
    /// `label`, and returns what it left as it was.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart.
    pub fn phrase_shuffle(
        &mut self,
        label: &str,
        chart: Option<&str>,
        seed: u64,
    ) -> Result<urg_converter::transform::Applied, ApiError> {
        let mut shuffled = self.chart(chart)?.clone();
        let applied =
            urg_converter::transform::phrase_shuffle(&mut shuffled, seed, urg_converter::transform::DEFAULT_PHRASE_GAP);
        self.apply_changed(label, &shuffled, applied)
    }

    /// Gives each note of the chart with the ID `chart`, or the first chart, a kind picked from `seed`
    /// (`urg_converter::transform::random_types`, D188), as one undoable step called `label`, and returns what it
    /// left as it was.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart.
    pub fn random_types(
        &mut self,
        label: &str,
        chart: Option<&str>,
        seed: u64,
    ) -> Result<urg_converter::transform::Applied, ApiError> {
        let mut typed = self.chart(chart)?.clone();
        let applied = urg_converter::transform::random_types(&mut typed, seed);
        self.apply_changed(label, &typed, applied)
    }

    /// Sways the judgment lines of the chart with the ID `chart`, or the first chart, about together, picked from
    /// `seed` (`urg_converter::transform::sway_lines`, D276), as one undoable step called `label`. A ring chart stays
    /// as it is.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart.
    pub fn line_sway(
        &mut self,
        label: &str,
        chart: Option<&str>,
        seed: u64,
    ) -> Result<urg_converter::transform::Applied, ApiError> {
        let mut swayed = self.chart(chart)?.clone();
        let applied = urg_converter::transform::sway_lines(&mut swayed, seed);
        self.apply_changed(label, &swayed, applied)
    }

    /// Changes the note speed of the chart with the ID `chart`, or the first chart, every bar by a factor picked
    /// from `seed` (`urg_converter::transform::dynamic_speed`, D277), as one undoable step called `label`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart.
    pub fn dynamic_speed(
        &mut self,
        label: &str,
        chart: Option<&str>,
        seed: u64,
    ) -> Result<urg_converter::transform::Applied, ApiError> {
        let mut changed = self.chart(chart)?.clone();
        let applied = urg_converter::transform::dynamic_speed(&mut changed, seed);
        self.apply_changed(label, &changed, applied)
    }

    /// Applies a note change such as All Break to the chart with the ID `chart`, or the first chart, as one
    /// undoable step called `label`, and returns what it left as it was and the IDs of the notes it added.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart, or an error if a new note has no unused ID.
    pub fn change_notes(
        &mut self,
        label: &str,
        chart: Option<&str>,
        change: urg_converter::transform::NoteChange,
    ) -> Result<urg_converter::transform::Applied, ApiError> {
        let mut changed = self.chart(chart)?.clone();
        let applied = urg_converter::transform::change_notes(&mut changed, change)?;
        self.apply_changed(label, &changed, applied)
    }

    /// Records the edits that turn the chart with the ID of `after` into `after`, and gives `applied` the IDs the
    /// project picked for added notes.
    fn apply_changed(
        &mut self,
        label: &str,
        after: &urg_urc::Chart,
        mut applied: urg_converter::transform::Applied,
    ) -> Result<urg_converter::transform::Applied, ApiError> {
        let before = self.chart(Some(&after.id))?;
        let edits = changed_edits(before, after);
        applied.added = if edits.is_empty() {
            Vec::new()
        } else {
            self.project.apply(label, edits)?
        };
        Ok(applied)
    }

    /// Undoes the latest step, an edit or a file that [`Chart::set_file`] added as a resource, and returns its
    /// label, or `None` when there is nothing to undo. The bytes of an undone file stay in [`Chart::file_paths`].
    pub fn undo(&mut self) -> Option<String> {
        self.project.undo()
    }

    /// Redoes the latest undone step and returns its label, or `None` when there is nothing to redo.
    pub fn redo(&mut self) -> Option<String> {
        self.project.redo()
    }

    /// The attribution list of the chart data and every resource (`urg_urc::rights::credits`, D179).
    pub fn credits(&self) -> Vec<urg_urc::rights::Credit> {
        urg_urc::rights::credits(self.document())
    }

    /// The attribution list as plain text, as a package carries it (D179).
    pub fn credits_text(&self) -> String {
        urg_urc::rights::credits_text(self.document())
    }

    /// The possible licensing problems for `use_` (`urg_urc::rights::check`, D179).
    pub fn check_rights(&self, use_: urg_urc::rights::Use) -> Vec<urg_urc::rights::Concern> {
        urg_urc::rights::check(self.document(), use_)
    }

    /// The IDs of the resources to leave out of a package passed on to others (D179).
    pub fn not_distributable(&self) -> Vec<String> {
        urg_urc::rights::not_distributable(self.document())
    }

    /// The IDs of the other charts that share at least one timing property with `chart` and so would take a shared
    /// timing change (`urg_editor::shared::sharing`, D236). A chart that is not in the document shares with none.
    pub fn timing_shared_with(&self, chart: &str) -> Vec<String> {
        urg_editor::shared::sharing(self.document(), chart)
    }

    /// The IDs of the other charts with the same tempo map as `chart`, which a shared insert or delete of beats
    /// reaches (`urg_editor::shared::shifting`, D242). A chart that is not in the document reaches none.
    pub fn beats_shared_with(&self, chart: &str) -> Vec<String> {
        urg_editor::shared::shifting(self.document(), chart)
    }

    /// The lines of the other charts that share the look and animations of line `line` in `chart`, which an edit
    /// `update_shared_line` reaches (`urg_editor::shared::line_sharing`, D270), as chart and line IDs in document
    /// order. A chart or line that is not in the document shares with none.
    pub fn line_shared_with(&self, chart: &str, line: u64) -> Vec<(String, u64)> {
        urg_editor::shared::line_sharing(self.document(), chart, ObjectId(line))
            .into_iter()
            .map(|(chart, id)| (chart, id.0))
            .collect()
    }

    /// Where `beat`, such as `"3/2"`, falls in its bar under the time signatures of the chart with the ID `chart`, or
    /// the first chart (`urg_urc::meter::position`, D240), for bar numbers and for the length of a bar to insert or
    /// delete.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart, [`ApiError::SnapBeat`] for a beat that cannot be
    /// read and [`ApiError::Bar`] for a beat whose bar does not fit.
    pub fn bar_at(&self, chart: Option<&str>, beat: &str) -> Result<BarPlace, ApiError> {
        let meters = &self.chart(chart)?.timing.meters;
        let place = urg_urc::meter::position(meters, snap_beat_text(beat)?).map_err(ApiError::Bar)?;
        Ok(BarPlace {
            bar: place.bar,
            beat: place.beat,
            length: place.length,
        })
    }

    /// The beat that bar `bar`, counted from 0, starts on under the time signatures of the chart with the ID
    /// `chart`, or the first chart (`urg_urc::meter::beat_at`, D240).
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart and [`ApiError::Bar`] for a bar that does not fit.
    pub fn bar_start(&self, chart: Option<&str>, bar: i64) -> Result<urg_core::Rational, ApiError> {
        let meters = &self.chart(chart)?.timing.meters;
        urg_urc::meter::beat_at(meters, bar, urg_core::Rational::ZERO).map_err(ApiError::Bar)
    }

    /// The beats where bars start from `from` up to and including `to` under the time signatures of the chart with
    /// the ID `chart`, or the first chart, at most [`urg_urc::meter::MAX_BAR_LINES`] (`urg_urc::meter::bar_lines`,
    /// D240).
    ///
    /// # Errors
    ///
    /// As [`Chart::bar_at`].
    pub fn bar_lines(&self, chart: Option<&str>, from: &str, to: &str) -> Result<Vec<urg_core::Rational>, ApiError> {
        let meters = &self.chart(chart)?.timing.meters;
        urg_urc::meter::bar_lines(meters, snap_beat_text(from)?, snap_beat_text(to)?).map_err(ApiError::Bar)
    }

    /// `beat`, such as `"3/2"`, moved to the nearest line of a grid of `divisions` parts per beat counted from each
    /// bar line under the time signatures of the chart with the ID `chart`, or the first chart
    /// (`urg_editor::snap::Grid::snap_in_bars`, D238).
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] for an unknown chart, and the errors of [`snap_beat`].
    pub fn snap_beat_in_bars(
        &self,
        chart: Option<&str>,
        beat: &str,
        divisions: u32,
    ) -> Result<urg_core::Rational, ApiError> {
        let meters = &self.chart(chart)?.timing.meters;
        Ok(urg_editor::snap::Grid::new(divisions)?.snap_in_bars(meters, snap_beat_text(beat)?)?)
    }

    /// `beat` moved by `steps` steps of a grid of `divisions` parts per beat counted from each bar line under the
    /// time signatures of the chart with the ID `chart`, or the first chart (`urg_editor::snap::Grid::step_in_bars`,
    /// D238).
    ///
    /// # Errors
    ///
    /// As [`Chart::snap_beat_in_bars`].
    pub fn step_beat_in_bars(
        &self,
        chart: Option<&str>,
        beat: &str,
        divisions: u32,
        steps: i64,
    ) -> Result<urg_core::Rational, ApiError> {
        let meters = &self.chart(chart)?.timing.meters;
        Ok(urg_editor::snap::Grid::new(divisions)?.step_in_bars(meters, snap_beat_text(beat)?, steps)?)
    }

    /// The number of steps that can be undone, where the chart stands in its history (D177).
    pub fn position(&self) -> usize {
        self.project.position()
    }

    /// Undoes or redoes steps until `position` steps can be undone and returns the position reached (D177).
    pub fn go_to(&mut self, position: usize) -> usize {
        self.project.go_to(position)
    }

    /// Keeps at most `steps` undo steps and about `bytes` bytes of them, dropping the oldest first; `None` sets no
    /// limit (D177).
    pub fn set_history_limits(&mut self, steps: Option<usize>, bytes: Option<usize>) {
        self.project.set_history_limit(steps);
        self.project.set_history_size_limit(bytes);
    }

    /// About how many bytes the undo steps take (D177).
    pub fn history_size(&self) -> usize {
        self.project.history_size()
    }

    /// The undo and redo history, to keep after the chart is closed (`urg_editor::SavedHistory`, D177).
    pub fn save_history(&self) -> urg_editor::SavedHistory {
        self.project.save_history()
    }

    /// Takes up the history `saved` from [`Chart::save_history`], so its steps can be undone and redone again
    /// (D177). The limits on the history are cleared; set them again.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::SavedHistory`] when the history was saved with another chart or does not fit, leaving the
    /// history as it was.
    pub fn restore_history(&mut self, saved: urg_editor::SavedHistory) -> Result<(), ApiError> {
        self.project = Project::with_history(self.project.document().clone(), saved)?;
        Ok(())
    }

    /// The labels of the steps that can be undone, oldest first, and of those that can be redone, the next one
    /// first.
    pub fn history(&self) -> History {
        History {
            undo: self.project.history().map(str::to_owned).collect(),
            redo: self.project.redo_history().map(str::to_owned).collect(),
        }
    }

    /// The chart with the ID `chart`, or the first chart when `chart` is `None`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] when no chart has that ID or the document has no charts.
    pub fn chart(&self, chart: Option<&str>) -> Result<&urg_urc::Chart, ApiError> {
        let charts = &self.document().charts;
        match chart {
            Some(id) => charts.iter().find(|candidate| candidate.id == id),
            None => charts.first(),
        }
        .ok_or_else(|| ApiError::UnknownChart(chart.unwrap_or_default().to_owned()))
    }

    /// How `incoming`, a package being imported, relates to this one, as JSON-ready
    /// [`urg_urc::matching::ImportMatch`] with the ID of each chart a match names added as `existing_id` and
    /// `incoming_id`.
    pub fn compare_import(&self, incoming: &Chart) -> serde_json::Value {
        let found = urg_urc::matching::compare(self.document(), incoming.document());
        let mut value = serde_json::to_value(&found).unwrap_or(serde_json::Value::Null);
        if let Some(charts) = value.get_mut("charts").and_then(serde_json::Value::as_array_mut) {
            for entry in charts {
                for (side, document) in [("existing", self.document()), ("incoming", incoming.document())] {
                    let id = entry
                        .get(side)
                        .and_then(serde_json::Value::as_u64)
                        .and_then(|index| document.charts.get(usize::try_from(index).ok()?))
                        .map(|chart| chart.id.clone());
                    if let (Some(id), Some(object)) = (id, entry.as_object_mut()) {
                        object.insert(format!("{side}_id"), serde_json::Value::String(id));
                    }
                }
            }
        }
        value
    }

    /// What makes a chart hard, with its difficulty radar, as `urg analyze --json` lists it. See [`Chart::chart`]
    /// for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`].
    pub fn analyze(&self, chart: Option<&str>) -> Result<urg_analyzer::ChartAnalysis, ApiError> {
        Ok(urg_analyzer::ChartAnalysis::of(self.chart(chart)?))
    }

    /// The notes of a chart grouped by kind, for highlighting one kind in a preview. See [`Chart::chart`] for how
    /// the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`].
    pub fn note_groups(&self, chart: Option<&str>) -> Result<Vec<urg_analyzer::groups::Group>, ApiError> {
        Ok(urg_analyzer::groups::groups(self.chart(chart)?))
    }

    /// The song library card of the document, as `urg_library::Card::of` makes it, under the host's `id` and with
    /// `added_at` in milliseconds since the Unix epoch.
    pub fn library_card(&self, id: &str, added_at: i64) -> urg_library::Card {
        urg_library::Card::of(id, self.document(), self.format.name(), added_at)
    }

    /// The timeline of a chart, for converting between seconds, beats and measures and stepping a position. See
    /// [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`].
    pub fn timeline(&self, chart: Option<&str>) -> Result<urg_playback::Timeline, ApiError> {
        Ok(urg_playback::Timeline::from_timing(&self.chart(chart)?.timing))
    }

    /// Where each judgment line of a chart is drawn and where it is judged at `beat`, while the game is as `inputs`
    /// says (JSON as [`urg_urc::expression::Inputs`], D223; nothing hit and the music silent when `None`), in the
    /// order of the chart's lines (D228). A chart without judgment lines gives none. See [`Chart::chart`] for how
    /// the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`], [`ApiError::PoseBeat`] for a beat that is not a finite number and
    /// [`ApiError::PlayState`] when `inputs` can't be read.
    pub fn line_poses(
        &self,
        chart: Option<&str>,
        beat: f64,
        inputs: Option<&str>,
    ) -> Result<Vec<LinePoseView>, ApiError> {
        let chart = self.chart(chart)?;
        let beat = urg_core::Rational::from_f64_decimal(beat).map_err(ApiError::PoseBeat)?;
        let inputs = inputs
            .map(serde_json::from_str::<urg_urc::expression::Inputs>)
            .transpose()
            .map_err(ApiError::PlayState)?
            .unwrap_or_default();
        let Some(playfield) = &chart.lines else {
            return Ok(Vec::new());
        };
        let poser = urg_urc::animation::Poser::new(playfield);
        Ok(playfield
            .lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                let drawn = poser.pose_with(index, beat, inputs);
                let judged = poser.judge_pose_with(index, beat, inputs);
                LinePoseView {
                    id: line.id.0,
                    x: drawn.x,
                    y: drawn.y,
                    rotation: drawn.rotation,
                    judge_x: judged.x,
                    judge_y: judged.y,
                    judge_rotation: judged.rotation,
                }
            })
            .collect())
    }

    /// The judgment lines of a chart ready to say what is drawn at each moment (`urg_renderer::lines::LineScene`, D293,
    /// D296), for [`line_frame`], drawn with the visual mods of the JSON array `mods` (D312), as [`scene_visuals`]
    /// reads them. A negative line opacity is read as PhiEditor's codes when the chart asks for it, as a PEC chart that
    /// uses them does (`urg_format_pbc::has_alpha_codes`, D314). See [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`] and [`scene_visuals`], and [`ApiError::NoLines`] for a chart without
    /// judgment lines.
    pub fn line_scene(
        &self,
        chart: Option<&str>,
        mods: Option<&str>,
    ) -> Result<urg_renderer::lines::LineScene, ApiError> {
        let chart = self.chart(chart)?;
        let visuals = scene_visuals(mods)?;
        urg_renderer::lines::LineScene::new(chart)
            .map(|scene| {
                scene
                    .with_visuals(visuals)
                    .with_alpha_codes(urg_format_pbc::has_alpha_codes(chart))
                    .with_partial_hold_cover(urg_format_pez::has_partial_hold_cover(self.document(), chart))
                    .with_line_length(urg_format_pez::line_length(self.document(), chart))
                    .with_uniform_note_scale(urg_format_pez::has_uniform_note_scale(self.document()))
            })
            .ok_or_else(|| ApiError::NoLines(chart.id.clone()))
    }

    /// The images the judgment lines of a chart are drawn with in pictures (`urg_renderer::svg::line_textures`,
    /// D324), from the package's files. See [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`].
    pub fn line_textures(&self, chart: Option<&str>) -> Result<Vec<Option<urg_renderer::svg::Texture>>, ApiError> {
        let chart = self.chart(chart)?;
        Ok(urg_renderer::svg::line_textures(chart, |path| {
            self.files.get(path).cloned()
        }))
    }

    /// The ring notes of a chart ready to say what is drawn at each moment (`urg_renderer::ring::RingScene`, D297,
    /// D298), for [`ring_frame`]. `settings` is a JSON object of the player's `tap_speed`, `touch_speed`,
    /// `appear_rate`, `slide_fade_in_offset` and `is_star_rotation`, each optional, with MajdataPlay's defaults for
    /// the ones left out. `mods` is the JSON array of the run's mods to draw with (D312), as [`scene_visuals`] reads
    /// them. See [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`] and [`scene_visuals`], [`ApiError::RingSettings`] when `settings` can't
    /// be read, [`ApiError::RingSettingsRange`] when a setting is out of range and [`ApiError::NoRing`] for a chart
    /// without ring notes.
    pub fn ring_scene(
        &self,
        chart: Option<&str>,
        settings: Option<&str>,
        mods: Option<&str>,
    ) -> Result<urg_renderer::ring::RingScene, ApiError> {
        let chart = self.chart(chart)?;
        let settings = ring_settings(settings)?;
        let visuals = scene_visuals(mods)?;
        urg_renderer::ring::RingScene::new(chart, settings)
            .map(|scene| scene.with_visuals(visuals))
            .ok_or_else(|| ApiError::NoRing(chart.id.clone()))
    }

    /// How each judgment line of a chart looks at `beat` (`urg_urc::animation::look`, D261): its opacity, scale,
    /// color, text and tilt, while the game is as `inputs` says (as for [`Chart::line_poses`]), in the order of the
    /// chart's lines. A chart without judgment lines gives none. See [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`], [`ApiError::PoseBeat`] for a beat that is not a finite number and
    /// [`ApiError::PlayState`] when `inputs` can't be read.
    pub fn line_looks(
        &self,
        chart: Option<&str>,
        beat: f64,
        inputs: Option<&str>,
    ) -> Result<Vec<LineLookView>, ApiError> {
        let chart = self.chart(chart)?;
        let beat = urg_core::Rational::from_f64_decimal(beat).map_err(ApiError::PoseBeat)?;
        let inputs = inputs
            .map(serde_json::from_str::<urg_urc::expression::Inputs>)
            .transpose()
            .map_err(ApiError::PlayState)?
            .unwrap_or_default();
        Ok(chart
            .lines
            .iter()
            .flat_map(|playfield| &playfield.lines)
            .map(|line| LineLookView {
                id: line.id.0,
                look: urg_urc::animation::look_with(line, beat, inputs),
            })
            .collect())
    }

    /// How far each judgment line of a chart has scrolled from beat 0 to `beat`, in canvas units, in the order of the
    /// chart's lines (`urg_urc::scroll`, D245). A note on a line is drawn above it by the difference between this
    /// distance at the note's beat and now. A chart without judgment lines gives none. See [`Chart::chart`] for how
    /// the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`] and [`ApiError::PoseBeat`] for a beat that is not a finite number.
    pub fn line_distances(&self, chart: Option<&str>, beat: f64) -> Result<Vec<f64>, ApiError> {
        let chart = self.chart(chart)?;
        let beat = urg_core::Rational::from_f64_decimal(beat).map_err(ApiError::PoseBeat)?;
        let Some(playfield) = &chart.lines else {
            return Ok(Vec::new());
        };
        Ok(playfield
            .lines
            .iter()
            .map(|line| urg_urc::scroll::Scroll::new(&line.layers, &chart.timing.tempo).distance(beat))
            .collect())
    }

    /// The first beat after `from` at which the judgment line at `line` in the chart's order has scrolled `distance`
    /// canvas units from beat 0, or `None` when it never does (`urg_urc::scroll::Scroll::beat_at`, D245). See
    /// [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`], [`ApiError::PoseBeat`] for a `from` that is not a finite number and
    /// [`ApiError::UnknownLine`] when the chart has no line at `line`.
    pub fn line_beat_at(
        &self,
        chart: Option<&str>,
        line: usize,
        distance: f64,
        from: f64,
    ) -> Result<Option<f64>, ApiError> {
        let chart = self.chart(chart)?;
        let from = urg_core::Rational::from_f64_decimal(from).map_err(ApiError::PoseBeat)?;
        let judge_line = chart
            .lines
            .as_ref()
            .and_then(|playfield| playfield.lines.get(line))
            .ok_or(ApiError::UnknownLine(line))?;
        Ok(urg_urc::scroll::Scroll::new(&judge_line.layers, &chart.timing.tempo).beat_at(distance, from))
    }

    /// Where a note would go for a pointer at the canvas point `x`, `y` while the chart shows the beat `now`
    /// (`urg_editor::line_spot`, D246): on the judgment line at index `line` in the chart's order, or on the nearest
    /// line where drawn at `now` when `line` is `None`. `None` when the chart has no judgment lines. See
    /// [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`], [`ApiError::PoseBeat`] for a `now` that is not a finite number and
    /// [`ApiError::UnknownLine`] when the chart has no line at `line`.
    pub fn line_spot_at(
        &self,
        chart: Option<&str>,
        x: f64,
        y: f64,
        now: f64,
        line: Option<usize>,
    ) -> Result<Option<LineSpotView>, ApiError> {
        use urg_editor::line_spot::{nearest_line, spot_beat, spot_on};
        let chart = self.chart(chart)?;
        let now = urg_core::Rational::from_f64_decimal(now).map_err(ApiError::PoseBeat)?;
        let lines = chart.lines.as_ref().map_or(&[][..], |playfield| &playfield.lines[..]);
        if let Some(line) = line
            && line >= lines.len()
        {
            return Err(ApiError::UnknownLine(line));
        }
        let Some(playfield) = &chart.lines else {
            return Ok(None);
        };
        let poser = urg_urc::animation::Poser::new(playfield);
        let spot = match line {
            Some(line) => Some(spot_on(line, poser.pose(line, now), x, y)),
            None => {
                let poses: Vec<_> = (0..lines.len()).map(|index| poser.pose(index, now)).collect();
                nearest_line(&poses, x, y)
            }
        };
        Ok(spot.map(|spot| {
            let scroll = urg_urc::scroll::Scroll::new(&lines[spot.line].layers, &chart.timing.tempo);
            LineSpotView {
                id: lines[spot.line].id.0,
                beat: spot_beat(&scroll, &spot, now),
                spot,
            }
        }))
    }

    /// Each note and animation start of a chart, tagged for sound cues (`urg_playback::moments`, D225). See
    /// [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`].
    pub fn moments(&self, chart: Option<&str>) -> Result<Vec<urg_audio::cues::Moment>, ApiError> {
        Ok(urg_playback::moments::moments(self.chart(chart)?))
    }

    /// The time span of every note of a chart. See [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`].
    pub fn notes(&self, chart: Option<&str>) -> Result<urg_playback::NoteIndex, ApiError> {
        Ok(urg_playback::NoteIndex::new(self.chart(chart)?))
    }

    /// Where auto play's simulated fingers are on the ring of a chart. See [`Chart::chart`] for how the chart is
    /// picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`].
    pub fn fingers(&self, chart: Option<&str>) -> Result<urg_playback::AutoFingers, ApiError> {
        Ok(urg_playback::AutoFingers::new(self.chart(chart)?))
    }

    /// The key of the source ring that plays each note of this chart, converted by the conversion that gave
    /// `report`, as [`NoteZoneJson`] entries for [`Chart::key_judge`]: see [`urg_converter::Report::source_keys`].
    /// See [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`].
    pub fn source_keys(
        &self,
        report: &urg_converter::Report,
        chart: Option<&str>,
    ) -> Result<Vec<NoteZoneJson>, ApiError> {
        Ok(report
            .source_keys(self.chart(chart)?)
            .into_iter()
            .map(|(id, key)| NoteZoneJson {
                id,
                zone: key.map(usize::from),
            })
            .collect())
    }

    /// The check points of each slide path of the chart with the ID `chart` that `report`'s conversion turned into
    /// Drags. See [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`].
    pub fn slide_points<'report>(
        &self,
        report: &'report urg_converter::Report,
        chart: Option<&str>,
    ) -> Result<Vec<&'report urg_converter::SlidePoints>, ApiError> {
        let id = &self.chart(chart)?.id;
        Ok(report.slide_points.iter().filter(|path| &path.chart == id).collect())
    }

    /// What `report`'s conversion made of the source notes of the chart with the ID `chart`, for scoring a play of
    /// it against the source chart ([`source_score`]). See [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`].
    pub fn score_plan(&self, report: &urg_converter::Report, chart: Option<&str>) -> Result<ScorePlanJson, ApiError> {
        let id = &self.chart(chart)?.id;
        Ok(ScorePlanJson {
            chart: id.clone(),
            origins: report
                .origins
                .iter()
                .chain(&report.merged)
                .filter(|origin| &origin.chart == id)
                .map(|origin| (origin.note, origin.source))
                .collect(),
            paths: report
                .slide_points
                .iter()
                .filter(|path| &path.chart == id)
                .map(|path| PathJson {
                    source: path.source,
                    track: path.track,
                    points: path.points.clone(),
                })
                .collect(),
        })
    }

    /// A touch judge for the chart with the ID `chart`, or the first chart, played at `rate` (D287), with every
    /// window `windows` times as wide.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`], [`ApiError::NoLines`] for a chart without judgment lines, and
    /// [`ApiError::Judge`] for a rate that is not a finite number above zero or windows that are not valid.
    pub fn touch_judge(
        &self,
        chart: Option<&str>,
        rate: f64,
        windows: Option<f64>,
    ) -> Result<urg_gameplay::falling::TouchJudge, ApiError> {
        let chart = self.chart(chart)?;
        if chart.lines.is_none() {
            return Err(ApiError::NoLines(chart.id.clone()));
        }
        let limits = urg_gameplay::falling::Limits::PHIRA.scaled(windows.unwrap_or(1.0));
        Ok(urg_gameplay::falling::TouchJudge::with_limits(chart, rate, limits)?)
    }

    /// A key judge for a chart with judgment lines, played at `rate`: the full-screen key mode, or with `zones`
    /// the zone mode with the screen split into that many strips. With `note_zones`, a JSON array of
    /// [`NoteZoneJson`] as [`Chart::source_keys`] gives, the notes are given to those zones instead: notes the
    /// array leaves out, and notes with a `null` zone, are played by a key of any zone, and `zones` defaults to one
    /// more than the highest zone named. See [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`], [`ApiError::NoLines`] for a chart without judgment lines,
    /// [`ApiError::NoteZones`] for `note_zones` that are not such an array, and [`ApiError::Judge`] for a rate that
    /// is not a finite number above zero, a zone count outside 1 to 16 or a zone outside the count.
    pub fn key_judge(
        &self,
        chart: Option<&str>,
        rate: f64,
        zones: Option<u8>,
        note_zones: Option<&str>,
        windows: Option<f64>,
    ) -> Result<urg_gameplay::falling::KeyJudge, ApiError> {
        let chart = self.chart(chart)?;
        if chart.lines.is_none() {
            return Err(ApiError::NoLines(chart.id.clone()));
        }
        let limits = urg_gameplay::falling::Limits::PHIRA.scaled(windows.unwrap_or(1.0));
        let Some(note_zones) = note_zones else {
            return Ok(urg_gameplay::falling::KeyJudge::with_zones(
                chart,
                rate,
                limits,
                zones.unwrap_or(1),
            )?);
        };
        let note_zones: Vec<NoteZoneJson> = serde_json::from_str(note_zones).map_err(ApiError::NoteZones)?;
        // A zone above 255 is out of range whatever the count, and 255 stands for it as the count is at most 16.
        let zone_of: BTreeMap<ObjectId, Option<u8>> = note_zones
            .iter()
            .map(|note| (note.id, note.zone.map(|zone| u8::try_from(zone).unwrap_or(u8::MAX))))
            .collect();
        let count = zones.unwrap_or_else(|| {
            zone_of
                .values()
                .flatten()
                .max()
                .map_or(1, |&highest| highest.saturating_add(1))
        });
        Ok(urg_gameplay::falling::KeyJudge::with_custom_zones(
            chart,
            rate,
            limits,
            count,
            |_, note| zone_of.get(&note.id).copied().flatten(),
        )?)
    }

    /// A key judge for a ring chart played at `rate`, with Taps, Holds and slide heads, Touches and slide paths
    /// played as the buttons scheme of `rules`, `touch` and `slide` say (see [`parse_schemes`]), and with the judge
    /// mode and strictness of `rules`. See [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::chart`] and [`parse_schemes`], [`ApiError::UnknownJudgeMode`] for another
    /// mode, [`ApiError::UnknownStrictness`] for another strictness, [`ApiError::NoRing`] for a chart without ring
    /// notes and [`ApiError::Judge`] for a rate or a window scale that is not a finite number above zero.
    pub fn ring_judge(
        &self,
        chart: Option<&str>,
        rate: f64,
        touch: &str,
        slide: &str,
        rules: RingRules<'_>,
    ) -> Result<urg_gameplay::ring::KeyJudge, ApiError> {
        let schemes = parse_schemes(rules.buttons, touch, slide, false)?;
        let chart = self.ring_chart(chart)?;
        Ok(urg_gameplay::ring::KeyJudge::with_rules(
            chart,
            rate,
            schemes,
            ring_rules(rules)?,
        )?)
    }

    /// A touch judge for a ring chart played on a touch screen at `rate` (D307): each finger covers the touch areas
    /// within `finger_radius` of it ([`urg_gameplay::ring::touch::FINGER_RADIUS`] when `None`). Touches and slide
    /// paths are played as `touch` and `slide` say ([`parse_schemes`] with areas; `areas` when `None`), with the
    /// buttons scheme, judge mode and strictness of `rules`. See [`Chart::chart`] for how the chart is picked.
    ///
    /// # Errors
    ///
    /// The errors of [`Chart::ring_judge`].
    pub fn ring_touch_judge(
        &self,
        chart: Option<&str>,
        rate: f64,
        touch: Option<&str>,
        slide: Option<&str>,
        rules: RingRules<'_>,
        finger_radius: Option<f64>,
    ) -> Result<urg_gameplay::ring::TouchJudge, ApiError> {
        let schemes = parse_schemes(rules.buttons, touch.unwrap_or("areas"), slide.unwrap_or("areas"), true)?;
        let chart = self.ring_chart(chart)?;
        let judge = urg_gameplay::ring::TouchJudge::with_rules(chart, rate, schemes, ring_rules(rules)?)?;
        Ok(judge.with_finger_radius(finger_radius.unwrap_or(urg_gameplay::ring::touch::FINGER_RADIUS)))
    }

    /// The chart that [`Chart::chart`] picks, which must have ring notes.
    fn ring_chart(&self, chart: Option<&str>) -> Result<&urg_urc::Chart, ApiError> {
        let chart = self.chart(chart)?;
        if chart.ring.is_none() {
            return Err(ApiError::NoRing(chart.id.clone()));
        }
        Ok(chart)
    }

    /// The paths of the resource files the chart holds, in sorted order, relative to the document as its
    /// resources name them.
    pub fn file_paths(&self) -> Vec<String> {
        self.files.keys().cloned().collect()
    }

    /// Resolves a difficulty's media IDs to document-relative paths. A missing reference has no path.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnknownChart`] when [`Chart::chart`] cannot select the requested difficulty.
    pub fn media_paths(&self, chart: Option<&str>) -> Result<MediaPaths<'_>, ApiError> {
        let chart = self.chart(chart)?;
        let path = |id: &str| self.document().resource(id).map(|resource| resource.path.as_str());
        Ok(MediaPaths {
            music: chart.music.as_deref().and_then(path),
            illustration: chart.illustration.as_deref().and_then(path),
            video: chart.video.as_deref().and_then(path),
        })
    }

    /// Borrows an already loaded resource by its exact document-relative path, without reading any external file.
    pub fn file_bytes(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(AsRef::as_ref)
    }

    /// Keep shared, immutable resource bytes for a decoder running on another thread. This uses
    /// the exact same lookup as [`Self::file_bytes`]. It never resolves a path on the host.
    /// Replacing a resource or closing the chart does not invalidate an existing handle.
    pub fn shared_file(&self, path: &str) -> Option<Arc<[u8]>> {
        self.files.get(path).cloned()
    }

    /// Gives the chart the bytes of a resource file, such as the audio a page picked next to a `maidata.txt`,
    /// replacing any it already holds for that path. This clears missing or unreadable entry diagnostics
    /// for that exact path. Supplying a safe missing PEZ declaration also adds it back to the document.
    ///
    /// The path is relative to the document, with `/` between folders. When no resource uses it, a file named
    /// `track.*`, `bg.*` or `pv.*` becomes the chart's audio, cover or video, as in a Simai song folder, as long as
    /// the document has no resource of that kind or with that ID yet; every chart without one links to it.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::UnsafePath`] for a path that is absolute or leaves its folder, and
    /// [`ApiError::UnusedFile`] when no resource uses the path and it is not such a file.
    pub fn set_file(&mut self, path: &str, bytes: Vec<u8>) -> Result<(), ApiError> {
        self.assign_file(path, bytes)
    }

    /// Like [`Self::set_file`], but share an immutable allocation already owned by a host or another chart.
    /// Replacing this resource leaves other handles to its previous contents unchanged.
    ///
    /// # Errors
    ///
    /// Rejects unsafe or unused paths under the same rules as [`Self::set_file`].
    pub fn set_shared_file(&mut self, path: &str, bytes: Arc<[u8]>) -> Result<(), ApiError> {
        self.assign_file(path, bytes)
    }

    fn assign_file(&mut self, path: &str, bytes: impl Into<Arc<[u8]>>) -> Result<(), ApiError> {
        if check_relative_path(path).is_err() {
            return Err(ApiError::UnsafePath(path.to_owned()));
        }
        if !self.document().resources.iter().any(|resource| resource.path == path) {
            self.add_song_resource(path)?;
        }
        self.diagnostics.retain(|item| {
            let media_issue = matches!(
                item.code.as_str(),
                "wasm.missing_resource" | "wasm.unreadable_resource" | "pez.missing_resource"
            );
            !(media_issue && matches!(&item.location, Some(Location::Path(name)) if name == path))
        });
        self.files.insert(path.to_owned(), bytes.into());
        Ok(())
    }

    /// Paths a host can match against a file picker, including missing PEZ declarations.
    /// Several resource IDs may refer to the same path.
    pub fn attachment_paths(&self) -> impl Iterator<Item = &str> {
        self.document()
            .resources
            .iter()
            .chain(self.omitted_resources())
            .map(|r| r.path.as_str())
    }

    fn omitted_resources(&self) -> impl Iterator<Item = &Resource> {
        self.omitted
            .iter()
            .filter(|r| self.document().resource(&r.id).is_none())
    }

    /// Restore every matching declaration in one edit. For new files, fall back to the Simai song convention.
    fn add_song_resource(&mut self, path: &str) -> Result<(), ApiError> {
        let document = self.project.document();
        let mut resources: Vec<_> = self.omitted_resources().filter(|r| r.path == path).cloned().collect();
        if resources.is_empty() {
            let slot = urg_format_simai::folder::RESOURCES.iter().find(|(stem, id, kind)| {
                urg_format_simai::folder::matches_resource(path, stem)
                    && !document.resources.iter().any(|r| r.kind == *kind || r.id == *id)
            });
            let Some((_, id, kind)) = slot else {
                return Err(ApiError::UnusedFile(path.to_owned()));
            };
            resources.push(Resource {
                rights: None,
                id: (*id).into(),
                kind: *kind,
                path: path.to_owned(),
                extensions: Default::default(),
            });
        }
        let mut edits: Vec<_> = resources.iter().cloned().map(Edit::SetResource).collect();
        for chart in &document.charts {
            let mut info = ChartInfo::of(chart);
            let mut changed = false;
            for resource in &resources {
                let link = match resource.kind {
                    urg_urc::ResourceKind::Music => &mut info.music,
                    urg_urc::ResourceKind::Illustration => &mut info.illustration,
                    // A PEZ unlock video is only played before the chart is unlocked.
                    urg_urc::ResourceKind::Video if resource.id != urg_format_pez::UNLOCK_VIDEO_ID => &mut info.video,
                    _ => continue,
                };
                if link.is_none() {
                    *link = Some(resource.id.clone());
                    changed = true;
                }
            }
            if changed {
                edits.push(Edit::SetChartInfo {
                    chart: chart.id.clone(),
                    info,
                });
            }
        }
        self.project.apply(format!("Add {path}"), edits)?;
        Ok(())
    }

    /// Drops the bytes held for a resource file. The resource stays in the document. Returns whether any were
    /// held.
    pub fn remove_file(&mut self, path: &str) -> bool {
        self.files.remove(path).is_some()
    }

    /// Writes only the named chart, or every eligible difficulty that fits in `format` when no ID is given.
    /// URC writes `urc.json` text.
    ///
    /// `pez` and `adx` write a package archive with the resource files the chart holds, laid out as `urg convert`
    /// lays them out: a Phira package keeps the resource paths, and an AstroDX package puts everything in one
    /// level folder named after the song, with the audio, cover and video named `track`, `bg` and `pv`. A
    /// resource without bytes gives the warning `wasm.export.missing_resource` and one with an unsafe path
    /// `wasm.export.unsafe_resource`; the package is written without them.
    ///
    /// # Errors
    ///
    /// Returns an error when no chart can be written or a strict conversion would lose timing or gameplay
    /// information during encoding.
    pub fn export(&self, format: Format, chart: Option<String>) -> Result<(Vec<u8>, Vec<Diagnostic>), ApiError> {
        self.export_with_source(format, chart, None)
    }

    /// Writes the chart like [`Chart::export`]. For a `pez` or `adx` package, `source` is the chart as it was before
    /// conversion, stored in the package as `urg-source.json` the way `urg convert --keep-source` stores it, so that
    /// reading the package back restores it as long as the package's chart is unchanged.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Chart::export`], and [`ApiError::SourceOutsidePackage`] when `source` is given for
    /// any other format.
    pub fn export_with_source(
        &self,
        format: Format,
        chart: Option<String>,
        source: Option<&Self>,
    ) -> Result<(Vec<u8>, Vec<Diagnostic>), ApiError> {
        if source.is_some() && !matches!(format, Format::Pez | Format::Adx) {
            return Err(ApiError::SourceOutsidePackage(format.name()));
        }
        let options = ExportOptions { chart };
        match format {
            Format::Pez => self.export_pez(urg_format_pez::ChartEncoding::default(), options.chart, source),
            Format::Adx => {
                let exported = urg_format_adx::export(self.document(), &options)?;
                self.strategy.check_export(&exported.diagnostics)?;
                let mut diagnostics = exported.diagnostics;
                let folder = format!("{}/", exported.folder);
                let mut entries = vec![(
                    format!("{folder}{}", urg_format_simai::folder::CHART_FILE),
                    exported.maidata.into(),
                )];
                let names = &exported.resource_names;
                let name_of = |resource: &Resource| {
                    names
                        .get(&resource.id)
                        .cloned()
                        .unwrap_or_else(|| resource.path.clone())
                };
                self.add_resources(&mut entries, &folder, name_of, &mut diagnostics);
                if let Some(source) = source {
                    let maidata = [(urg_format_simai::folder::CHART_FILE.to_owned(), entries[0].1.clone())];
                    let stored = self.stored_source(source, name_of, None, &maidata)?;
                    entries.push((format!("{folder}{}", urg_urc::source::SOURCE_FILE), stored.into()));
                }
                Ok((zip(&entries)?, diagnostics))
            }
            _ => match format.adapter() {
                None => {
                    let document = options.urc_document(self.document())?;
                    Ok((package::document_to_json(&document)?, Vec::new()))
                }
                Some(adapter) => {
                    let output = adapter.export(self.document(), &options)?;
                    self.strategy.check_export(&output.diagnostics)?;
                    Ok((output.bytes, output.diagnostics))
                }
            },
        }
    }

    /// Writes a Phira package with a selected chart encoding and optional embedded original.
    /// The resource layout and source restoration match [`Chart::export_with_source`].
    ///
    /// # Errors
    ///
    /// Returns an error if the selected chart cannot be encoded or the package cannot be written.
    pub fn export_pez(
        &self,
        encoding: urg_format_pez::ChartEncoding,
        chart: Option<String>,
        source: Option<&Self>,
    ) -> Result<(Vec<u8>, Vec<Diagnostic>), ApiError> {
        let options = ExportOptions { chart };
        let exported = urg_format_pez::export_with_encoding(self.document(), &options, encoding)?;
        self.strategy.check_export(&exported.diagnostics)?;
        let mut diagnostics = exported.diagnostics;
        let mut entries = vec![
            (encoding.chart_file().to_owned(), exported.chart.into()),
            (urg_format_pez::INFO_FILE.to_owned(), exported.info.into()),
        ];
        let generated = 2 + exported.files.len();
        entries.extend(exported.files.into_iter().map(|(name, bytes)| (name, bytes.into())));
        self.add_resources(&mut entries, "", |resource| resource.path.clone(), &mut diagnostics);
        if let Some(source) = source {
            let stored = self.stored_source(
                source,
                |resource| resource.path.clone(),
                Some(&exported.chart_id),
                &entries[..generated],
            )?;
            entries.push((urg_urc::source::SOURCE_FILE.to_owned(), stored.into()));
        }
        Ok((zip(&entries)?, diagnostics))
    }

    /// Writes the document and the resource files the chart holds as a `.urc` archive, as `urg pack` does. A
    /// resource without bytes gives the warning `urc.pack.missing_resource`.
    ///
    /// # Errors
    ///
    /// Returns an error when the document cannot be written as JSON.
    pub fn pack(&self) -> Result<(Vec<u8>, Vec<Diagnostic>), ApiError> {
        self.pack_selected(None)
    }

    /// Packs a single difficulty or the entire document, retaining the shared resources in either case.
    ///
    /// # Errors
    ///
    /// Returns an error for an unknown chart ID or a document that cannot be packaged.
    pub fn pack_selected(&self, chart: Option<String>) -> Result<(Vec<u8>, Vec<Diagnostic>), ApiError> {
        let document = ExportOptions { chart }.urc_document(self.document())?;
        let mut archive = Cursor::new(Vec::new());
        let diagnostics = package::pack_with(
            &document,
            |path| {
                self.files
                    .get(path)
                    .cloned()
                    .ok_or_else(|| "the chart holds no such file".to_owned())
            },
            &mut archive,
        )?;
        Ok((archive.into_inner(), diagnostics))
    }

    /// Which resources a package embeds and which it keeps as references (D201), under `choices`, a JSON object
    /// of resource IDs and `"embed"` or `"reference"`. With `keep_out`, resources that may not be passed on are
    /// kept as references unless chosen.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Bundle`] for choices that are not such JSON.
    pub fn plan_bundle(&self, choices: Option<&str>, keep_out: bool) -> Result<urg_urc::bundle::Plan, ApiError> {
        let choices = match choices {
            Some(choices) => serde_json::from_str(choices).map_err(ApiError::Bundle)?,
            None => BTreeMap::new(),
        };
        Ok(urg_urc::bundle::plan(self.document(), &choices, keep_out))
    }

    /// Like [`Self::pack`], but carries only the resources [`Self::plan_bundle`] embeds, so the rest stay
    /// references the package opens from next to it (D201).
    ///
    /// # Errors
    ///
    /// Returns an error for choices that are not JSON, or when the document cannot be written as JSON.
    pub fn pack_planned(
        &self,
        choices: Option<&str>,
        keep_out: bool,
    ) -> Result<(Vec<u8>, Vec<Diagnostic>, urg_urc::bundle::Plan), ApiError> {
        let plan = self.plan_bundle(choices, keep_out)?;
        let mut archive = Cursor::new(Vec::new());
        let diagnostics = package::pack_planned(
            self.document(),
            &plan,
            |path| {
                self.files
                    .get(path)
                    .cloned()
                    .ok_or_else(|| "the chart holds no such file".to_owned())
            },
            &mut archive,
        )?;
        Ok((archive.into_inner(), diagnostics, plan))
    }

    /// The resources the chart holds no bytes for, each with what URG does without it (D201).
    /// This includes safe missing PEZ declarations, which enter the document only when supplied.
    pub fn missing_resources(&self) -> Vec<urg_urc::bundle::Missing> {
        use urg_urc::bundle::{Missing, fallback, missing};
        let mut absent = missing(self.document(), |path| self.files.contains_key(path));
        absent.extend(
            self.omitted_resources()
                .filter(|r| !self.files.contains_key(&r.path))
                .map(|r| Missing {
                    id: r.id.clone(),
                    path: r.path.clone(),
                    fallback: fallback(r.kind),
                }),
        );
        absent
    }

    /// The original data for a package: `source`'s document with each resource pointing where the package holds
    /// the resource of the same ID, as `name_of` names it, and the hashes of the package's chart `files`, by their
    /// names inside the package folder.
    fn stored_source(
        &self,
        source: &Self,
        name_of: impl Fn(&Resource) -> String,
        chart: Option<&str>,
        files: &[(String, Arc<[u8]>)],
    ) -> Result<Vec<u8>, ApiError> {
        let mut original = source.document().clone();
        for resource in &mut original.resources {
            if let Some(written) = self.document().resource(&resource.id) {
                resource.path = name_of(written);
            }
        }
        let files: Vec<(&str, &[u8])> = files.iter().map(|(name, bytes)| (name.as_str(), &bytes[..])).collect();
        Ok(urg_urc::source::store(&original, chart, &files)?)
    }

    /// Adds the resource files of the document to a package's `entries`, each under `folder` with the name
    /// `name_of` gives it, once per name.
    fn add_resources(
        &self,
        entries: &mut Vec<(String, Arc<[u8]>)>,
        folder: &str,
        name_of: impl Fn(&Resource) -> String,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        for resource in &self.document().resources {
            let name = name_of(resource);
            if check_relative_path(&resource.path).is_err() || check_relative_path(&name).is_err() {
                diagnostics.push(Diagnostic::warning(
                    "wasm.export.unsafe_resource",
                    format!("skipped resource with unsafe path `{}`", resource.path),
                ));
                continue;
            }
            let name = format!("{folder}{name}");
            if entries.iter().any(|(written, _)| *written == name) {
                continue;
            }
            match self.files.get(&resource.path) {
                Some(bytes) => entries.push((name, bytes.clone())),
                None => diagnostics.push(Diagnostic::warning(
                    "wasm.export.missing_resource",
                    format!(
                        "resource `{}` is not in the package: the chart holds no such file",
                        resource.path
                    ),
                )),
            }
        }
    }
}

/// Writes package entries into a zip archive in memory.
fn zip(entries: &[(String, Arc<[u8]>)]) -> Result<Vec<u8>, ApiError> {
    let mut archive = Cursor::new(Vec::new());
    package::write_entries(entries.iter().map(|(name, bytes)| (name, &bytes[..])), &mut archive)?;
    Ok(archive.into_inner())
}

/// Reads the resource files of `document` from a package, where they are relative to `root`. Resources with
/// unsafe paths are left out. Missing entries and failures while reading existing entries are distinct so
/// a host can continue previewing the chart without exporting an incomplete copy of a damaged package.
fn resource_files(
    document: &Document,
    root: &str,
    archive: &mut ArchiveFiles<Cursor<&[u8]>>,
    diagnostics: &mut Vec<Diagnostic>,
) -> BTreeMap<String, Arc<[u8]>> {
    let mut files = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for resource in &document.resources {
        if !seen.insert(&resource.path) || check_relative_path(&resource.path).is_err() {
            continue;
        }
        match archive.read(&format!("{root}{}", resource.path)) {
            Ok(bytes) => {
                files.insert(resource.path.clone(), bytes.into());
            }
            Err(error) => {
                let issue = match &error {
                    PackageError::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound => {
                        Diagnostic::warning("wasm.missing_resource", format!("resource not in the package: {error}"))
                    }
                    _ => Diagnostic::error(
                        "wasm.unreadable_resource",
                        format!("cannot read packaged resource: {error}"),
                    ),
                };
                diagnostics.push(issue.at(Location::Path(resource.path.clone())));
            }
        }
    }
    files
}

/// Reads conversion options from JSON, such as `{"strategy": "strict", "flicks": "tap"}`. Missing fields keep
/// their defaults, and an empty string means the defaults.
///
/// # Errors
///
/// Returns [`ApiError::Options`] when the JSON is not valid options.
pub fn parse_options(json: &str) -> Result<Options, ApiError> {
    if json.trim().is_empty() {
        return Ok(Options::default());
    }
    serde_json::from_str(json).map_err(ApiError::Options)
}

/// Reads a list of edits from JSON, such as `[{"edit": "remove_ring_note", "chart": "master", "id": 3}]`.
///
/// # Errors
///
/// Returns [`ApiError::Edits`] when the JSON is not a list of valid edits.
pub fn parse_edits(json: &str) -> Result<Vec<Edit>, ApiError> {
    serde_json::from_str(json).map_err(ApiError::Edits)
}

#[cfg(test)]
mod tests;

/// Reads a step unit name: `seconds`, `beats`, `measures` or `frames`, the last at `frames_per_second`.
///
/// # Errors
///
/// Returns [`ApiError::UnknownUnit`] for any other name.
pub fn parse_unit(name: &str, frames_per_second: u32) -> Result<urg_playback::Unit, ApiError> {
    use urg_playback::Unit;
    match name {
        "seconds" => Ok(Unit::Seconds),
        "beats" => Ok(Unit::Beats),
        "measures" => Ok(Unit::Measures),
        "frames" => Ok(Unit::Frames {
            per_second: frames_per_second,
        }),
        other => Err(ApiError::UnknownUnit(other.to_owned())),
    }
}

/// Reads the input schemes of a ring key judge: `buttons` is `keys` (each key plays the notes of its number, the
/// default) or `any` (the full-screen key mode, where any key plays the earliest Tap, Hold or slide head), `touch` is
/// `auto`, `any` (any key) or `keys` (the key of the area's number), and `slide` is `auto`, `hold` (hold any key
/// while the star moves) or `keys` (press the keys of the areas the path runs through in order). With `with_areas`,
/// for a touch screen, `touch` and `slide` may also be `areas`: a Touch is played by its own area and a path by the
/// areas it runs through (D307). Touches and slides have no default, since playing notes automatically must be the
/// player's own choice.
///
/// # Errors
///
/// Returns [`ApiError::UnknownScheme`] for any other name.
pub fn parse_schemes(
    buttons: Option<&str>,
    touch: &str,
    slide: &str,
    with_areas: bool,
) -> Result<urg_gameplay::ring::Schemes, ApiError> {
    use urg_gameplay::ring::{ButtonScheme, SlideScheme, TouchScheme};
    let buttons = match buttons {
        None | Some("keys") => ButtonScheme::Keys,
        Some("any") => ButtonScheme::AnyKey,
        Some(other) => {
            return Err(ApiError::UnknownScheme {
                kind: "buttons",
                name: other.to_owned(),
                expected: "keys or any",
            });
        }
    };
    let touch = match touch {
        "auto" => TouchScheme::Auto,
        "any" => TouchScheme::AnyKey,
        "keys" => TouchScheme::Keys,
        "areas" if with_areas => TouchScheme::Areas,
        other => {
            return Err(ApiError::UnknownScheme {
                kind: "touch",
                name: other.to_owned(),
                expected: if with_areas {
                    "auto, any, keys or areas"
                } else {
                    "auto, any or keys"
                },
            });
        }
    };
    let slide = match slide {
        "auto" => SlideScheme::Auto,
        "hold" => SlideScheme::HoldAnyKey,
        "keys" => SlideScheme::Keys,
        "areas" if with_areas => SlideScheme::Areas,
        other => {
            return Err(ApiError::UnknownScheme {
                kind: "slide",
                name: other.to_owned(),
                expected: if with_areas {
                    "auto, hold, keys or areas"
                } else {
                    "auto, hold or keys"
                },
            });
        }
    };
    Ok(urg_gameplay::ring::Schemes { buttons, touch, slide })
}

/// Reads the judge mode, strictness and window scale of `rules`.
///
/// # Errors
///
/// Returns [`ApiError::UnknownJudgeMode`] for a mode other than `modern` or `classic` and
/// [`ApiError::UnknownStrictness`] for a strictness other than `normal`, `maji`, `gachi` or `gori`.
pub fn ring_rules(rules: RingRules<'_>) -> Result<urg_gameplay::ring::Rules, ApiError> {
    let mode = match rules.mode {
        None | Some("modern") => urg_gameplay::ring::JudgeMode::Modern,
        Some("classic") => urg_gameplay::ring::JudgeMode::Classic,
        Some(other) => return Err(ApiError::UnknownJudgeMode(other.to_owned())),
    };
    let strictness = match rules.strictness {
        None | Some("normal") => urg_gameplay::ring::Strictness::Normal,
        Some("maji") => urg_gameplay::ring::Strictness::Maji,
        Some("gachi") => urg_gameplay::ring::Strictness::Gachi,
        Some("gori") => urg_gameplay::ring::Strictness::Gori,
        Some(other) => return Err(ApiError::UnknownStrictness(other.to_owned())),
    };
    Ok(urg_gameplay::ring::Rules {
        mode,
        strictness,
        windows: rules.windows.unwrap_or(1.0),
        is_slide_skipping: rules.is_slide_skipping.unwrap_or(true),
    })
}

/// A note's time span as the JavaScript API returns it.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct NoteSpanJson {
    /// The note's ID.
    pub id: ObjectId,
    /// The index of the judgment line the note is on, or `None` for a note on the ring.
    pub line: Option<usize>,
    /// When the note is hit, in song seconds.
    pub start: f64,
    /// When the note is over, in song seconds.
    pub end: f64,
    /// Whether the note is judged.
    pub judged: bool,
}

impl From<&urg_playback::NoteSpan> for NoteSpanJson {
    fn from(span: &urg_playback::NoteSpan) -> Self {
        Self {
            id: span.id,
            line: match span.place {
                urg_playback::Place::Ring => None,
                urg_playback::Place::Line(index) => Some(index),
            },
            start: span.start,
            end: span.end,
            judged: span.is_judged,
        }
    }
}

/// A simulated finger of auto play as the JavaScript API returns it.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct FingerJson {
    /// The note the finger plays.
    pub note: ObjectId,
    /// The index of the slide path the finger follows, or `None`.
    pub track: Option<usize>,
    /// Horizontal position, from -1 at the left of the ring to 1 at the right.
    pub x: f64,
    /// Vertical position, from -1 at the bottom of the ring to 1 at the top.
    pub y: f64,
}

impl From<urg_playback::Finger> for FingerJson {
    fn from(finger: urg_playback::Finger) -> Self {
        Self {
            note: finger.note,
            track: finger.track,
            x: finger.point.x,
            y: finger.point.y,
        }
    }
}

/// A stretch of a chart that needs more fingers at once than a limit, as the JavaScript API returns it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CrowdJson {
    /// When the count first goes over the limit, in song seconds.
    pub start: f64,
    /// When it is back at the limit or below.
    pub end: f64,
    /// The most fingers needed at once within the stretch.
    pub fingers: usize,
    /// The notes played within the stretch.
    pub notes: Vec<ObjectId>,
}

impl From<urg_playback::Crowd> for CrowdJson {
    fn from(crowd: urg_playback::Crowd) -> Self {
        Self {
            start: crowd.start,
            end: crowd.end,
            fingers: crowd.fingers,
            notes: crowd.notes,
        }
    }
}

/// The most keys of one zone that a resume counts, so that a huge count cannot fill memory.
pub const MAX_HELD_KEYS: u32 = 256;

/// The zones of the keys held after a pause, from how many keys of each zone are held: each zone is listed once for
/// each key, and at most [`MAX_HELD_KEYS`] keys of a zone count.
#[must_use]
pub fn held_zones(counts: &[u32]) -> Vec<usize> {
    counts
        .iter()
        .enumerate()
        .flat_map(|(zone, &count)| std::iter::repeat_n(zone, count.min(MAX_HELD_KEYS) as usize))
        .collect()
}

/// Plays `inputs`, a JSON array of [`urg_gameplay::replay::Input`], into `judge`.
///
/// # Errors
///
/// Returns [`ApiError::Inputs`] for JSON that is not such an array, without playing anything, and
/// [`ApiError::Replay`] for the first input the judge refuses, after playing the ones before it.
pub fn play_inputs<J: urg_gameplay::replay::KeyInput>(judge: &mut J, inputs: &str) -> Result<(), ApiError> {
    let inputs: Vec<urg_gameplay::replay::Input> = serde_json::from_str(inputs).map_err(ApiError::Inputs)?;
    Ok(urg_gameplay::replay::play(judge, &inputs)?)
}

/// The veil named `name` (`hidden`, `sudden`, `fade_out` or `fade_in`), with its ends moved to `from` and `to` where
/// they are given.
///
/// # Errors
///
/// Returns [`ApiError::UnknownVeil`] for another name.
pub fn veil(name: &str, from: Option<f64>, to: Option<f64>) -> Result<urg_playback::Veil, ApiError> {
    let veil = match name {
        "hidden" => urg_playback::Veil::HIDDEN,
        "sudden" => urg_playback::Veil::SUDDEN,
        "fade_out" => urg_playback::Veil::FADE_OUT,
        "fade_in" => urg_playback::Veil::FADE_IN,
        other => return Err(ApiError::UnknownVeil(other.to_owned())),
    };
    Ok(urg_playback::Veil {
        from: from.unwrap_or(veil.from),
        to: to.unwrap_or(veil.to),
        ..veil
    })
}

/// A practice pacer from `pace`, JSON for a [`urg_gameplay::practice::Pace`].
///
/// # Errors
///
/// Returns [`ApiError::PaceJson`] for JSON that is not a pace and [`ApiError::Pace`] for a pace that is refused.
pub fn pacer(pace: &str) -> Result<urg_gameplay::practice::Pacer, ApiError> {
    let pace = serde_json::from_str(pace).map_err(ApiError::PaceJson)?;
    Ok(urg_gameplay::practice::Pacer::new(pace)?)
}

/// The name of `change` in the JavaScript API: `same`, `faster`, `slower` or `reached`.
pub const fn change_name(change: urg_gameplay::practice::Change, before: f64) -> &'static str {
    use urg_gameplay::practice::Change;
    match change {
        Change::Same => "same",
        Change::Rate(rate) if rate > before => "faster",
        Change::Rate(_) => "slower",
        Change::Reached => "reached",
    }
}

/// Whether a run with `judgments` and `score` met each of `goals`, a JSON array of
/// [`urg_gameplay::challenge::Goal`].
///
/// # Errors
///
/// Returns [`ApiError::Goals`] for JSON that is not such an array.
pub fn check_goals<J: urg_gameplay::challenge::Graded>(
    goals: &str,
    judgments: &[J],
    score: f64,
) -> Result<Vec<bool>, ApiError> {
    let goals: Vec<urg_gameplay::challenge::Goal> = serde_json::from_str(goals).map_err(ApiError::Goals)?;
    Ok(goals.iter().map(|goal| goal.is_met(judgments, score)).collect())
}

/// An input offset suggestion as the JavaScript API returns it: `null` when there was nothing to work it out from.
///
/// # Panics
///
/// Never: a suggestion always turns into JSON.
#[must_use]
pub fn suggestion_json(suggestion: Option<urg_gameplay::calibration::Suggestion>) -> String {
    let json = suggestion.map(|suggestion| {
        serde_json::json!({
            "offset": suggestion.offset,
            "spread": suggestion.spread,
            "count": suggestion.count,
        })
    });
    serde_json::to_string(&json).expect("a suggestion turns into JSON")
}

/// A resume phase as the JavaScript API returns it: `{"phase", "position", "left"}`.
///
/// # Panics
///
/// Never: a phase always turns into JSON.
#[must_use]
pub fn phase_json(phase: urg_playback::Phase) -> String {
    let (name, position, left) = match phase {
        urg_playback::Phase::Countdown { position, left } => ("countdown", position, Some(left)),
        urg_playback::Phase::Replay { position, left } => ("replay", position, Some(left)),
        urg_playback::Phase::Judging { position } => ("judging", position, None),
    };
    serde_json::to_string(&serde_json::json!({ "phase": name, "position": position, "left": left }))
        .expect("a phase turns into JSON")
}

/// The kinds of judgment-line notes to play for the player, read from JSON such as `{"drag": true, "flick": true}`
/// (`urg_gameplay::falling::AutoKinds`, D279), or none when `json` is `None`.
///
/// # Errors
///
/// Returns [`ApiError::AutoKinds`] for JSON that is not such an object.
pub fn auto_kinds(json: Option<&str>) -> Result<urg_gameplay::falling::AutoKinds, ApiError> {
    json.map_or(Ok(urg_gameplay::falling::AutoKinds::NONE), |json| {
        serde_json::from_str(json).map_err(ApiError::AutoKinds)
    })
}

/// The grade of a slide path from its check points `points`, a JSON array of note IDs, in a play with `judgments`,
/// of a key judge or a touch judge: the name [`ring_grade_name`] gives, or `None` until every point is judged.
///
/// # Errors
///
/// Returns [`ApiError::CheckPoints`] for JSON that is not such an array.
pub fn slide_grade(
    judgments: &[urg_gameplay::falling::Judgment],
    points: &str,
) -> Result<Option<&'static str>, ApiError> {
    let points: Vec<ObjectId> = serde_json::from_str(points).map_err(ApiError::CheckPoints)?;
    Ok(urg_gameplay::falling::slide_grade(judgments, &points).map(ring_grade_name))
}

/// The share of a slide path's score that its check points `points`, a JSON array of note IDs, earned in a play
/// with `judgments`, from 0 to 1, in VISION's mixed scoring: the ends weigh `end_weight` and the other points 1
/// ([`urg_gameplay::ring::Score::add_check_points`]). `None` until every point is judged.
///
/// # Errors
///
/// Returns [`ApiError::CheckPoints`] for JSON that is not such an array.
pub fn slide_share(
    judgments: &[urg_gameplay::falling::Judgment],
    points: &str,
    end_weight: u32,
) -> Result<Option<f64>, ApiError> {
    use urg_gameplay::ring::{Kind, Score};
    let points: Vec<ObjectId> = serde_json::from_str(points).map_err(ApiError::CheckPoints)?;
    Ok(
        urg_gameplay::falling::slide_check_points(judgments, &points, end_weight).map(|points| {
            let mut score = Score::new(&[Kind::Slide]);
            score.add_check_points(Kind::Slide, &points);
            score.achievement() / 100.0
        }),
    )
}

/// What a conversion made of the source notes of one chart, as `conversion.scorePlan()` returns it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScorePlanJson {
    /// The ID of the chart, the same in the source and the converted document.
    pub chart: String,
    /// Each note of the converted chart and the source note it was made from, in the order they were made, and then
    /// each note made from several merged source notes again with each of the others.
    pub origins: Vec<(ObjectId, ObjectId)>,
    /// The Drags each slide path became.
    pub paths: Vec<PathJson>,
}

/// The Drags one path of a source slide became, in [`ScorePlanJson`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PathJson {
    /// The ID of the source slide.
    pub source: ObjectId,
    /// Which path of the slide, from 0.
    pub track: usize,
    /// The IDs of the Drags, in order along the path.
    pub points: Vec<ObjectId>,
}

/// A play scored against its source chart, as the JavaScript API returns it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SourceScoreJson {
    /// The score.
    #[serde(flatten)]
    pub score: RingScoreJson,
    /// How many judged parts of the source chart made no judged note and are left out of the score.
    pub unplayed: usize,
}

/// Scores a play of a converted chart with `judgments`, of a key judge or a touch judge, against `source`, the chart it
/// was converted from, through `plan`, JSON as [`Chart::score_plan`] gives: by source note, or with `end_weight` in the
/// mixed way, each Drag of a slide path in the combo on its own and the Drags sharing the path's score
/// ([`urg_gameplay::cross`]).
///
/// # Errors
///
/// Returns [`ApiError::ScorePlan`] for JSON that is not such a plan and the errors of [`Chart::chart`] when
/// `source` has no chart with the plan's ID.
pub fn source_score(
    source: &Chart,
    judgments: &[urg_gameplay::falling::Judgment],
    plan: &str,
    end_weight: Option<u32>,
) -> Result<SourceScoreJson, ApiError> {
    use urg_gameplay::cross::{self, Path, Scoring};
    let plan: ScorePlanJson = serde_json::from_str(plan).map_err(ApiError::ScorePlan)?;
    let chart = source.chart(Some(&plan.chart))?;
    let paths: Vec<Path<'_>> = plan
        .paths
        .iter()
        .map(|path| Path {
            source: path.source,
            track: path.track,
            points: &path.points,
        })
        .collect();
    let scoring = end_weight.map_or(Scoring::Source, |end_weight| Scoring::Mixed { end_weight });
    let played = cross::source_score(chart, &plan.origins, &paths, judgments, scoring);
    Ok(SourceScoreJson {
        score: RingScoreJson::from(&played.score),
        unplayed: played.unplayed,
    })
}

/// A play of a ring chart scored against its source judgment lines, as the JavaScript API returns it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LineSourceScoreJson {
    /// The score.
    #[serde(flatten)]
    pub score: ScoreJson,
    /// How many judged notes of the source lines made no judged ring note and are left out of the score.
    pub unplayed: usize,
}

/// Scores `judge`'s play of a ring chart converted from judgment lines against `source`, the chart it was converted
/// from, through `plan`, JSON as [`Chart::score_plan`] gives, on the 1 000 000 scale
/// ([`urg_gameplay::cross::line_source_score`]). The plan's paths are not used.
///
/// # Errors
///
/// Returns [`ApiError::ScorePlan`] for JSON that is not such a plan and the errors of [`Chart::chart`] when
/// `source` has no chart with the plan's ID.
pub fn line_source_score(
    source: &Chart,
    judge: &urg_gameplay::ring::KeyJudge,
    plan: &str,
) -> Result<LineSourceScoreJson, ApiError> {
    let plan: ScorePlanJson = serde_json::from_str(plan).map_err(ApiError::ScorePlan)?;
    let chart = source.chart(Some(&plan.chart))?;
    let played = urg_gameplay::cross::line_source_score(chart, &plan.origins, judge.judgments());
    Ok(LineSourceScoreJson {
        score: ScoreJson::from(&played.score),
        unplayed: played.unplayed,
    })
}

/// Checks the challenge `conditions`, a JSON array of [`urg_gameplay::challenge::Condition`], against `judgments`,
/// as the JavaScript API returns the result.
///
/// # Errors
///
/// Returns [`ApiError::Conditions`] for JSON that is not such an array.
pub fn check_challenge<J: urg_gameplay::challenge::Graded>(
    conditions: &str,
    judgments: &[J],
) -> Result<ChallengeJson, ApiError> {
    let conditions = serde_json::from_str(conditions).map_err(ApiError::Conditions)?;
    let challenge = urg_gameplay::challenge::Challenge::of(conditions, judgments);
    Ok(ChallengeJson {
        failure: challenge.failure(),
        judged: challenge.judged(),
        misses: challenge.misses(),
        life: challenge.life(),
    })
}

/// The mistakes of a run, judgments at or below the tier named `mistake`, as the JavaScript API returns them: the
/// latest one and the stretches where at least `count` of them fall within `window` seconds (see
/// [`urg_gameplay::practice`]).
///
/// # Errors
///
/// Returns [`ApiError::UnknownTier`] for a name that is not a tier.
pub fn find_mistakes<J: urg_gameplay::challenge::Graded>(
    judgments: &[J],
    mistake: &str,
    window: f64,
    count: usize,
) -> Result<MistakesJson, ApiError> {
    use urg_gameplay::challenge::Tier;
    let tier = match mistake {
        "critical" => Tier::Critical,
        "perfect" => Tier::Perfect,
        "great" => Tier::Great,
        "good" => Tier::Good,
        "bad" => Tier::Bad,
        "miss" => Tier::Miss,
        other => return Err(ApiError::UnknownTier(other.to_owned())),
    };
    Ok(MistakesJson {
        latest: urg_gameplay::practice::latest_mistake(judgments, tier),
        stretches: urg_gameplay::practice::dense_mistakes(judgments, tier, window, count)
            .into_iter()
            .map(|stretch| StretchJson {
                start: stretch.start,
                end: stretch.end,
                mistakes: stretch.mistakes,
            })
            .collect(),
    })
}

/// The mistakes of a run, as the JavaScript API returns them.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct MistakesJson {
    /// The song time of the latest mistake, or `None`.
    pub latest: Option<f64>,
    /// Where mistakes crowd together, in time order.
    pub stretches: Vec<StretchJson>,
}

/// A stretch where mistakes crowd together, as the JavaScript API returns it.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct StretchJson {
    /// The song time of its first mistake.
    pub start: f64,
    /// The song time of its last mistake.
    pub end: f64,
    /// How many mistakes it holds.
    pub mistakes: usize,
}

/// Where a challenge stands, as the JavaScript API returns it.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct ChallengeJson {
    /// The first failure, or `null` while the challenge holds.
    pub failure: Option<urg_gameplay::challenge::Failure>,
    /// How many judgments were checked.
    pub judged: usize,
    /// How many of them broke the combo.
    pub misses: u32,
    /// The life left, or `null` without a life bar.
    pub life: Option<f64>,
}

/// The zone of a note as the JavaScript API returns and takes it.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NoteZoneJson {
    /// The note's ID.
    pub id: ObjectId,
    /// The zone, numbered from 0 on the left, or `null` for a note that a key of any zone plays.
    pub zone: Option<usize>,
}

/// A judgment as the JavaScript API returns it.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct JudgmentJson {
    /// The note's ID.
    pub id: ObjectId,
    /// The index of the note's judgment line.
    pub line: usize,
    /// `perfect`, `good`, `bad` or `miss`.
    pub grade: &'static str,
    /// When the judgment was made, in song seconds.
    pub at: f64,
    /// How far the press was from the note in real seconds, negative when early, or `None` for a Miss.
    pub offset: Option<f64>,
}

impl From<&urg_gameplay::falling::Judgment> for JudgmentJson {
    fn from(judgment: &urg_gameplay::falling::Judgment) -> Self {
        Self {
            id: judgment.id,
            line: judgment.line,
            grade: falling_grade_name(judgment.grade),
            at: judgment.at,
            offset: judgment.offset,
        }
    }
}

/// The name of a falling grade in the JavaScript API.
pub fn falling_grade_name(grade: urg_gameplay::falling::Grade) -> &'static str {
    grade.name()
}

/// A note whose grade a simulation changed, as the JavaScript API returns it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ChangeJson {
    /// The note's ID.
    pub id: u64,
    /// For a ring judgment, `note`, `head` or `path`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<&'static str>,
    /// For a ring slide path, its index.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<usize>,
    /// The grade in the run as played, or `None` when the run never judged it.
    pub actual: Option<&'static str>,
    /// The grade in the simulation, or `None` when the simulation never judged it.
    pub simulated: Option<&'static str>,
}

/// How a simulated run differs from the run as played, as the JavaScript API returns it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ComparisonJson {
    /// Every note whose grade changed, in ID order.
    pub changes: Vec<ChangeJson>,
    /// How many grades the simulation improved.
    pub better: usize,
    /// How many grades the simulation lowered.
    pub worse: usize,
}

/// Compares the judgments of a falling run with a simulation of it, such as the same inputs under stricter windows.
pub fn compare_falling(
    actual: &[urg_gameplay::falling::Judgment],
    simulated: &[urg_gameplay::falling::Judgment],
) -> ComparisonJson {
    let comparison = urg_gameplay::simulate::falling(actual, simulated);
    ComparisonJson {
        changes: comparison
            .changes
            .iter()
            .map(|change| ChangeJson {
                id: change.key.0,
                part: None,
                path: None,
                actual: change.actual.map(falling_grade_name),
                simulated: change.simulated.map(falling_grade_name),
            })
            .collect(),
        better: comparison.better,
        worse: comparison.worse,
    }
}

/// Compares the judgments of a ring run with a simulation of it, part by part.
pub fn compare_ring(
    actual: &[urg_gameplay::ring::Judgment],
    simulated: &[urg_gameplay::ring::Judgment],
) -> ComparisonJson {
    use urg_gameplay::ring::Part;
    let comparison = urg_gameplay::simulate::ring(actual, simulated);
    ComparisonJson {
        changes: comparison
            .changes
            .iter()
            .map(|change| {
                let (id, part) = change.key;
                let (part, path) = match part {
                    Part::Note => ("note", None),
                    Part::Head => ("head", None),
                    Part::Path(index) => ("path", Some(index)),
                };
                ChangeJson {
                    id: id.0,
                    part: Some(part),
                    path,
                    actual: change.actual.map(ring_grade_name),
                    simulated: change.simulated.map(ring_grade_name),
                }
            })
            .collect(),
        better: comparison.better,
        worse: comparison.worse,
    }
}

/// A score as the JavaScript API returns it.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct ScoreJson {
    /// The score, from 0 to 1 000 000.
    pub score: u32,
    /// The accuracy, from 0 to 1.
    pub accuracy: f64,
    /// The current combo.
    pub combo: usize,
    /// The longest combo.
    pub max_combo: usize,
    /// How many notes were Perfect.
    pub perfect: usize,
    /// How many notes were Good.
    pub good: usize,
    /// How many notes were Bad.
    pub bad: usize,
    /// How many notes were missed.
    pub miss: usize,
    /// How many Goods were early.
    pub early: usize,
    /// How many Goods were late.
    pub late: usize,
    /// How the run stands: `all_perfect`, `full_combo` or `broken`.
    pub status: urg_gameplay::falling::Status,
    /// The color judgment lines take for `status`, as `[red, green, blue]`.
    pub line_color: [u8; 3],
}

impl From<&urg_gameplay::falling::Score> for ScoreJson {
    fn from(score: &urg_gameplay::falling::Score) -> Self {
        use urg_gameplay::falling::Grade;
        let (early, late) = score.early_late();
        Self {
            score: score.score(),
            accuracy: score.accuracy(),
            combo: score.combo(),
            max_combo: score.max_combo(),
            perfect: score.count(Grade::Perfect),
            good: score.count(Grade::Good),
            bad: score.count(Grade::Bad),
            miss: score.count(Grade::Miss),
            early,
            late,
            status: score.status(),
            line_color: score.status().line_color(),
        }
    }
}

/// A ring judgment as the JavaScript API returns it.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct RingJudgmentJson {
    /// The note's ID.
    pub id: ObjectId,
    /// `note` for a whole Tap, Hold, Touch or Touch Hold, `head` for a slide head and `path` for a slide path.
    pub part: &'static str,
    /// The index of the slide path, for a path.
    pub path: Option<usize>,
    /// What the part counts as: `tap`, `touch`, `hold`, `slide` or `break`.
    pub kind: &'static str,
    /// `critical_perfect`, `perfect_2`, `perfect_3`, `great_1`, `great_2`, `great_3`, `good` or `miss`.
    pub grade: &'static str,
    /// `fast`, `late`, or `None`.
    pub timing: Option<&'static str>,
    /// When the judgment was made, in song seconds.
    pub at: f64,
    /// How far the press was from the note in real seconds, negative when early, when it was pressed.
    pub offset: Option<f64>,
}

/// The name of a ring grade in the JavaScript API.
pub fn ring_grade_name(grade: urg_gameplay::ring::Grade) -> &'static str {
    grade.name()
}

impl From<&urg_gameplay::ring::Judgment> for RingJudgmentJson {
    fn from(judgment: &urg_gameplay::ring::Judgment) -> Self {
        use urg_gameplay::ring::{Kind, Part, Timing};
        let (part, path) = match judgment.part {
            Part::Note => ("note", None),
            Part::Head => ("head", None),
            Part::Path(index) => ("path", Some(index)),
        };
        Self {
            id: judgment.id,
            part,
            path,
            kind: match judgment.kind {
                Kind::Tap => "tap",
                Kind::Touch => "touch",
                Kind::Hold => "hold",
                Kind::Slide => "slide",
                Kind::Break => "break",
            },
            grade: ring_grade_name(judgment.grade),
            timing: judgment.timing.map(|timing| match timing {
                Timing::Fast => "fast",
                Timing::Late => "late",
            }),
            at: judgment.at,
            offset: judgment.offset,
        }
    }
}

/// A ring score as the JavaScript API returns it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct RingScoreJson {
    /// The achievement so far in percent, from 0 to 101.
    pub achievement: f64,
    /// The highest achievement still possible in percent.
    pub achievement_left: f64,
    /// The classic achievement in percent.
    pub classic_achievement: f64,
    /// The DX score so far.
    pub dx_score: u64,
    /// The highest DX score.
    pub max_dx_score: u64,
    /// The current combo.
    pub combo: u64,
    /// The longest combo.
    pub max_combo: u64,
    /// `sss_plus`, `sss`, `ss_plus`, `ss`, `s_plus`, `s`, `aaa`, `aa`, `a`, `bbb`, `bb`, `b`, `c` or `d`.
    pub rank: &'static str,
    /// `all_perfect_plus`, `all_perfect`, `full_combo_plus`, `full_combo` or `None`.
    pub full_combo: Option<&'static str>,
    /// How many judgments have each grade, by the names of [`RingJudgmentJson::grade`].
    pub counts: std::collections::BTreeMap<&'static str, u64>,
    /// How many Greats and Goods were early.
    pub fast: u64,
    /// How many Greats and Goods were late.
    pub late: u64,
}

/// The name of `rank` in [`RingScoreJson::rank`].
const fn rank_name(rank: urg_gameplay::ring::Rank) -> &'static str {
    rank.name()
}

/// The name of `combo` in [`RingScoreJson::full_combo`].
const fn combo_name(combo: urg_gameplay::ring::Combo) -> Option<&'static str> {
    combo.name()
}

impl From<&urg_gameplay::ring::Score> for RingScoreJson {
    fn from(score: &urg_gameplay::ring::Score) -> Self {
        use urg_gameplay::ring::Grade;
        let (fast, late) = score.fast_late();
        Self {
            achievement: score.achievement(),
            achievement_left: score.achievement_left(),
            classic_achievement: score.classic_achievement(),
            dx_score: score.dx_score(),
            max_dx_score: score.max_dx_score(),
            combo: score.combo(),
            max_combo: score.max_combo(),
            rank: rank_name(score.rank()),
            full_combo: combo_name(score.full_combo()),
            counts: Grade::ALL
                .iter()
                .map(|&grade| (ring_grade_name(grade), score.count(grade)))
                .collect(),
            fast,
            late,
        }
    }
}

/// The edits that turn `before` into `after`, two versions of a chart. Ring notes are matched by ID and notes new
/// in `after` are added; changed ring speed changes are replaced as a whole; lines and line notes are matched by
/// position, as transforms keep them in order.
fn changed_edits(before: &urg_urc::Chart, after: &urg_urc::Chart) -> Vec<Edit> {
    let chart = || after.id.clone();
    let mut edits = Vec::new();
    if let (Some(before), Some(after)) = (&before.ring, &after.ring) {
        let old: BTreeMap<_, _> = before.notes.iter().map(|note| (note.id, note)).collect();
        let kept: BTreeSet<_> = after.notes.iter().map(|note| note.id).collect();
        for note in &before.notes {
            if !kept.contains(&note.id) {
                edits.push(Edit::RemoveRingNote {
                    chart: chart(),
                    id: note.id,
                });
            }
        }
        for note in &after.notes {
            match old.get(&note.id) {
                Some(old) if *old == note => {}
                Some(_) => edits.push(Edit::UpdateRingNote {
                    chart: chart(),
                    note: note.clone(),
                }),
                None => edits.push(Edit::AddRingNote {
                    chart: chart(),
                    note: note.clone(),
                }),
            }
        }
        if before.speed_changes != after.speed_changes {
            edits.push(Edit::SetSpeedChanges {
                chart: chart(),
                speed_changes: after.speed_changes.clone(),
            });
        }
    }
    if let (Some(before), Some(after)) = (&before.lines, &after.lines) {
        for (old, new) in before.lines.iter().zip(&after.lines) {
            let (mut old_line, mut new_line) = (old.clone(), new.clone());
            old_line.notes.clear();
            new_line.notes.clear();
            if old_line != new_line {
                edits.push(Edit::UpdateLine {
                    chart: chart(),
                    line: new_line,
                });
            }
            for (old, new) in old.notes.iter().zip(&new.notes) {
                if old != new {
                    edits.push(Edit::UpdateLineNote {
                        chart: chart(),
                        note: new.clone(),
                    });
                }
            }
        }
    }
    edits
}

/// A bookmark as JSON: its song position in seconds and its label, which may be left out when empty.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BookmarkJson {
    /// The song position in seconds.
    pub position: f64,
    /// The name the player gave it.
    #[serde(default)]
    pub label: String,
}

impl From<&urg_playback::Bookmark> for BookmarkJson {
    fn from(mark: &urg_playback::Bookmark) -> Self {
        Self {
            position: mark.position,
            label: mark.label.clone(),
        }
    }
}

/// Bookmarks read back from a JSON array of [`BookmarkJson`], in any order.
///
/// # Errors
///
/// Returns [`ApiError::Bookmarks`] for JSON that is not such an array and [`ApiError::Playback`] for a position
/// that is not a finite number.
pub fn bookmarks_from_json(json: &str) -> Result<urg_playback::Bookmarks, ApiError> {
    let list: Vec<BookmarkJson> = serde_json::from_str(json).map_err(ApiError::Bookmarks)?;
    Ok(urg_playback::Bookmarks::from_list(list.into_iter().map(|mark| {
        urg_playback::Bookmark {
            position: mark.position,
            label: mark.label,
        }
    }))?)
}

/// Bookmarks as a JSON array of [`BookmarkJson`], in order of position.
pub fn bookmarks_json(marks: &[urg_playback::Bookmark]) -> String {
    let list: Vec<BookmarkJson> = marks.iter().map(BookmarkJson::from).collect();
    serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_owned())
}

/// What `checkMods` says of a combination of mods.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ModCheckJson {
    /// Every pair of mods that cannot be on together.
    pub conflicts: Vec<urg_gameplay::mods::Conflict>,
    /// The places of the mods that keep a run out of the personal best.
    pub blockers: Vec<usize>,
    /// Whether a run with these mods counts toward the personal best: no blockers.
    pub counts_for_best: bool,
    /// The category of each mod, in list order.
    pub categories: Vec<urg_gameplay::mods::Category>,
    /// The kinds of judgment-line notes the mods play for the player, as `urg_gameplay::mods::auto_kinds` gives,
    /// to pass to `keyJudge` (D281).
    pub auto_kinds: urg_gameplay::falling::AutoKinds,
    /// Whether the mods complete ring slide paths for the player, as `urg_gameplay::mods::plays_slides` says.
    pub plays_slides: bool,
    /// Whether the mods play ring Touches for the player, as `urg_gameplay::mods::plays_touches` says (D283).
    pub plays_touches: bool,
}

/// The cards of `cards`, a JSON array of library cards, that `query`, a JSON library query, finds in the play
/// history `history`, in its order.
///
/// # Errors
///
/// Returns [`ApiError::Library`] for JSON that is not such cards or such a query.
pub fn search_library(
    cards: &str,
    query: &str,
    history: &urg_gameplay::history::History,
) -> Result<Vec<urg_library::Hit>, ApiError> {
    let cards: Vec<urg_library::Card> = serde_json::from_str(cards).map_err(ApiError::Library)?;
    let query: urg_library::Query = serde_json::from_str(query).map_err(ApiError::Library)?;
    Ok(urg_library::search(&cards, history, &query))
}

/// Key bindings from a preset name, `ring_letters`, `ring_numpad`, `full_screen` or `zones:N` for N zones, or from a
/// saved JSON array of bindings.
///
/// # Errors
///
/// Returns [`ApiError::KeyBindings`] for anything else.
pub fn key_bindings(preset: &str) -> Result<urg_input::Bindings, ApiError> {
    use urg_input::Bindings;
    let preset = preset.trim();
    if preset.starts_with('[') {
        let list = serde_json::from_str(preset).map_err(|error| ApiError::KeyBindings(error.to_string()))?;
        return Ok(Bindings::from_list(list));
    }
    match preset {
        "ring_letters" => Ok(Bindings::ring_letters()),
        "ring_numpad" => Ok(Bindings::ring_numpad()),
        "full_screen" => Ok(Bindings::full_screen()),
        _ => preset
            .strip_prefix("zones:")
            .and_then(|count| count.parse::<u16>().ok())
            .filter(|count| (1..=urg_input::MAX_PRESET_ZONES).contains(count))
            .map(Bindings::zones)
            .ok_or_else(|| ApiError::KeyBindings(format!("`{preset}` is not a preset"))),
    }
}

/// The keys of the saved files of `files`, a JSON array, to delete under `policy` at `now`, in milliseconds since
/// the Unix epoch. `policy` is JSON for a policy, or `replay` or `video` (with the quotes) for the default one.
///
/// # Errors
///
/// Returns [`ApiError::Cleanup`] for JSON that is not such files or such a policy.
pub fn plan_cleanup(files: &str, policy: &str, now: i64) -> Result<Vec<String>, ApiError> {
    use urg_gameplay::retention::{Kind, Policy, Saved};
    let files: Vec<Saved> = serde_json::from_str(files).map_err(ApiError::Cleanup)?;
    let policy = match serde_json::from_str::<Kind>(policy) {
        Ok(kind) => Policy::default_for(kind),
        Err(_) => serde_json::from_str::<Policy>(policy).map_err(ApiError::Cleanup)?,
    };
    Ok(urg_gameplay::retention::plan(&files, &policy, now))
}

/// The plan for a backup with the ID `id` at `now` of the data files `files` in `categories`, adding to the backups
/// of `chain`: a full backup when it is an empty array. Each argument but the ID is JSON.
///
/// # Errors
///
/// Returns [`ApiError::BackupData`] for JSON that is not such files, categories or manifests, and
/// [`ApiError::Backup`] when `urg_storage::backup::plan_backup` refuses them.
pub fn plan_backup(
    id: &str,
    now: i64,
    files: &str,
    categories: &str,
    chain: &str,
) -> Result<urg_storage::backup::Plan, ApiError> {
    use urg_storage::backup::{Category, Entry, Manifest};
    let files: Vec<Entry> = serde_json::from_str(files).map_err(ApiError::BackupData)?;
    let categories: Vec<Category> = serde_json::from_str(categories).map_err(ApiError::BackupData)?;
    let chain: Vec<Manifest> = serde_json::from_str(chain).map_err(ApiError::BackupData)?;
    Ok(urg_storage::backup::plan_backup(id, now, &files, &categories, &chain)?)
}

/// The positions in `entries`, a JSON array of log entries, of those `filter`, a JSON log filter, shows.
///
/// # Errors
///
/// Returns [`ApiError::Log`] for JSON that is not such entries or filter.
pub fn filter_log(entries: &str, filter: &str) -> Result<Vec<usize>, ApiError> {
    let entries: Vec<urg_logging::Entry> = serde_json::from_str(entries).map_err(ApiError::Log)?;
    let filter: urg_logging::Filter = serde_json::from_str(filter).map_err(ApiError::Log)?;
    Ok(entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| filter.matches(entry))
        .map(|(index, _)| index)
        .collect())
}

/// A redactor that also hides each of `hidden`, a JSON array of `{"text", "label"}`.
fn redactor(hidden: &str) -> Result<urg_logging::Redactor, ApiError> {
    #[derive(serde::Deserialize)]
    struct Hidden {
        text: String,
        label: String,
    }
    let hidden: Vec<Hidden> = serde_json::from_str(hidden).map_err(ApiError::Log)?;
    let mut redactor = urg_logging::Redactor::new();
    for item in &hidden {
        redactor.hide(&item.text, &item.label);
    }
    Ok(redactor)
}

/// `text` with user names in paths, e-mail addresses and secret values hidden, and each of `hidden`, a JSON
/// array of `{"text", "label"}`, shown as `<label>`.
///
/// # Errors
///
/// Returns [`ApiError::Log`] for JSON that is not such an array.
pub fn redact_log(text: &str, hidden: &str) -> Result<String, ApiError> {
    Ok(redactor(hidden)?.redact(text))
}

/// A crash or diagnostic report as the player previews it before exporting or uploading (D142): redacted as
/// [`redact_log`] redacts, with each of `hidden` hidden, and without the `removed` parts.
///
/// # Errors
///
/// Returns [`ApiError::Log`] when the report, `hidden` or `removed` is not JSON as
/// [`urg_logging::report::Report`], [`redact_log`] and a list of [`urg_logging::report::Part`].
pub fn preview_report(
    report: &str,
    hidden: Option<&str>,
    removed: Option<&str>,
) -> Result<urg_logging::report::Report, ApiError> {
    let report: urg_logging::report::Report = serde_json::from_str(report).map_err(ApiError::Log)?;
    let redactor = redactor(hidden.unwrap_or("[]"))?;
    let removed: Vec<urg_logging::report::Part> =
        serde_json::from_str(removed.unwrap_or("[]")).map_err(ApiError::Log)?;
    Ok(report.redacted(&redactor).without(&removed))
}

/// The names of the log files and crash reports of `files`, a JSON array, to delete at `now` under `retention`, a
/// JSON policy, or the default policy without it.
///
/// # Errors
///
/// Returns [`ApiError::Log`] for JSON that is not such files or policy.
pub fn plan_log_cleanup(files: &str, now: i64, retention: Option<&str>) -> Result<Vec<String>, ApiError> {
    let files: Vec<urg_logging::retention::File> = serde_json::from_str(files).map_err(ApiError::Log)?;
    let retention = match retention {
        Some(retention) => serde_json::from_str(retention).map_err(ApiError::Log)?,
        None => urg_logging::retention::Retention::default(),
    };
    Ok(urg_logging::retention::plan(&files, now, &retention))
}

/// What to use on a device for the player's choices (`urg_platform::fallback`, D141).
///
/// # Errors
///
/// [`ApiError::Fallback`] when `device` or `choices` is not JSON as [`urg_platform::fallback::Capabilities`] and
/// [`urg_platform::fallback::Choices`].
pub fn plan_fallbacks(device: &str, choices: &str) -> Result<urg_platform::fallback::Plan, ApiError> {
    let device = serde_json::from_str(device).map_err(ApiError::Fallback)?;
    let choices = serde_json::from_str(choices).map_err(ApiError::Fallback)?;
    Ok(urg_platform::fallback::plan(&device, &choices))
}

fn consent(saved: Option<&str>) -> Result<urg_logging::statistics::Consent, ApiError> {
    saved.map_or(Ok(urg_logging::statistics::Consent::default()), |saved| {
        serde_json::from_str(saved).map_err(ApiError::StatisticsData)
    })
}

/// The statistics consent after the player answered `answer` at `now` (`urg_logging::statistics`, D145), from the
/// one saved as JSON or a new one.
///
/// # Errors
///
/// [`ApiError::StatisticsData`] for a saved consent that is not such JSON.
pub fn answer_statistics_prompt(
    saved: Option<&str>,
    answer: Option<bool>,
    now: i64,
) -> Result<urg_logging::statistics::Consent, ApiError> {
    let mut consent = consent(saved)?;
    consent.answer(answer, now);
    Ok(consent)
}

/// Whether statistics may be collected and sent under the saved consent (D145).
///
/// # Errors
///
/// [`ApiError::StatisticsData`] for a saved consent that is not such JSON.
pub fn statistics_allowed(saved: Option<&str>, is_offline: bool) -> Result<bool, ApiError> {
    Ok(urg_logging::statistics::may_send(&consent(saved)?, is_offline))
}

/// Checks that a statistics sample holds only what statistics may hold (D145).
///
/// # Errors
///
/// [`ApiError::StatisticsData`] for a sample that is not such JSON, and [`ApiError::Statistics`] for one that
/// holds something else.
pub fn check_statistics(sample: &str) -> Result<(), ApiError> {
    let sample: urg_logging::statistics::Sample = serde_json::from_str(sample).map_err(ApiError::StatisticsData)?;
    Ok(sample.check()?)
}

/// Where each skin component's resources come from (`urg_resources::skin`, D150): `chart` is a JSON array of the
/// components the chart has resources for, `preset` the player's preset, `packs` the installed packs by ID, and
/// `priority` the resource priority, the chart first without it.
///
/// # Errors
///
/// [`ApiError::Skin`] for JSON that is not as these take it.
pub fn resolve_skin(
    chart: &str,
    preset: Option<&str>,
    packs: &str,
    priority: Option<&str>,
) -> Result<std::collections::BTreeMap<urg_resources::skin::Component, urg_resources::skin::Choice>, ApiError> {
    let chart = serde_json::from_str(chart).map_err(ApiError::Skin)?;
    let preset: Option<urg_resources::skin::Preset> =
        preset.map(serde_json::from_str).transpose().map_err(ApiError::Skin)?;
    let packs = serde_json::from_str(packs).map_err(ApiError::Skin)?;
    let priority = priority
        .map(serde_json::from_str)
        .transpose()
        .map_err(ApiError::Skin)?
        .unwrap_or_default();
    Ok(urg_resources::skin::resolve(&chart, preset.as_ref(), &packs, &priority))
}

/// The name of the preset for a chart played on `playfield` under `assignments`, or `None` for the built-in skin
/// (D150).
///
/// # Errors
///
/// [`ApiError::Skin`] for assignments that are not such JSON.
pub fn skin_preset_for(assignments: &str, chart: Option<&str>, playfield: &str) -> Result<Option<String>, ApiError> {
    let assignments: urg_resources::skin::Assignments = serde_json::from_str(assignments).map_err(ApiError::Skin)?;
    Ok(assignments.preset_for(chart, playfield).map(str::to_owned))
}

/// The directories to use (`urg_storage::dirs`, D151), from the platform's defaults, the player's settings (none
/// without them) and the program's directory, which portable mode needs.
///
/// # Errors
///
/// [`ApiError::DirectoryData`] for JSON that is not defaults or settings, and [`ApiError::Directories`] for
/// directories that cannot be used.
pub fn directory_layout(
    defaults: &str,
    settings: Option<&str>,
    program: Option<&str>,
) -> Result<urg_storage::dirs::Layout, ApiError> {
    let defaults = serde_json::from_str(defaults).map_err(ApiError::DirectoryData)?;
    let settings = settings
        .map(serde_json::from_str)
        .transpose()
        .map_err(ApiError::DirectoryData)?
        .unwrap_or_default();
    Ok(urg_storage::dirs::layout(&defaults, &settings, program)?)
}

/// The directories to move from the `old` layout to the `new` one (D151).
///
/// # Errors
///
/// [`ApiError::DirectoryData`] for JSON that is not a layout.
pub fn directory_moves(old: &str, new: &str) -> Result<Vec<urg_storage::dirs::Move>, ApiError> {
    let old = serde_json::from_str(old).map_err(ApiError::DirectoryData)?;
    let new = serde_json::from_str(new).map_err(ApiError::DirectoryData)?;
    Ok(urg_storage::dirs::moves(&old, &new))
}

fn audio_limits(limits: Option<&str>) -> Result<urg_audio::loading::Limits, ApiError> {
    Ok(limits
        .map(serde_json::from_str)
        .transpose()
        .map_err(ApiError::Audio)?
        .unwrap_or_default())
}

/// How to load `sound` for `use_` (`urg_audio::loading`, D152).
///
/// # Errors
///
/// [`ApiError::Audio`] for a use, sound or limits that are not as described.
pub fn audio_loading(use_: &str, sound: &str, limits: Option<&str>) -> Result<urg_audio::loading::Strategy, ApiError> {
    let use_ = serde_json::from_value(serde_json::Value::String(use_.to_owned())).map_err(ApiError::Audio)?;
    let sound = serde_json::from_str(sound).map_err(ApiError::Audio)?;
    Ok(urg_audio::loading::choose(use_, &sound, &audio_limits(limits)?))
}

/// The first and last chunk holding `start` to `end` seconds with `margin` on each side (D152), or `None` for an
/// empty range.
///
/// # Errors
///
/// [`ApiError::Audio`] for a sound or limits that are not such JSON.
pub fn audio_chunks(
    sound: &str,
    start: f64,
    end: f64,
    margin: f64,
    limits: Option<&str>,
) -> Result<Option<[u64; 2]>, ApiError> {
    let sound = serde_json::from_str(sound).map_err(ApiError::Audio)?;
    let chunks = urg_audio::loading::chunks(&sound, start, end, margin, &audio_limits(limits)?);
    Ok(chunks.map(|range| [*range.start(), *range.end()]))
}

/// What the audio engine has to do for a speed (`urg_audio::speed`, D152).
///
/// # Errors
///
/// [`ApiError::Audio`] for a speed that is not such JSON and [`ApiError::Speed`] for one out of range.
pub fn audio_processing(speed: &str) -> Result<urg_audio::speed::Processing, ApiError> {
    let speed: urg_audio::speed::Speed = serde_json::from_str(speed).map_err(ApiError::Audio)?;
    Ok(speed.processing()?)
}

/// The cache name for audio rendered ahead at a speed, or `None` when it needs no processing (D152).
///
/// # Errors
///
/// [`ApiError::Audio`] for a speed that is not such JSON.
pub fn audio_cache_key(speed: &str) -> Result<Option<String>, ApiError> {
    let speed: urg_audio::speed::Speed = serde_json::from_str(speed).map_err(ApiError::Audio)?;
    Ok(speed.cache_key())
}

/// The output device to play on and the settings to open it with (`urg_audio::devices`, D153), or `None` when no
/// device is connected.
///
/// # Errors
///
/// [`ApiError::Audio`] for settings or devices that are not such JSON.
pub fn select_audio_output(
    settings: Option<&str>,
    outputs: &str,
) -> Result<Option<urg_audio::devices::Selection>, ApiError> {
    let settings: urg_audio::devices::Settings = settings
        .map(serde_json::from_str)
        .transpose()
        .map_err(ApiError::Audio)?
        .unwrap_or_default();
    let outputs: Vec<urg_audio::devices::Output> = serde_json::from_str(outputs).map_err(ApiError::Audio)?;
    Ok(urg_audio::devices::select(&settings, &outputs))
}

/// A device profile with its defaults filled in, if its values can be used (D153).
///
/// # Errors
///
/// [`ApiError::Audio`] for JSON that is not a profile and [`ApiError::AudioProfile`] for a value out of range.
pub fn check_audio_profile(profile: &str) -> Result<urg_audio::devices::Profile, ApiError> {
    let profile: urg_audio::devices::Profile = serde_json::from_str(profile).map_err(ApiError::Audio)?;
    Ok(profile.check()?)
}

/// The point of a video for a song time (`urg_video::sync`, D154).
///
/// # Errors
///
/// [`ApiError::Video`] for a clip that is not such JSON.
pub fn video_frame_at(clip: &str, song_time: f64) -> Result<urg_video::sync::Frame, ApiError> {
    let clip: urg_video::sync::Clip = serde_json::from_str(clip).map_err(ApiError::Video)?;
    Ok(clip.frame_at(song_time))
}

/// What to do with a decoded frame stamped `frame` when the video should be at `target` (D154).
///
/// # Errors
///
/// [`ApiError::Video`] for thresholds that are not such JSON.
pub fn video_action(
    frame: f64,
    target: f64,
    frame_duration: f64,
    thresholds: Option<&str>,
) -> Result<urg_video::sync::Action, ApiError> {
    let thresholds = thresholds
        .map(serde_json::from_str)
        .transpose()
        .map_err(ApiError::Video)?
        .unwrap_or_default();
    Ok(urg_video::sync::action(frame, target, frame_duration, &thresholds))
}

/// Which enabled plugins load, in what order, and why the others stay unloaded (`urg_plugin`, D155).
///
/// # Errors
///
/// [`ApiError::Plugin`] for a list that is not such JSON and [`ApiError::PluginApi`] for a bad API version.
pub fn plugin_load_order(installed: &str, api: Option<&str>) -> Result<urg_plugin::LoadOrder, ApiError> {
    let installed: Vec<urg_plugin::Installed> = serde_json::from_str(installed).map_err(ApiError::Plugin)?;
    Ok(urg_plugin::load_order(&installed, &plugin_api(api)?))
}

/// The update for the installed plugin `id` from the releases its source offers (`urg_plugin::versions`, D156).
///
/// # Errors
///
/// [`ApiError::Plugin`] for a list that is not such JSON and [`ApiError::PluginApi`] for a bad API version.
pub fn plugin_update(
    id: &str,
    installed: &str,
    releases: &str,
    api: Option<&str>,
) -> Result<urg_plugin::versions::Update, ApiError> {
    let installed: Vec<urg_plugin::Installed> = serde_json::from_str(installed).map_err(ApiError::Plugin)?;
    let releases: Vec<urg_plugin::versions::Release> = serde_json::from_str(releases).map_err(ApiError::Plugin)?;
    Ok(urg_plugin::versions::update(
        id,
        &installed,
        &releases,
        &plugin_api(api)?,
    ))
}

/// What a plugin package holds and what of it loads on one platform (D207).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PluginPackageView {
    /// Its description and files.
    pub contents: urg_plugin::package::Contents,
    /// What is wrong with it; none for one that can be installed.
    pub problems: Vec<urg_plugin::package::Problem>,
    /// The entry points to load on the platform, in order.
    pub load: Vec<urg_plugin::package::Entry>,
}

/// Reads the `.urp` package `bytes` without unpacking it, and picks what loads on `platform`, the web when left
/// out (D207). Native libraries never load on the web.
///
/// # Errors
///
/// [`ApiError::PluginPackage`] for bytes that are not a plugin package or one larger than the default limits.
pub fn read_plugin_package(bytes: &[u8], platform: Option<&str>) -> Result<PluginPackageView, ApiError> {
    use urg_plugin::package;
    let contents = package::read_archive(std::io::Cursor::new(bytes), package::Limits::default())?;
    let platform = platform.unwrap_or(package::WEB);
    Ok(PluginPackageView {
        problems: contents.check(),
        load: contents.entries_for(platform, true).into_iter().cloned().collect(),
        contents,
    })
}

/// What differs between two versions of a project, and how many items were added, removed and changed
/// (`urg_editor::compare`, D171).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VersionChanges {
    /// The differences, sorted by item.
    pub differences: Vec<urg_editor::compare::Difference>,
    /// How many items were added, removed and changed.
    pub counts: urg_editor::compare::Counts,
}

/// Compares two saved versions of the same project, URC JSON text, matching notes and lines by their object IDs
/// (`urg_editor::compare`, D171).
///
/// # Errors
///
/// [`ApiError::Package`] for a version that is not a URC document.
pub fn compare_versions(older: &str, newer: &str) -> Result<VersionChanges, ApiError> {
    let older = urg_urc::package::parse_document(older.as_bytes())?;
    let newer = urg_urc::package::parse_document(newer.as_bytes())?;
    let differences = urg_editor::compare::compare(&older, &newer);
    let counts = urg_editor::compare::count(&differences);
    Ok(VersionChanges { differences, counts })
}

/// A mapped note after syncing it with a new mapping result, and what happened to the attributes that changed or
/// conflict (`urg_editor::sync`, D170).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SyncedNote {
    /// The note after the sync.
    pub link: urg_editor::sync::Link<serde_json::Value>,
    /// The attributes that changed or conflict, by name.
    pub outcomes: std::collections::BTreeMap<String, urg_editor::sync::Outcome<serde_json::Value>>,
}

/// Syncs the mapped note `link`, JSON `{attributes: {name: {synced, value}}, is_unlinked}`, with the mapping result
/// `mapped`, JSON `{name: value}` (`urg_editor::sync`, D170). Values can be any JSON.
///
/// # Errors
///
/// [`ApiError::Sync`] for a note or a mapping result that is not such JSON.
pub fn sync_note(link: &str, mapped: &str) -> Result<SyncedNote, ApiError> {
    let mut link: urg_editor::sync::Link<serde_json::Value> = serde_json::from_str(link).map_err(ApiError::Sync)?;
    let mapped: std::collections::BTreeMap<String, serde_json::Value> =
        serde_json::from_str(mapped).map_err(ApiError::Sync)?;
    let outcomes = link.sync(mapped);
    Ok(SyncedNote { link, outcomes })
}

/// Settles the conflict on the attribute `name` of the mapped note `link` with the mapping result `mapped`, JSON,
/// keeping the adjustment (`resolution` `keep_manual`) or regenerating it (`regenerate`), or with `resolution`
/// `restore` drops the adjustment and ignores `mapped` (`urg_editor::sync`, D170). An attribute the note does not
/// have leaves it as it is.
///
/// # Errors
///
/// [`ApiError::Sync`] for a note, a value or a resolution that is not such JSON.
pub fn resolve_note(
    link: &str,
    name: &str,
    mapped: &str,
    resolution: &str,
) -> Result<urg_editor::sync::Link<serde_json::Value>, ApiError> {
    let mut link: urg_editor::sync::Link<serde_json::Value> = serde_json::from_str(link).map_err(ApiError::Sync)?;
    if resolution == "restore" {
        link.restore(name);
    } else {
        let resolution =
            serde_json::from_value(serde_json::Value::String(resolution.to_owned())).map_err(ApiError::Sync)?;
        let mapped = serde_json::from_str(mapped).map_err(ApiError::Sync)?;
        link.resolve(name, mapped, resolution);
    }
    Ok(link)
}

/// Reads the version, channel and releases that the update functions take.
fn update_input(
    current: &str,
    channel: &str,
    releases: &str,
) -> Result<
    (
        urg_plugin::Version,
        urg_platform::updates::Channel,
        Vec<urg_platform::updates::Release>,
    ),
    ApiError,
> {
    let text = |text: &str| serde_json::Value::String(text.to_owned());
    let current = serde_json::from_value(text(current)).map_err(ApiError::Update)?;
    let channel = serde_json::from_value(text(channel)).map_err(ApiError::Update)?;
    let releases = serde_json::from_str(releases).map_err(ApiError::Update)?;
    Ok((current, channel, releases))
}

/// Whether the client version `current` is offered an update on `channel` (`stable`, `preview` or `nightly`) among
/// `releases`, a JSON array of `{version, is_withdrawn}`, with `skipped` the version the player chose to skip
/// (`urg_platform::updates`, D198).
///
/// # Errors
///
/// [`ApiError::Update`] for a version, channel or releases that cannot be read.
pub fn check_update(
    current: &str,
    channel: &str,
    releases: &str,
    skipped: Option<&str>,
) -> Result<urg_platform::updates::Check, ApiError> {
    let (current, channel, releases) = update_input(current, channel, releases)?;
    let skipped = skipped
        .map(|skipped| serde_json::from_value(serde_json::Value::String(skipped.to_owned())))
        .transpose()
        .map_err(ApiError::Update)?;
    Ok(urg_platform::updates::check(
        &current,
        channel,
        &releases,
        skipped.as_ref(),
    ))
}

/// The versions older than `current` on `channel` that the player can go back to, newest first (D198).
///
/// # Errors
///
/// [`ApiError::Update`] for a version, channel or releases that cannot be read.
pub fn update_rollbacks(
    current: &str,
    channel: &str,
    releases: &str,
) -> Result<Vec<urg_platform::updates::Rollback>, ApiError> {
    let (current, channel, releases) = update_input(current, channel, releases)?;
    Ok(urg_platform::updates::rollbacks(&current, channel, &releases))
}

/// The page URG opens on under the start page `setting` (`library`, `online`, `recent`, `editor` or `last`) and
/// what the host knows, JSON `{last, is_first_launch, is_library_empty, is_offline}` (`urg_platform::start`, D168).
///
/// # Errors
///
/// [`ApiError::Start`] for a setting or a context that is not such JSON.
pub fn start_page(setting: &str, context: &str) -> Result<urg_platform::start::Start, ApiError> {
    let setting = serde_json::from_value(serde_json::Value::String(setting.to_owned())).map_err(ApiError::Start)?;
    let context = serde_json::from_str(context).map_err(ApiError::Start)?;
    Ok(urg_platform::start::start(setting, &context))
}

/// What taking the library `entry`, JSON `{id, mode, path, original}`, out of the library (`action` `unlist`) or
/// deleting its files (`delete`) does (`urg_storage::removal`, D167).
///
/// # Errors
///
/// [`ApiError::Removal`] for an entry or an action that is not such JSON.
pub fn plan_removal(entry: &str, action: &str) -> Result<urg_storage::removal::Plan, ApiError> {
    let entry = serde_json::from_str(entry).map_err(ApiError::Removal)?;
    let action = serde_json::from_value(serde_json::Value::String(action.to_owned())).map_err(ApiError::Removal)?;
    Ok(urg_storage::removal::plan(&entry, action))
}

/// The control the focus moves to from `current` in `direction` (`up`, `down`, `left` or `right`) among `controls`,
/// a JSON array of `{id, rect: {x, y, width, height}, is_enabled}` (`urg_input::focus`, D165).
///
/// # Errors
///
/// [`ApiError::Focus`] for controls or a direction that are not such JSON.
pub fn focus_step(controls: &str, current: &str, direction: &str) -> Result<Option<String>, ApiError> {
    let controls: Vec<urg_input::focus::Control> = serde_json::from_str(controls).map_err(ApiError::Focus)?;
    let direction = serde_json::from_value(serde_json::Value::String(direction.to_owned())).map_err(ApiError::Focus)?;
    Ok(urg_input::focus::step(&controls, current, direction).map(str::to_owned))
}

/// What a screen reader or a finger would trip on among `controls`, as `focus_step` takes them with an optional
/// `role` and `label` each (`urg_input::focus::check`, D166).
///
/// # Errors
///
/// [`ApiError::Focus`] for controls that are not such JSON.
pub fn check_controls(controls: &str) -> Result<Vec<urg_input::focus::Problem>, ApiError> {
    let controls: Vec<urg_input::focus::Control> = serde_json::from_str(controls).map_err(ApiError::Focus)?;
    Ok(urg_input::focus::check(&controls))
}

/// The IDs of the enabled `controls`, as `focus_step` takes them, in reading order (`urg_input::focus`, D165).
///
/// # Errors
///
/// [`ApiError::Focus`] for controls that are not such JSON.
pub fn tab_order(controls: &str) -> Result<Vec<String>, ApiError> {
    let controls: Vec<urg_input::focus::Control> = serde_json::from_str(controls).map_err(ApiError::Focus)?;
    Ok(urg_input::focus::tab_order(&controls)
        .into_iter()
        .map(str::to_owned)
        .collect())
}

/// What makes the interface shortcuts `shortcuts`, or the defaults without them, confusing or leaves a device stuck,
/// with the play keys `bindings` as [`key_bindings`] reads them (`urg_input::shortcuts`, D159).
///
/// # Errors
///
/// [`ApiError::Shortcuts`] for shortcuts that are not such JSON and [`ApiError::KeyBindings`] for bad bindings.
pub fn check_shortcuts(
    shortcuts: Option<&str>,
    bindings: &str,
) -> Result<Vec<urg_input::shortcuts::Problem>, ApiError> {
    let shortcuts = shortcuts
        .map(serde_json::from_str)
        .transpose()
        .map_err(ApiError::Shortcuts)?
        .unwrap_or_else(urg_input::shortcuts::Shortcuts::defaults);
    Ok(urg_input::shortcuts::check(&shortcuts, &key_bindings(bindings)?))
}

/// The interface language and where its missing strings come from (D162).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LanguageJson {
    /// The language to show, as the available list writes it.
    pub language: String,
    /// Where strings missing from it come from, in order.
    pub fallbacks: Vec<String>,
}

/// The interface language from the player's choice and the system's `preferred` languages among the `available`
/// translations, both JSON arrays of tags (`urg_platform::locale`, D162).
///
/// # Errors
///
/// [`ApiError::Languages`] for lists that are not JSON arrays of strings.
pub fn choose_language(chosen: Option<&str>, preferred: &str, available: &str) -> Result<LanguageJson, ApiError> {
    let preferred: Vec<String> = serde_json::from_str(preferred).map_err(ApiError::Languages)?;
    let available: Vec<String> = serde_json::from_str(available).map_err(ApiError::Languages)?;
    let preferred: Vec<&str> = preferred.iter().map(String::as_str).collect();
    let available: Vec<&str> = available.iter().map(String::as_str).collect();
    let language = urg_platform::locale::choose(chosen, &preferred, &available);
    Ok(LanguageJson {
        language: language.to_owned(),
        fallbacks: urg_platform::locale::fallbacks(language, &available)
            .into_iter()
            .map(str::to_owned)
            .collect(),
    })
}

/// Which effects accessibility settings allow and which settings are out of range (D161).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct AccessibilityJson {
    /// Whether each effect may be shown.
    pub effects: BTreeMap<urg_platform::accessibility::Effect, bool>,
    /// The settings out of range.
    pub problems: Vec<urg_platform::accessibility::Problem>,
}

/// Reads accessibility settings, the defaults for what they leave out (`urg_platform::accessibility`, D161).
///
/// # Errors
///
/// [`ApiError::Accessibility`] for settings that are not such JSON.
pub fn accessibility(settings: &str) -> Result<AccessibilityJson, ApiError> {
    let settings: urg_platform::accessibility::Settings =
        serde_json::from_str(settings).map_err(ApiError::Accessibility)?;
    Ok(AccessibilityJson {
        effects: settings.comfort.effects(),
        problems: settings.check(),
    })
}

/// A color-blind-friendly note palette by play style, `ring` or `falling` (`urg_resources::colors`, D160).
///
/// # Errors
///
/// [`ApiError::NoteColors`] for another name.
pub fn note_palette(style: &str) -> Result<urg_resources::colors::Palette, ApiError> {
    match style {
        "ring" => Ok(urg_resources::colors::Palette::ring()),
        "falling" => Ok(urg_resources::colors::Palette::falling()),
        _ => Err(ApiError::NoteColors(format!("`{style}` is neither ring nor falling"))),
    }
}

/// Note colors in `palette` that are hard to see on `background` (`#RRGGBB`) or to tell apart with some color
/// vision (D160).
///
/// # Errors
///
/// [`ApiError::NoteColors`] for a palette that is not such JSON or a background that is not `#RRGGBB`.
pub fn check_note_colors(palette: &str, background: &str) -> Result<Vec<urg_resources::colors::Problem>, ApiError> {
    use urg_resources::colors::{Palette, Rgb, check};
    let palette: Palette = serde_json::from_str(palette).map_err(|error| ApiError::NoteColors(error.to_string()))?;
    let background = Rgb::from_hex(background)
        .ok_or_else(|| ApiError::NoteColors(format!("`{background}` is not a #RRGGBB color")))?;
    Ok(check(&palette, background))
}

/// What a theme comes to on this device (`urg_resources::theme`, D182).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ThemeView {
    /// The brightness shown.
    pub shade: urg_resources::theme::Shade,
    /// The color panels are drawn on.
    pub surface: urg_resources::colors::Rgb,
    /// The accent, readable on the surface.
    pub accent: urg_resources::colors::Rgb,
    /// The settings out of range.
    pub problems: Vec<urg_resources::theme::Problem>,
}

/// What the theme `theme`, JSON, comes to with the system's brightness `system` (`light` or `dark`, or none when
/// unknown) and the current artwork's RGBA pixels (D182).
///
/// # Errors
///
/// [`ApiError::Theme`] for a theme that is not such JSON or a brightness that is neither name.
pub fn resolve_theme(theme: &str, system: Option<&str>, artwork: Option<&[u8]>) -> Result<ThemeView, ApiError> {
    let theme: urg_resources::theme::Theme = serde_json::from_str(theme).map_err(ApiError::Theme)?;
    let system = system
        .map(|name| serde_json::from_value(serde_json::Value::String(name.to_owned())))
        .transpose()
        .map_err(ApiError::Theme)?;
    let shade = theme.shade(system);
    Ok(ThemeView {
        shade,
        surface: shade.surface(),
        accent: theme.accent_color(artwork, shade),
        problems: theme.check(),
    })
}

/// What is wrong with the presentation template `template`, JSON (`urg_editor::templates`, D196).
///
/// # Errors
///
/// [`ApiError::TemplateJson`] for a template that is not such JSON.
pub fn check_template(template: &str) -> Result<Vec<urg_editor::templates::Problem>, ApiError> {
    let template: urg_editor::templates::Template = serde_json::from_str(template).map_err(ApiError::TemplateJson)?;
    Ok(template.check())
}

/// The content of the presentation template `template`, JSON, filled in with `values`, a JSON object from
/// parameter names to values (D196).
///
/// # Errors
///
/// [`ApiError::TemplateJson`] for a template or values that are not such JSON, and [`ApiError::Template`] when the
/// template has a problem or a value is not one its parameter takes.
pub fn instantiate_template(template: &str, values: &str) -> Result<serde_json::Value, ApiError> {
    let template: urg_editor::templates::Template = serde_json::from_str(template).map_err(ApiError::TemplateJson)?;
    let values: BTreeMap<String, serde_json::Value> = serde_json::from_str(values).map_err(ApiError::TemplateJson)?;
    Ok(template.instantiate(&values)?)
}

/// When the sound of `note` plays after `outcome` under `rule`, all JSON, or `None` when it stays silent
/// (`urg_audio::keysound`, D197). A missing `rule` is the key-sound default.
///
/// # Errors
///
/// [`ApiError::KeySound`] for a rule, note or outcome that is not such JSON.
pub fn plan_key_sound(
    rule: Option<&str>,
    note: &str,
    outcome: &str,
) -> Result<Option<urg_audio::keysound::Play>, ApiError> {
    let rule = match rule {
        Some(rule) => serde_json::from_str(rule).map_err(ApiError::KeySound)?,
        None => urg_audio::keysound::Rule::default(),
    };
    let note = serde_json::from_str(note).map_err(ApiError::KeySound)?;
    let outcome = serde_json::from_str(outcome).map_err(ApiError::KeySound)?;
    Ok(urg_audio::keysound::plan(&rule, note, outcome))
}

/// The clips of `mix`, JSON as `urg_audio::mix::Mix` writes it, sounding at `seconds`, with where to read each and
/// how loud on each side (D216).
///
/// # Errors
///
/// [`ApiError::Mix`] for a mix that is not such JSON.
pub fn mix_voices(mix: &str, seconds: f64) -> Result<serde_json::Value, ApiError> {
    let mix: urg_audio::mix::Mix = serde_json::from_str(mix).map_err(ApiError::Mix)?;
    serde_json::to_value(mix.voices(seconds)).map_err(ApiError::Mix)
}

/// What is wrong or odd in `mix`, JSON as [`mix_voices`] takes it, as English messages (D216).
///
/// # Errors
///
/// [`ApiError::Mix`] for a mix that is not such JSON.
pub fn check_mix(mix: &str) -> Result<Vec<String>, ApiError> {
    let mix: urg_audio::mix::Mix = serde_json::from_str(mix).map_err(ApiError::Mix)?;
    Ok(mix.check().iter().map(ToString::to_string).collect())
}

/// What a media file holds, as [`sniff_media`] tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct MediaView {
    /// The format.
    pub format: urg_urc::media::Format,
    /// The kind of material.
    pub category: urg_urc::media::Category,
    /// Its name for messages, such as "PNG image".
    pub name: &'static str,
}

/// What `head`, the start of a file called `name`, holds, or `None` when it isn't recognised (`urg_urc::media`,
/// D218).
pub fn sniff_media(head: &[u8], name: &str) -> Option<MediaView> {
    urg_urc::media::sniff(head, name).map(|format| MediaView {
        format,
        category: format.category(),
        name: format.describe(),
    })
}

/// The sounds that `cues` start from beat `from` up to beat `to` (`urg_audio::cues`, D225). `cues` is JSON as
/// `urg_audio::cues::Cue` lists write them and `moments` JSON `[{beat, tag}]`, such as [`Chart::moments`] gives.
///
/// # Errors
///
/// [`ApiError::Cues`] for JSON that can't be read and [`ApiError::Schedule`] for a cue out of range or a stretch
/// with too many sounds.
pub fn audio_cues(cues: &str, moments: &str, from: f64, to: f64) -> Result<Vec<urg_audio::cues::Play>, ApiError> {
    let cues: Vec<urg_audio::cues::Cue> = serde_json::from_str(cues).map_err(ApiError::Cues)?;
    let moments: Vec<urg_audio::cues::Moment> = serde_json::from_str(moments).map_err(ApiError::Cues)?;
    Ok(urg_audio::cues::schedule(&cues, &moments, from, to)?)
}

/// The effects in `effects`, JSON as `urg_audio::effects::Effect` lists write them, ready to run over sound at
/// `sample_rate` frames a second with `channels` channels (D222).
///
/// # Errors
///
/// [`ApiError::Effects`] for JSON that is not a list of effects, and [`ApiError::Effect`] for a setting out of range.
pub fn effect_chain(effects: &str, sample_rate: u32, channels: u16) -> Result<urg_audio::effects::Chain, ApiError> {
    let effects: Vec<urg_audio::effects::Effect> = serde_json::from_str(effects).map_err(ApiError::Effects)?;
    Ok(urg_audio::effects::Chain::new(&effects, sample_rate, channels)?)
}

/// A keyframe of a line animation, as [`Chart::keyframes`] gives it (D247).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct KeyframeView {
    /// The beat, as a fraction string such as `"3/2"`.
    pub beat: urg_core::Rational,
    /// The value from the keyframe on: a number, a color as `[r, g, b]` or a text (D264).
    pub value: Option<urg_urc::line::EventValue>,
}

/// Where a note would go for a pointer, as [`Chart::line_spot_at`] gives it (D246).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct LineSpotView {
    /// The line, the place along it, the side and the height.
    #[serde(flatten)]
    pub spot: urg_editor::line_spot::LineSpot,
    /// The line's ID.
    pub id: u64,
    /// The beat the line scrolls to at that height, `None` when it never does.
    pub beat: Option<f64>,
}

/// What `scene` draws at song time `at` (D296): every line by its `z_order`, and every note in the order it is drawn.
/// `played` is a JSON object of note IDs, as strings, and what has happened to them: `holding`, `hit` or `missed`;
/// the other notes have not been played. Without `played` the frame is as auto play draws it.
///
/// # Errors
///
/// Returns [`ApiError::FrameTime`] for a time that is not a finite number and [`ApiError::NotesPlayed`] when
/// `played` can't be read.
pub fn line_frame(
    scene: &urg_renderer::lines::LineScene,
    at: f64,
    played: Option<&str>,
) -> Result<LineFrameView, ApiError> {
    let played = notes_played(at, played)?;
    let frame = match played {
        None => scene.auto_frame(at),
        Some(played) => scene.frame(at, |id| played.get(&id.0).copied().unwrap_or_default()),
    };
    let ids: Vec<u64> = scene.line_ids().map(|id| id.0).collect();
    Ok(LineFrameView {
        lines: frame
            .lines
            .into_iter()
            .map(|line| DrawnLineView {
                id: ids[line.line],
                x: line.pose.x,
                y: line.pose.y,
                rotation: line.pose.rotation,
                opacity: line.opacity,
                length: line.length,
                look: line.look,
            })
            .collect(),
        notes: frame
            .notes
            .into_iter()
            .map(|note| DrawnNoteView {
                id: note.id.0,
                line: ids[note.line],
                kind: note.kind,
                x: note.x,
                y: note.y,
                rotation: note.rotation,
                is_mirrored: note.is_mirrored,
                width: note.width,
                height_scale: note.height_scale,
                opacity: note.opacity,
                hold: note.hold.map(|hold| HoldView {
                    top_x: hold.top_x,
                    top_y: hold.top_y,
                    has_head: hold.has_head,
                }),
                is_each: note.is_each,
                tint: note.tint,
            })
            .collect(),
    })
}

/// The hit effects that `scene` shows at song time `at` while the song plays at `rate` times its speed (D317), from
/// `hits`, a JSON array of `{id, is_perfect, from, to}`: the note's ID, whether it was hit Perfect rather than
/// Good, when it was judged or, for a Hold, pressed, and when a Hold stopped being held, `null` or left out while it
/// still is. Without `hits` the effects are those of auto play.
///
/// # Errors
///
/// Returns [`ApiError::FrameTime`] for a time that is not a finite number, [`ApiError::EffectRate`] for a rate that
/// is not a finite number above zero and [`ApiError::Hits`] when `hits` can't be read.
pub fn line_effects(
    scene: &urg_renderer::lines::LineScene,
    at: f64,
    rate: f64,
    hits: Option<&str>,
) -> Result<Vec<DrawnEffectView>, ApiError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct HitView {
        id: u64,
        is_perfect: bool,
        from: f64,
        to: Option<f64>,
    }
    if !at.is_finite() {
        return Err(ApiError::FrameTime(at));
    }
    if !(rate.is_finite() && rate > 0.0) {
        return Err(ApiError::EffectRate(rate));
    }
    let effects = match hits {
        None => scene.auto_effects(at, rate),
        Some(hits) => {
            let hits: Vec<HitView> = serde_json::from_str(hits).map_err(ApiError::Hits)?;
            let hits: Vec<urg_renderer::lines::Hit> = hits
                .into_iter()
                .map(|hit| urg_renderer::lines::Hit {
                    note: urg_urc::ObjectId(hit.id),
                    is_perfect: hit.is_perfect,
                    from: hit.from,
                    to: hit.to.unwrap_or(f64::INFINITY),
                })
                .collect();
            scene.effects(at, rate, &hits)
        }
    };
    let ids: Vec<u64> = scene.line_ids().map(|id| id.0).collect();
    Ok(effects
        .into_iter()
        .map(|effect| DrawnEffectView {
            id: effect.id.0,
            line: ids[effect.line],
            x: effect.x,
            y: effect.y,
            rotation: effect.rotation,
            is_perfect: effect.is_perfect,
            tint: effect.tint,
            progress: effect.progress,
        })
        .collect())
}

/// Checks a time to draw a frame at and reads what has happened to the notes, `None` for auto play.
fn notes_played(
    at: f64,
    played: Option<&str>,
) -> Result<Option<std::collections::HashMap<u64, urg_renderer::Played>>, ApiError> {
    use urg_renderer::Played;
    if !at.is_finite() {
        return Err(ApiError::FrameTime(at));
    }
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum State {
        Holding,
        Hit,
        Missed,
    }
    let Some(played) = played else {
        return Ok(None);
    };
    let played: std::collections::HashMap<u64, State> = serde_json::from_str(played).map_err(ApiError::NotesPlayed)?;
    Ok(Some(
        played
            .into_iter()
            .map(|(id, state)| {
                let state = match state {
                    State::Holding => Played::Holding,
                    State::Hit => Played::Hit,
                    State::Missed => Played::Missed,
                };
                (id, state)
            })
            .collect(),
    ))
}

/// Reads the player's settings for drawing a ring chart, MajdataPlay's defaults for the ones left out, and refuses
/// settings out of range.
fn ring_settings(settings: Option<&str>) -> Result<urg_renderer::ring::RingSettings, ApiError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Settings {
        tap_speed: Option<f64>,
        touch_speed: Option<f64>,
        appear_rate: Option<f64>,
        slide_fade_in_offset: Option<f64>,
        is_star_rotation: Option<bool>,
    }
    let defaults = urg_renderer::ring::RingSettings::default();
    let Some(settings) = settings else {
        return Ok(defaults);
    };
    let read: Settings = serde_json::from_str(settings).map_err(ApiError::RingSettings)?;
    let settings = urg_renderer::ring::RingSettings {
        tap_speed: read.tap_speed.unwrap_or(defaults.tap_speed),
        touch_speed: read.touch_speed.unwrap_or(defaults.touch_speed),
        appear_rate: read.appear_rate.unwrap_or(defaults.appear_rate),
        slide_fade_in_offset: read.slide_fade_in_offset.unwrap_or(defaults.slide_fade_in_offset),
        is_star_rotation: read.is_star_rotation.unwrap_or(defaults.is_star_rotation),
    };
    if settings.is_valid() {
        Ok(settings)
    } else {
        Err(ApiError::RingSettingsRange)
    }
}

/// What `scene` draws at song time `at` (D298): every ring note, slide path and slide star in the order it is
/// drawn. `played` is read as [`line_frame`] reads it; for a slide it says what happened to its head. `passed` is
/// a JSON array of `{id, track, passed}`, as a ring judge's `paths_passed` gives it, and hides the arrows of those
/// paths as far as the player has passed along them (D310); other paths hide them as far as their star, as do all
/// paths in auto play, when `played` is `None`.
///
/// # Errors
///
/// Returns [`ApiError::FrameTime`] for a time that is not a finite number, [`ApiError::NotesPlayed`] when `played`
/// can't be read and [`ApiError::PathsPassed`] when `passed` can't be read.
pub fn ring_frame(
    scene: &urg_renderer::ring::RingScene,
    at: f64,
    played: Option<&str>,
    passed: Option<&str>,
) -> Result<RingFrameView, ApiError> {
    use urg_renderer::ring::RingPart;
    #[derive(serde::Deserialize)]
    struct Passed {
        id: u64,
        track: usize,
        passed: f64,
    }
    let played = notes_played(at, played)?;
    let passed: std::collections::HashMap<(u64, usize), f64> = match passed {
        None => std::collections::HashMap::new(),
        Some(passed) => serde_json::from_str::<Vec<Passed>>(passed)
            .map_err(ApiError::PathsPassed)?
            .into_iter()
            .map(|path| ((path.id, path.track), path.passed))
            .collect(),
    };
    let passed_at = |id: urg_urc::ObjectId, track: usize| passed.get(&(id.0, track)).copied();
    let frame = match played {
        None => scene.auto_frame(at),
        Some(played) => scene.judged_frame(at, |id| played.get(&id.0).copied().unwrap_or_default(), passed_at),
    };
    let notes = frame
        .notes
        .into_iter()
        .map(|note| {
            let part = match note.part {
                RingPart::Tap {
                    key,
                    style,
                    is_head,
                    guide,
                } => RingPartView::Tap {
                    key,
                    style,
                    is_head,
                    guide,
                },
                RingPart::Hold {
                    key,
                    tail_x,
                    tail_y,
                    has_tail,
                    guide,
                    ..
                } => RingPartView::Hold {
                    key,
                    tail_x,
                    tail_y,
                    has_tail,
                    guide,
                },
                RingPart::Touch {
                    area,
                    spread,
                    has_border,
                    hold,
                    ..
                } => RingPartView::Touch {
                    area,
                    spread,
                    has_border,
                    hold,
                },
                RingPart::SlidePath {
                    track,
                    progress,
                    passed,
                } => RingPartView::SlidePath {
                    track,
                    progress,
                    passed,
                },
                RingPart::SlideStar { track, fan } => RingPartView::SlideStar {
                    track,
                    fan: fan.map(|fan| match fan {
                        urg_renderer::ring::FanStar::Counterclockwise => "counterclockwise",
                        urg_renderer::ring::FanStar::Clockwise => "clockwise",
                    }),
                },
            };
            DrawnRingNoteView {
                id: note.id.0,
                part,
                x: note.x,
                y: note.y,
                rotation: note.rotation,
                scale: note.scale,
                opacity: note.opacity,
                is_each: note.is_each,
                is_break: note.modifiers.is_break,
                is_ex: note.modifiers.is_ex,
                is_mine: note.modifiers.is_mine,
            }
        })
        .collect();
    Ok(RingFrameView { notes })
}

/// What a ring chart draws at one moment, as [`ring_frame`] gives it (D298). Positions have the judgment ring as
/// radius 1, `x` to the right and `y` up; rotations are degrees clockwise from upright.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct RingFrameView {
    /// The notes, slide paths and slide stars, in the order they are drawn.
    pub notes: Vec<DrawnRingNoteView>,
}

/// A ring note, or one part of a slide, as it is drawn, in a [`RingFrameView`].
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DrawnRingNoteView {
    /// The note's ID.
    pub id: u64,
    /// What is drawn, with what only that kind has.
    #[serde(flatten)]
    pub part: RingPartView,
    /// Where its center is, across: for a Hold its head, for a slide's path its start.
    pub x: f64,
    /// See [`DrawnRingNoteView::x`], up.
    pub y: f64,
    /// How its image is turned.
    pub rotation: f64,
    /// Its size, 1 at full size.
    pub scale: f64,
    /// Its opacity from 0 to 1.
    pub opacity: f64,
    /// Whether it shares its beat with another note of its kind.
    pub is_each: bool,
    /// Whether it is a break: for a slide's path and star, the path.
    pub is_break: bool,
    /// Whether it is an EX note.
    pub is_ex: bool,
    /// Whether it is a mine.
    pub is_mine: bool,
}

/// What kind of thing is drawn, in a [`DrawnRingNoteView`], as `urg_renderer::ring::RingPart` says.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "part", rename_all = "snake_case")]
pub enum RingPartView {
    /// A Tap or a slide's head.
    Tap {
        /// The key, 1 to 8.
        key: urg_urc::ring::Key,
        /// `ring`, `star` or `rotating_star`.
        style: urg_urc::ring::TapStyle,
        /// Whether it is a slide's head.
        is_head: bool,
        /// The radius of its guide circle while it shows, `null` otherwise.
        guide: Option<f64>,
    },
    /// A Hold.
    Hold {
        /// The key, 1 to 8.
        key: urg_urc::ring::Key,
        /// Where the center of its tail is, across.
        tail_x: f64,
        /// Where the center of its tail is, up.
        tail_y: f64,
        /// Whether its tail cap shows.
        has_tail: bool,
        /// The radius of its guide circle while it shows, `null` otherwise.
        guide: Option<f64>,
    },
    /// A Touch or a Touch Hold.
    Touch {
        /// The area, such as `B1` or `C`.
        area: urg_urc::ring::TouchArea,
        /// How far its pieces are from the area, 1 when they appear to 0 at its time.
        spread: f64,
        /// Whether its border shows.
        has_border: bool,
        /// How much of a Touch Hold's border is filled, `null` for a Touch or before its time.
        hold: Option<f64>,
    },
    /// A slide's path.
    SlidePath {
        /// The path's place in the slide's tracks.
        track: usize,
        /// How far along the path its star is, 0 to 1.
        progress: f64,
        /// How far along the path its arrows are hidden, 0 to 1 (D310).
        passed: f64,
    },
    /// A slide's star.
    SlideStar {
        /// The path's place in the slide's tracks.
        track: usize,
        /// For the two outer stars of a fan (Simai `w`), `"counterclockwise"` or `"clockwise"`: which neighbor of the
        /// end key the star goes to (D302). `null` for the star of any other path and the middle star of a fan.
        fan: Option<&'static str>,
    },
}

/// What a judgment-line chart draws at one moment, as [`line_frame`] gives it (D296). Positions are canvas pixels
/// from the center, `x` to the right and `y` up, as [`Chart::line_poses`] gives them; rotations are degrees
/// clockwise.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LineFrameView {
    /// The lines, by `z_order`.
    pub lines: Vec<DrawnLineView>,
    /// The notes, in the order they are drawn.
    pub notes: Vec<DrawnNoteView>,
}

/// A judgment line as it is drawn, in a [`LineFrameView`].
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DrawnLineView {
    /// The line's ID.
    pub id: u64,
    /// Where the line's center is, across.
    pub x: f64,
    /// Where the line's center is, up.
    pub y: f64,
    /// How the line is turned.
    pub rotation: f64,
    /// The line's opacity from 0 to 1, zero if no layer sets an opacity (D440).
    pub opacity: f64,
    /// How long the line is drawn without a texture, end to end before its `scale_x`: 4000 for RPE charts, and
    /// Phira's longer lengths for Phigros and PhiEditor charts (D333).
    pub length: f64,
    /// Its opacity, scale, color, text and incline, as [`Chart::line_looks`] gives them.
    #[serde(flatten)]
    pub look: urg_urc::animation::LineLook,
}

/// A note as it is drawn, in a [`LineFrameView`].
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DrawnNoteView {
    /// The note's ID.
    pub id: u64,
    /// The ID of its line.
    pub line: u64,
    /// The kind of note: `tap`, `drag`, `hold` or `flick`.
    pub kind: urg_urc::line::LineNoteKind,
    /// Where the note's center is, or for a Hold the bottom of its body, across.
    pub x: f64,
    /// See [`DrawnNoteView::x`], up.
    pub y: f64,
    /// How the note's image is turned, with its line.
    pub rotation: f64,
    /// Whether the note comes from below its line, which mirrors its image across the line.
    pub is_mirrored: bool,
    /// The width in canvas pixels.
    pub width: f64,
    /// How tall the note's image is drawn, as a multiple of a size-1 note's height: 1 unless the package scales
    /// notes uniformly (`noteUniformScale`, D335), times the note size of the visual mods.
    pub height_scale: f64,
    /// The opacity from 0 to 1.
    pub opacity: f64,
    /// The rest of a Hold, `null` for other notes.
    pub hold: Option<HoldView>,
    /// Whether another note, on any line, is at the same time, which Phira highlights (D316).
    pub is_each: bool,
    /// The color the note's image is multiplied by, as `[red, green, blue]` from 0 to 255, `null` for none (D332).
    pub tint: Option<[u8; 3]>,
}

/// A hit effect as it is drawn, as [`line_effects`] gives it (D317).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct DrawnEffectView {
    /// The ID of the note that left it.
    pub id: u64,
    /// The ID of that note's line.
    pub line: u64,
    /// Where it is, across, in canvas pixels from the center.
    pub x: f64,
    /// See [`DrawnEffectView::x`], up.
    pub y: f64,
    /// How it is turned, in degrees clockwise, for a skin whose effects turn.
    pub rotation: f64,
    /// Whether a Perfect left it rather than a Good.
    pub is_perfect: bool,
    /// The color the note gives its effects in place of the judgment's, as `[red, green, blue]`, `null` for none
    /// (D332).
    pub tint: Option<[u8; 3]>,
    /// How far through its life it is, from 0 to just below 1.
    pub progress: f64,
}

/// The body of a Hold as it is drawn, in a [`DrawnNoteView`].
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct HoldView {
    /// Where the end of the body is, across.
    pub top_x: f64,
    /// Where the end of the body is, up.
    pub top_y: f64,
    /// Whether the head is drawn: only before the Hold's time.
    pub has_head: bool,
}

/// Where a judgment line is drawn and where it is judged at one beat, as [`Chart::line_poses`] gives it (D228).
/// Positions are canvas pixels from the center, `x` to the right and `y` up; rotations are degrees clockwise.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct LinePoseView {
    /// The line's ID.
    pub id: u64,
    /// Where the line is drawn, across.
    pub x: f64,
    /// Where the line is drawn, up.
    pub y: f64,
    /// How the drawn line is turned.
    pub rotation: f64,
    /// Where the line is judged, across: the same as `x` unless it has judgment layers (D227).
    pub judge_x: f64,
    /// Where the line is judged, up.
    pub judge_y: f64,
    /// How the line is turned for judgment.
    pub judge_rotation: f64,
}

/// How a judgment line looks at one beat, as [`Chart::line_looks`] gives it (D261).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LineLookView {
    /// The line's ID.
    pub id: u64,
    /// The look.
    #[serde(flatten)]
    pub look: urg_urc::animation::LineLook,
}

/// The value of an easing expression, as [`expression_value`] gives it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ExpressionView {
    /// The value, or `None` when the expression can't be read or gives no finite number.
    pub value: Option<f64>,
    /// Why the expression can't be read, in English.
    pub error: Option<String>,
    /// Whether the value depends on play, the combo, hits, misses or the music (D223).
    pub reactive: bool,
}

/// The value of the easing expression `source` at progress `p`, `t` beats into an event `d` beats long
/// (`urg_urc::expression`, D220), for an editor to preview and check what is typed. `inputs` is the state of play
/// as JSON `urg_urc::expression::Inputs` (D223), or `None` for nothing hit in silence.
///
/// # Errors
///
/// [`ApiError::PlayState`] when `inputs` can't be read.
pub fn expression_value(
    source: &str,
    p: f64,
    t: f64,
    d: f64,
    inputs: Option<&str>,
) -> Result<ExpressionView, ApiError> {
    let inputs = inputs
        .map(serde_json::from_str::<urg_urc::expression::Inputs>)
        .transpose()
        .map_err(ApiError::PlayState)?
        .unwrap_or_default();
    let expression = urg_urc::expression::Expression::parse(source);
    Ok(ExpressionView {
        value: expression.eval(urg_urc::expression::Variables { p, t, d, inputs }),
        error: expression.error().map(ToString::to_string),
        reactive: expression.is_reactive(),
    })
}

/// When to update judgment next, as [`next_judge_update`] gives it.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct WakeView {
    /// `at`, `now` or `on_input`.
    pub wake: &'static str,
    /// The song time to wake after, when `wake` is `at`.
    pub at: Option<f64>,
}

/// When to update judgment next under `mode`, JSON as `urg_gameplay::updates::Mode` writes it, at song time `now`,
/// given the judge's next deadline (D217).
///
/// # Errors
///
/// [`ApiError::UpdateMode`] for a mode that is not such JSON.
pub fn next_judge_update(mode: &str, now: f64, next_event: Option<f64>) -> Result<WakeView, ApiError> {
    use urg_gameplay::updates::{Mode, Wake};
    let mode: Mode = serde_json::from_str(mode).map_err(ApiError::UpdateMode)?;
    Ok(match mode.next_wake(now, next_event) {
        Wake::At(at) => WakeView {
            wake: "at",
            at: Some(at),
        },
        Wake::Now => WakeView { wake: "now", at: None },
        Wake::OnInput => WakeView {
            wake: "on_input",
            at: None,
        },
    })
}

/// What sync settings come to now (`urg_storage::sync`, D195).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CloudSyncView {
    /// Whether to sync now, wait or do nothing.
    pub timing: urg_storage::sync::Timing,
    /// What keeps the target from being used, if anything.
    pub problem: Option<urg_storage::sync::Problem>,
}

/// What the sync settings `settings`, JSON, do on `network` (`offline`, `wifi` or `metered`), `asked` when the
/// player pressed sync (D195).
///
/// # Errors
///
/// [`ApiError::CloudSync`] for settings or a network name that cannot be read.
pub fn sync_timing(settings: &str, network: &str, asked: bool) -> Result<CloudSyncView, ApiError> {
    use urg_storage::sync::{Network, Settings};
    let settings: Settings = serde_json::from_str(settings).map_err(ApiError::CloudSync)?;
    let network: Network =
        serde_json::from_value(serde_json::Value::String(network.to_owned())).map_err(ApiError::CloudSync)?;
    Ok(CloudSyncView {
        timing: settings.when(network, asked),
        problem: settings.target.as_ref().and_then(urg_storage::sync::Target::check),
    })
}

/// What to do with one synced item of `category`, given its content hash when both sides last agreed, on this
/// device and on the target, each `None` when absent (D195).
///
/// # Errors
///
/// [`ApiError::CloudSync`] for a category that is not one of the ten names.
pub fn reconcile_sync(
    category: &str,
    base: Option<&str>,
    local: Option<&str>,
    remote: Option<&str>,
) -> Result<urg_storage::sync::Action, ApiError> {
    let category =
        serde_json::from_value(serde_json::Value::String(category.to_owned())).map_err(ApiError::CloudSync)?;
    Ok(urg_storage::sync::reconcile(category, base, local, remote))
}

/// What a viewer may do with a chart (`urg_protocol::visibility`, D194).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct AccessView {
    /// Whether the viewer can open the chart.
    pub can_open: bool,
    /// Whether the chart is listed in the public library.
    pub is_listed: bool,
}

/// Whether `viewer`, an account name or `None` for a guest, can open a chart with `access`, JSON `{owner,
/// visibility, granted}`, coming `via_link` or not (D194).
///
/// # Errors
///
/// [`ApiError::Access`] for access that is not such JSON.
pub fn chart_access(access: &str, viewer: Option<&str>, via_link: bool) -> Result<AccessView, ApiError> {
    use urg_protocol::visibility::{Access, Viewer};
    let access: Access = serde_json::from_str(access).map_err(ApiError::Access)?;
    let viewer = viewer.map_or(Viewer::Guest, Viewer::User);
    Ok(AccessView {
        can_open: access.can_open(viewer, via_link),
        is_listed: access.is_listed(),
    })
}

/// Whether moving a chart from the visibility `from` to `to` waits for review under the server's `rule`
/// (`on_public`, `on_open` or `never`), given whether it already `passed` review (D194).
///
/// # Errors
///
/// [`ApiError::Access`] for a rule or a visibility that is not one of those names.
pub fn needs_review(rule: &str, from: &str, to: &str, passed: bool) -> Result<bool, ApiError> {
    use urg_protocol::visibility::{Review, Visibility};
    let name = |text: &str| serde_json::Value::String(text.to_owned());
    let rule: Review = serde_json::from_value(name(rule)).map_err(ApiError::Access)?;
    let from: Visibility = serde_json::from_value(name(from)).map_err(ApiError::Access)?;
    let to: Visibility = serde_json::from_value(name(to)).map_err(ApiError::Access)?;
    Ok(rule.needs_review(from, to, passed))
}

/// What a profile's servers do (`urg_network::accounts`, D193).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ServersView {
    /// What each server does when the app starts.
    pub sessions: Vec<urg_network::accounts::Start>,
    /// What cannot be used as it is.
    pub problems: Vec<urg_network::accounts::Problem>,
}

/// Reads a profile's server directory, JSON, and gives what each server does at start and its problems (D193).
///
/// # Errors
///
/// [`ApiError::Servers`] for a directory that is not such JSON.
pub fn check_servers(directory: &str) -> Result<ServersView, ApiError> {
    let directory: urg_network::accounts::Directory = serde_json::from_str(directory).map_err(ApiError::Servers)?;
    Ok(ServersView {
        sessions: directory.sessions(),
        problems: directory.check(),
    })
}

/// Where a score on a chart from the server `source` goes, by a profile's server directory, JSON (D193). A chart
/// with no source server gives none.
///
/// # Errors
///
/// [`ApiError::Servers`] for a directory that is not such JSON.
pub fn upload_targets(directory: &str, source: Option<&str>) -> Result<Vec<urg_network::accounts::Upload>, ApiError> {
    let directory: urg_network::accounts::Directory = serde_json::from_str(directory).map_err(ApiError::Servers)?;
    Ok(directory.upload_targets(source))
}

/// What a Phira resource pack holds (`urg_resources::phira`, D192).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PhiraPackView {
    /// Its `info.yml`, with Phira's defaults filled in.
    pub info: urg_resources::phira::Info,
    /// The skin components its files provide.
    pub provides: Vec<urg_resources::skin::Component>,
    /// The skin parts its files have, for converting it to another playfield (D199).
    pub parts: Vec<urg_resources::conversion::Part>,
    /// The images Phira expects that the pack lacks.
    pub missing: Vec<&'static str>,
    /// The judgement line's colour while every judgement is Perfect, defaults filled in.
    pub perfect_color: urg_resources::phira::Tint,
    /// The judgement line's colour while the combo is unbroken, defaults filled in.
    pub good_color: urg_resources::phira::Tint,
}

/// Reads a Phira resource pack from its `info.yml` and `files`, a JSON array of the file names in its root (D192).
///
/// # Errors
///
/// [`ApiError::PhiraPack`] for an `info.yml` that cannot be read or drawn, and [`ApiError::PackFiles`] for a file
/// list that is not an array of names.
pub fn read_phira_pack(info: &[u8], files: &str) -> Result<PhiraPackView, ApiError> {
    use urg_resources::phira;
    let info = phira::Info::parse(info)?;
    let files: Vec<String> = serde_json::from_str(files).map_err(ApiError::PackFiles)?;
    let names = || files.iter().map(String::as_str);
    Ok(PhiraPackView {
        provides: phira::provides(&info, names()).provides.into_iter().collect(),
        parts: phira::parts(names()).into_iter().collect(),
        missing: phira::missing(names()),
        perfect_color: info.perfect_color(),
        good_color: info.good_color(),
        info,
    })
}

/// What a `.urs` resource pack holds (`urg_resources::urs`, D208).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ResourcePackView {
    /// Its description and files.
    pub contents: urg_resources::urs::Contents,
    /// What is wrong with it; none for one that can be installed and edited.
    pub problems: Vec<urg_resources::urs::Problem>,
    /// The skin components it provides.
    pub provides: Vec<urg_resources::skin::Component>,
}

/// Reads the `.urs` resource pack `bytes` without unpacking it (D208).
///
/// # Errors
///
/// [`ApiError::ResourcePack`] for bytes that are not a resource pack or one larger than the default limits.
pub fn read_resource_pack(bytes: &[u8]) -> Result<ResourcePackView, ApiError> {
    use urg_resources::urs;
    let contents = urs::read_archive(std::io::Cursor::new(bytes), urs::Limits::default())?;
    Ok(ResourcePackView {
        problems: contents.check(),
        provides: contents.description.pack().provides.into_iter().collect(),
        contents,
    })
}

/// What a `.urt` template package holds (`urg_editor::urt`, D214).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TemplatePackageView {
    /// Its description and files.
    pub contents: urg_editor::urt::Contents,
    /// What is wrong with it; none for one that can be imported.
    pub problems: Vec<urg_editor::urt::Problem>,
}

/// Reads the `.urt` template package `bytes` without unpacking it (D214).
///
/// # Errors
///
/// [`ApiError::TemplatePackage`] for bytes that are not a template package, or one that is unsafe or larger than the
/// default limits.
pub fn read_template_package(bytes: &[u8]) -> Result<TemplatePackageView, ApiError> {
    use urg_editor::urt;
    let contents = urt::read_archive(std::io::Cursor::new(bytes), urg_urc::package::UnpackLimits::default())?;
    Ok(TemplatePackageView {
        problems: contents.check(),
        contents,
    })
}

/// Where each shown widget of the `.urs` description `description`, JSON, lands on a screen `width` by `height`
/// (D208).
///
/// # Errors
///
/// [`ApiError::ResourcePackJson`] for JSON that is not a pack description.
pub fn hud_layout(
    description: &str,
    width: f64,
    height: f64,
) -> Result<std::collections::BTreeMap<urg_resources::urs::Widget, [f64; 2]>, ApiError> {
    let description: urg_resources::urs::Description =
        serde_json::from_str(description).map_err(ApiError::ResourcePackJson)?;
    Ok(description
        .hud
        .iter()
        .filter(|(_, placement)| placement.is_shown)
        .map(|(&widget, placement)| (widget, placement.position(width, height)))
        .collect())
}

/// One step of the skin editor (D209).
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum SkinEditorStep {
    /// Make an edit.
    Edit {
        /// The edit.
        edit: urg_resources::skin_edit::Edit,
    },
    /// Undo the last edit.
    Undo,
    /// Redo the last undone edit.
    Redo,
}

/// A skin editing session after a step, and how many edits can be undone and redone (D209).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SkinEditorView {
    /// The session, to pass to the next step; its `description` is the pack as it stands.
    pub session: urg_resources::skin_edit::Session,
    /// How many edits can be undone.
    pub undo: usize,
    /// How many undone edits can be redone.
    pub redo: usize,
    /// Whether the step did anything: an undo or a redo with nothing to undo or redo does not.
    pub changed: bool,
}

/// The skin editing session `session`, JSON, after `step`; a session left out starts editing the `.urs`
/// description `description` (D209).
///
/// # Errors
///
/// [`ApiError::SkinEdit`] for a session, a description or a step that is not such JSON.
pub fn skin_editor_step(
    session: Option<&str>,
    description: Option<&str>,
    step: &str,
) -> Result<SkinEditorView, ApiError> {
    use urg_resources::skin_edit::Session;
    let mut session: Session = match (session, description) {
        (Some(session), _) => serde_json::from_str(session).map_err(ApiError::SkinEdit)?,
        (None, Some(description)) => Session::new(serde_json::from_str(description).map_err(ApiError::SkinEdit)?),
        (None, None) => Session::new(serde_json::from_str("{}").map_err(ApiError::SkinEdit)?),
    };
    let step: SkinEditorStep = serde_json::from_str(step).map_err(ApiError::SkinEdit)?;
    let before = session.counts();
    let changed = match step {
        SkinEditorStep::Edit { edit } => {
            session.apply(edit);
            session.counts() != before
        }
        SkinEditorStep::Undo => session.undo(),
        SkinEditorStep::Redo => session.redo(),
    };
    let (undo, redo) = session.counts();
    Ok(SkinEditorView {
        session,
        undo,
        redo,
        changed,
    })
}

/// Where a widget placed as `placement`, JSON, goes when dropped with its anchor point at `x`, `y` on a screen
/// `width` by `height` (D209).
///
/// # Errors
///
/// [`ApiError::SkinEdit`] for a placement that is not such JSON.
pub fn drop_widget(
    placement: &str,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<urg_resources::urs::Placement, ApiError> {
    let placement = serde_json::from_str(placement).map_err(ApiError::SkinEdit)?;
    Ok(urg_resources::skin_edit::drop_at(&placement, [x, y], width, height))
}

/// Rich text read for display (D211): what to draw and what was shown as written instead.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct MarkupView {
    /// Pieces of styled text and icons, in order.
    pub pieces: Vec<urg_ui::markup::Piece>,
    /// Tags that were shown as written, with where they start.
    pub problems: Vec<urg_ui::markup::Diagnostic>,
}

/// Reads rich text such as `[b]Hard[/b] [icon=star]` for display (D211). Never fails: what cannot be read is shown
/// as written and listed in [`MarkupView::problems`].
pub fn parse_markup(source: &str) -> MarkupView {
    let (pieces, problems) = urg_ui::markup::parse(source);
    MarkupView { pieces, problems }
}

/// Lyrics read from LRC (D211), with the lines that were left out.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LyricsView {
    /// The lyrics, lines sorted by start time.
    pub lyrics: urg_ui::lyrics::Lyrics,
    /// What was left out, by line number.
    pub problems: Vec<urg_ui::lyrics::Problem>,
}

/// Reads LRC lyrics, word times included (D211). Never fails: lines that cannot be read are listed in
/// [`LyricsView::problems`].
pub fn read_lyrics(text: &str) -> LyricsView {
    let (lyrics, problems) = urg_ui::lyrics::parse_lrc(text);
    LyricsView { lyrics, problems }
}

/// The line of `lyrics`, JSON as [`read_lyrics`] returns them, sung at `seconds`, and how many of its characters are
/// lit (D211); `None` between lines.
///
/// # Errors
///
/// [`ApiError::Lyrics`] for lyrics that are not such JSON.
pub fn lyrics_at(lyrics: &str, seconds: f64) -> Result<Option<urg_ui::lyrics::Now>, ApiError> {
    let lyrics: urg_ui::lyrics::Lyrics = serde_json::from_str(lyrics).map_err(ApiError::Lyrics)?;
    Ok(lyrics.at(seconds))
}

/// The library search `query`, JSON, as the query of a web address (`urg_protocol::catalog`, D200).
///
/// # Errors
///
/// [`ApiError::CatalogJson`] for a search that is not such JSON, and [`ApiError::Catalog`] for one that cannot be
/// sent.
pub fn catalog_query_string(query: &str) -> Result<String, ApiError> {
    let query: urg_protocol::catalog::Query = serde_json::from_str(query).map_err(ApiError::CatalogJson)?;
    query.check()?;
    Ok(query.to_query_string())
}

/// Which parts of a library search a server runs (D200).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CatalogSupportView {
    /// The filters the search uses that the server does not run.
    pub unsupported: Vec<urg_protocol::catalog::Filter>,
    /// Whether the server offers the search's order.
    pub is_sort_supported: bool,
}

/// Which parts of the library search `query` the server with `capabilities` runs, both JSON; a missing
/// `capabilities` is everything a URG server offers (D200).
///
/// # Errors
///
/// [`ApiError::CatalogJson`] for a search or capabilities that are not such JSON.
pub fn catalog_support(query: &str, capabilities: Option<&str>) -> Result<CatalogSupportView, ApiError> {
    let query: urg_protocol::catalog::Query = serde_json::from_str(query).map_err(ApiError::CatalogJson)?;
    let server = match capabilities {
        Some(capabilities) => serde_json::from_str(capabilities).map_err(ApiError::CatalogJson)?,
        None => urg_protocol::catalog::Capabilities::full(),
    };
    Ok(CatalogSupportView {
        unsupported: query.unsupported(&server),
        is_sort_supported: query.is_sort_supported(&server),
    })
}

/// What the stages `results` of a compound `note` come to (D205), both JSON.
///
/// # Errors
///
/// [`ApiError::Compound`] for JSON that is not a note or stage results, and [`ApiError::CompoundNote`] for a note
/// whose settings do not fit its stages.
pub fn compound_result(note: &str, results: &str) -> Result<urg_gameplay::compound::Outcome, ApiError> {
    let note = serde_json::from_str(note).map_err(ApiError::Compound)?;
    let results: Vec<urg_gameplay::compound::Stage> = serde_json::from_str(results).map_err(ApiError::Compound)?;
    Ok(urg_gameplay::compound::evaluate(&note, &results)?)
}

/// What a note template made of basic interactions comes to (D206).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct NoteTemplateView {
    /// Every problem with it; none for one that can be saved and placed.
    pub problems: Vec<urg_editor::notes::Problem>,
    /// How many stages its steps make, each judged and scored as a compound note's stage.
    pub stages: usize,
    /// The stage each step belongs to, in step order.
    pub stage_of: Vec<Option<usize>>,
    /// How long the note lasts, in beats.
    pub beats: f64,
}

/// What is wrong with the note template `template`, JSON, and the stages its steps make (D206).
///
/// # Errors
///
/// [`ApiError::NoteTemplate`] for JSON that is not a note template.
pub fn check_note_template(template: &str) -> Result<NoteTemplateView, ApiError> {
    let template: urg_editor::notes::NoteTemplate = serde_json::from_str(template).map_err(ApiError::NoteTemplate)?;
    Ok(NoteTemplateView {
        problems: template.check(),
        stages: template.stage_count(),
        stage_of: (0..template.steps.len()).map(|step| template.stage_of(step)).collect(),
        beats: template.beats(),
    })
}

/// What `action` (such as `export` or `submit_official`) does about possible licensing conflicts (D203).
///
/// # Errors
///
/// [`ApiError::Dispute`] for an action URG does not know.
pub fn rights_handling(action: &str) -> Result<urg_protocol::disputes::Handling, ApiError> {
    let action = serde_json::from_value(serde_json::Value::String(action.to_owned())).map_err(ApiError::Dispute)?;
    Ok(urg_protocol::disputes::handling(action))
}

/// A dispute after the step `event`, both JSON, and whether the chart is listed and can still be appealed (D203).
/// A `case` left out is a new report against `resources`.
///
/// # Errors
///
/// [`ApiError::Dispute`] for JSON that is not a case or a step, and [`ApiError::DisputeStep`] for a step that does
/// not fit where the case stands.
pub fn step_dispute(case: Option<&str>, resources: &[String], event: &str) -> Result<DisputeView, ApiError> {
    let mut case = match case {
        Some(case) => serde_json::from_str(case).map_err(ApiError::Dispute)?,
        None => urg_protocol::disputes::Case::new(resources.to_vec()),
    };
    let event = serde_json::from_str(event).map_err(ApiError::Dispute)?;
    case.apply(event)?;
    Ok(DisputeView {
        is_listed: case.is_listed(),
        can_appeal: case.can_appeal(),
        case,
    })
}

/// What [`step_dispute`] returns.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct DisputeView {
    /// The case after the step.
    pub case: urg_protocol::disputes::Case,
    /// Whether the chart is listed.
    pub is_listed: bool,
    /// Whether the charter can still appeal.
    pub can_appeal: bool,
}

/// What converting a skin with `parts`, a JSON array of part names, for `target` (`ring` or `falling`) comes
/// to, with `choices`, a JSON object from needed parts to `{kind: "from", part}`, `{kind: "default"}` or
/// `{kind: "leave"}` (`urg_resources::conversion`, D199).
///
/// # Errors
///
/// [`ApiError::SkinConversion`] for parts, a target or choices that are not such JSON.
pub fn convert_skin(
    parts: &str,
    target: &str,
    choices: Option<&str>,
) -> Result<urg_resources::conversion::Report, ApiError> {
    let parts = serde_json::from_str(parts).map_err(ApiError::SkinConversion)?;
    let target =
        serde_json::from_value(serde_json::Value::String(target.to_owned())).map_err(ApiError::SkinConversion)?;
    let choices = choices
        .map(serde_json::from_str)
        .transpose()
        .map_err(ApiError::SkinConversion)?
        .unwrap_or_default();
    Ok(urg_resources::conversion::convert(&parts, target, &choices))
}

/// The samples a latency and sync self-check took (`syncCheck`, D186), in seconds.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SyncSamples {
    /// From the player's action to the input event.
    pub input: Vec<f64>,
    /// From the input event to the judgment.
    pub judge: Vec<f64>,
    /// From the player's action to the feedback on screen.
    pub visual: Vec<f64>,
    /// From the player's action to the hitsound.
    pub hitsound: Vec<f64>,
    /// The sync offset at moments of the run, later picture positive.
    pub sync: Vec<f64>,
    /// `[seconds played, sync offset]` pairs over a long run, for the drift.
    pub drift: Vec<(f64, f64)>,
    /// The physical measures the host timed outside the app, such as with a microphone, so they are not estimates.
    pub timed: Vec<urg_playback::sync_check::Measure>,
}

/// What a self-check comes to (`syncCheck`, D186).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SyncView {
    /// A summary for each measure with samples, in the order of VISION's table.
    pub summaries: Vec<urg_playback::sync_check::Summary>,
    /// The drift, when the run was long enough.
    pub drift: Option<urg_playback::sync_check::Drift>,
    /// Every figure as a benchmark metric, to put into a report.
    pub metrics: Vec<urg_playback::benchmark::Metric>,
}

/// The address of the share link `link`, JSON as [`urg_protocol::share::Link`] reads, on `server` (D191): a web
/// address, or with `is_app` an `urg://` one that opens the client.
///
/// # Errors
///
/// [`ApiError::ShareJson`] for a link that is not such JSON, and [`ApiError::Share`] for a bad server or setting.
pub fn share_address(server: &str, link: &str, is_app: bool) -> Result<String, ApiError> {
    let link: urg_protocol::share::Link = serde_json::from_str(link).map_err(ApiError::ShareJson)?;
    let address = if is_app {
        urg_protocol::share::app_address(server, &link)?
    } else {
        urg_protocol::share::web_address(server, &link)?
    };
    Ok(address)
}

/// Sums up the samples of a latency and sync self-check (D186): the physical measures are estimates unless
/// `timed` names them.
///
/// # Errors
///
/// [`ApiError::SyncCheck`] for samples that are not such JSON.
pub fn sync_check(samples: &str) -> Result<SyncView, ApiError> {
    use urg_playback::sync_check::{Drift, Measure, Summary};
    let samples: SyncSamples = serde_json::from_str(samples).map_err(ApiError::SyncCheck)?;
    let summaries: Vec<Summary> = Measure::ALL
        .into_iter()
        .filter_map(|measure| {
            let values = match measure {
                Measure::Input => &samples.input,
                Measure::Judge => &samples.judge,
                Measure::Visual => &samples.visual,
                Measure::Hitsound => &samples.hitsound,
                Measure::Sync => &samples.sync,
            };
            let is_estimate = measure.is_physical() && !samples.timed.contains(&measure);
            Summary::of(measure, values, is_estimate)
        })
        .collect();
    let drift = Drift::fit(&samples.drift);
    let mut metrics: Vec<_> = summaries.iter().flat_map(Summary::metrics).collect();
    metrics.extend(drift.iter().flat_map(Drift::metrics));
    Ok(SyncView {
        summaries,
        drift,
        metrics,
    })
}

/// A judgment preset as read, with the settings out of range (`readJudgePreset`, D184).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PresetView {
    /// The preset with every setting filled in and the current format.
    pub preset: urg_gameplay::presets::Preset,
    /// The settings out of range.
    pub problems: Vec<urg_gameplay::presets::Problem>,
    /// The mods a run with the preset records on the ring, as `Preset::mods` gives them (D283).
    pub ring_mods: Vec<urg_gameplay::mods::Mod>,
    /// The mods a run with the preset records on judgment lines.
    pub lines_mods: Vec<urg_gameplay::mods::Mod>,
    /// The finger radius for `ring::TouchJudge` on a device whose calibration leaves the area scale at 1, as
    /// `Preset::finger_radius` gives it (D308); a page multiplies it by its calibration's `area_scale`.
    pub finger_radius: f64,
}

/// Reads a saved or shared judgment preset (D184).
///
/// # Errors
///
/// [`ApiError::Preset`] for text that is not a preset or a preset from a newer format.
pub fn read_judge_preset(text: &str) -> Result<PresetView, ApiError> {
    let mut preset = urg_gameplay::presets::Preset::from_json(text)?;
    preset.format = urg_gameplay::presets::FORMAT;
    let problems = preset.check();
    let ring_mods = preset.mods(urg_gameplay::history::Playfield::Ring);
    let lines_mods = preset.mods(urg_gameplay::history::Playfield::Lines);
    let finger_radius = preset.finger_radius(1.0);
    Ok(PresetView {
        preset,
        problems,
        ring_mods,
        lines_mods,
        finger_radius,
    })
}

/// The options of an embedded `<urg-player>` from its attributes (`embed`, D158).
///
/// # Errors
///
/// [`ApiError::Embed`] for attributes that are not a JSON object of strings.
pub fn embed_options(attributes: &str) -> Result<embed::Embed, ApiError> {
    let attributes: BTreeMap<String, String> = serde_json::from_str(attributes).map_err(ApiError::Embed)?;
    Ok(embed::options(&attributes))
}

fn plugin_api(api: Option<&str>) -> Result<urg_plugin::Version, ApiError> {
    Ok(api.map(str::parse).transpose()?.unwrap_or(urg_plugin::API_VERSION))
}

fn feedback_draft(draft: &str) -> Result<urg_logging::feedback::Draft, ApiError> {
    serde_json::from_str(draft).map_err(ApiError::FeedbackData)
}

fn feedback_name<T: serde::de::DeserializeOwned>(name: &str) -> Result<T, ApiError> {
    serde_json::from_value(serde_json::Value::String(name.to_owned())).map_err(ApiError::FeedbackData)
}

/// An empty private feedback draft in `category`, saved at `now` (`urg_logging::feedback`, D149).
///
/// # Errors
///
/// [`ApiError::FeedbackData`] for a name that is not a category.
pub fn new_feedback_draft(category: &str, now: i64) -> Result<urg_logging::feedback::Draft, ApiError> {
    Ok(urg_logging::feedback::Draft::new(feedback_name(category)?, now))
}

/// Checks that a feedback draft can be sent (D149).
///
/// # Errors
///
/// [`ApiError::FeedbackData`] for JSON that is not a draft, and [`ApiError::Feedback`] for one that cannot be sent.
pub fn check_feedback(draft: &str) -> Result<(), ApiError> {
    Ok(feedback_draft(draft)?.check()?)
}

/// The draft with the attachment at `index` readable by `visibility`; making an attachment with personal
/// information public needs `is_confirmed` (D149).
///
/// # Errors
///
/// [`ApiError::FeedbackData`] for JSON that is not a draft or a name that is not a visibility, and
/// [`ApiError::Feedback`] for an index past the end or a personal attachment made public without confirmation.
pub fn set_feedback_attachment_visibility(
    draft: &str,
    index: usize,
    visibility: &str,
    is_confirmed: bool,
) -> Result<urg_logging::feedback::Draft, ApiError> {
    let mut draft = feedback_draft(draft)?;
    draft.set_attachment_visibility(index, feedback_name(visibility)?, is_confirmed)?;
    Ok(draft)
}

/// What other players may read of a feedback draft, or `None` for private feedback (D149).
///
/// # Errors
///
/// [`ApiError::FeedbackData`] for JSON that is not a draft.
pub fn public_feedback(draft: &str) -> Result<Option<urg_logging::feedback::Draft>, ApiError> {
    Ok(feedback_draft(draft)?.public_view())
}

fn cache_entries(entries: &str) -> Result<Vec<urg_storage::cache::Entry>, ApiError> {
    serde_json::from_str(entries).map_err(ApiError::Cache)
}

/// The keys of the cached items to drop at `now` (`urg_storage::cache::release`, D144), with `limits` as JSON or
/// the memory cache's defaults.
///
/// # Errors
///
/// [`ApiError::Cache`] for entries or limits that are not JSON as [`urg_storage::cache::Entry`] and
/// [`urg_storage::cache::Limits`].
pub fn release_cache(entries: &str, now: i64, limits: Option<&str>) -> Result<Vec<String>, ApiError> {
    let limits = match limits {
        Some(limits) => serde_json::from_str(limits).map_err(ApiError::Cache)?,
        None => urg_storage::cache::Limits::default(),
    };
    Ok(urg_storage::cache::release(&cache_entries(entries)?, now, &limits))
}

/// The keys of the derived items that no longer match `current`, a JSON object of versions (D144).
///
/// # Errors
///
/// [`ApiError::Cache`] for entries or versions that are not such JSON.
pub fn stale_cache(entries: &str, current: &str) -> Result<Vec<String>, ApiError> {
    let current = serde_json::from_str(current).map_err(ApiError::Cache)?;
    Ok(urg_storage::cache::stale(&cache_entries(entries)?, &current))
}

/// How much each category of `entries` takes (D144).
///
/// # Errors
///
/// [`ApiError::Cache`] for entries that are not such JSON.
pub fn cache_usage(entries: &str) -> Result<BTreeMap<String, urg_storage::cache::Usage>, ApiError> {
    Ok(urg_storage::cache::usage(&cache_entries(entries)?))
}

/// The keys of the items that clearing `categories`, a JSON array of names, removes (D144).
///
/// # Errors
///
/// [`ApiError::Cache`] for entries or categories that are not such JSON.
pub fn clear_cache(entries: &str, categories: &str) -> Result<Vec<String>, ApiError> {
    let categories: Vec<String> = serde_json::from_str(categories).map_err(ApiError::Cache)?;
    Ok(urg_storage::cache::clear(&cache_entries(entries)?, &categories))
}

fn background_name<T: serde::de::DeserializeOwned>(name: &str) -> Result<T, ApiError> {
    serde_json::from_value(serde_json::Value::String(name.to_owned())).map_err(ApiError::Background)
}

/// What to do in `scene` when the player leaves by `away` (`urg_platform::background`, D143), with `settings` as
/// JSON or the defaults.
///
/// # Errors
///
/// [`ApiError::Background`] for a scene or way of leaving that is not one of the names, or settings that are not
/// JSON as [`urg_platform::background::Settings`].
pub fn respond_to_leaving(
    scene: &str,
    away: &str,
    settings: Option<&str>,
) -> Result<urg_platform::background::Response, ApiError> {
    let settings = match settings {
        Some(settings) => serde_json::from_str(settings).map_err(ApiError::Background)?,
        None => urg_platform::background::Settings::default(),
    };
    Ok(urg_platform::background::respond(
        background_name(scene)?,
        background_name(away)?,
        &settings,
    ))
}

/// What to do in `scene` when `interruption` happens (D143).
///
/// # Errors
///
/// [`ApiError::Background`] for a scene or interruption that is not one of the names.
pub fn respond_to_interruption(
    scene: &str,
    interruption: &str,
) -> Result<urg_platform::background::Response, ApiError> {
    Ok(urg_platform::background::interrupt(
        background_name(scene)?,
        background_name(interruption)?,
    ))
}

/// Whether a request for `purpose` may go out (`urg_platform::network`, D146), with `settings` as JSON or the
/// defaults.
///
/// # Errors
///
/// [`ApiError::Background`] for a purpose that is not one of the names, or settings that are not JSON as
/// [`urg_platform::network::Settings`].
pub fn network_decision(purpose: &str, settings: Option<&str>) -> Result<urg_platform::network::Decision, ApiError> {
    let settings = match settings {
        Some(settings) => serde_json::from_str(settings).map_err(ApiError::Background)?,
        None => urg_platform::network::Settings::default(),
    };
    Ok(urg_platform::network::decide(background_name(purpose)?, &settings))
}

fn version_policy(policy: Option<&str>) -> Result<urg_editor::versions::Policy, ApiError> {
    policy.map_or(Ok(urg_editor::versions::Policy::default()), |policy| {
        serde_json::from_str(policy).map_err(ApiError::Versions)
    })
}

fn versions(versions: &str) -> Result<Vec<urg_editor::versions::Version>, ApiError> {
    serde_json::from_str(versions).map_err(ApiError::Versions)
}

/// Whether to autosave at `now` (`urg_editor::versions`, D148).
///
/// # Errors
///
/// [`ApiError::Versions`] for state or a policy that is not such JSON.
pub fn autosave_due(state: &str, now: i64, policy: Option<&str>) -> Result<bool, ApiError> {
    let state: urg_editor::versions::Autosave = serde_json::from_str(state).map_err(ApiError::Versions)?;
    Ok(state.is_due(now, &version_policy(policy)?))
}

/// The ids of the automatic backups to delete (D148).
///
/// # Errors
///
/// [`ApiError::Versions`] for versions or a policy that are not such JSON.
pub fn cleanup_versions(list: &str, policy: Option<&str>) -> Result<Vec<String>, ApiError> {
    Ok(urg_editor::versions::cleanup(
        &versions(list)?,
        &version_policy(policy)?,
    ))
}

/// Whether a backup of `content_hash` would only repeat the newest version (D148).
///
/// # Errors
///
/// [`ApiError::Versions`] for versions that are not such JSON.
pub fn is_repeat_version(list: &str, content_hash: &str) -> Result<bool, ApiError> {
    Ok(urg_editor::versions::is_repeat(&versions(list)?, content_hash))
}

/// The id of the version to offer after an unexpected stop, if any (D148).
///
/// # Errors
///
/// [`ApiError::Versions`] for versions that are not such JSON.
pub fn recovery_version(list: &str) -> Result<Option<String>, ApiError> {
    Ok(urg_editor::versions::recovery(&versions(list)?).map(|version| version.id.clone()))
}

fn graphics_name<T: serde::de::DeserializeOwned>(name: &str) -> Result<T, ApiError> {
    serde_json::from_value(serde_json::Value::String(name.to_owned())).map_err(ApiError::Graphics)
}

/// The settings of a quality preset (`urg_platform::graphics`, D147).
///
/// # Errors
///
/// [`ApiError::Graphics`] for a name that is not a preset.
pub fn quality_preset(name: &str) -> Result<urg_platform::graphics::Quality, ApiError> {
    Ok(urg_platform::graphics::Quality::preset(graphics_name(name)?))
}

/// The preset that `quality`, JSON, matches after clamping, or custom (D147).
///
/// # Errors
///
/// [`ApiError::Graphics`] for JSON that is not quality settings.
pub fn match_quality_preset(quality: &str) -> Result<urg_platform::graphics::Preset, ApiError> {
    let quality: urg_platform::graphics::Quality = serde_json::from_str(quality).map_err(ApiError::Graphics)?;
    Ok(quality.clamped().preset_name())
}

/// The frame rate cap on `screen` under `caps`, JSON (D147).
///
/// # Errors
///
/// [`ApiError::Graphics`] for caps that are not such JSON or a screen that is not one of the names.
pub fn frame_cap(caps: &str, screen: &str) -> Result<urg_platform::graphics::Cap, ApiError> {
    let caps: urg_platform::graphics::FrameCaps = serde_json::from_str(caps).map_err(ApiError::Graphics)?;
    Ok(caps.cap(graphics_name(screen)?))
}

/// The present mode for the vertical sync choice among the `supported` ones, a JSON array (D147).
///
/// # Errors
///
/// [`ApiError::Graphics`] for a choice or modes that are not the names.
pub fn present_mode(vsync: &str, supported: &str) -> Result<urg_platform::graphics::PresentMode, ApiError> {
    let supported: Vec<urg_platform::graphics::PresentMode> =
        serde_json::from_str(supported).map_err(ApiError::Graphics)?;
    Ok(urg_platform::graphics::present_mode(graphics_name(vsync)?, &supported))
}

/// The launch record saved as JSON, or a new one.
///
/// # Errors
///
/// Returns [`ApiError::Launches`] for JSON that is not such a record.
pub fn launches(saved: Option<&str>) -> Result<urg_storage::launch::Launches, ApiError> {
    saved.map_or_else(
        || Ok(Default::default()),
        |saved| serde_json::from_str(saved).map_err(ApiError::Launches),
    )
}

/// The safe-mode item of `kind`, `plugin`, `skin` or `graphics`, with `id`.
///
/// # Errors
///
/// Returns [`ApiError::Launches`] for another kind.
pub fn safe_mode_item(kind: &str, id: &str) -> Result<urg_storage::launch::Item, ApiError> {
    let kind = serde_json::from_value(serde_json::Value::String(kind.to_owned())).map_err(ApiError::Launches)?;
    Ok(urg_storage::launch::Item::new(kind, id))
}

/// `after` against `before`, two benchmark reports as JSON.
///
/// # Errors
///
/// Returns [`ApiError::Benchmark`] for JSON that is not such a report.
pub fn compare_benchmarks(before: &str, after: &str) -> Result<urg_playback::benchmark::Comparison, ApiError> {
    let before = serde_json::from_str(before).map_err(ApiError::Benchmark)?;
    let after = serde_json::from_str(after).map_err(ApiError::Benchmark)?;
    Ok(urg_playback::benchmark::compare(&before, &after))
}

/// The files to restore from the backups of `chain` in `categories`, leaving out those `local` already has. Each
/// argument is JSON.
///
/// # Errors
///
/// Returns [`ApiError::BackupData`] for JSON that is not such manifests, categories or files, and
/// [`ApiError::Backup`] when `urg_storage::backup::restore` refuses them.
pub fn plan_restore(chain: &str, categories: &str, local: &str) -> Result<Vec<urg_storage::backup::Step>, ApiError> {
    use urg_storage::backup::{Category, Entry, Manifest};
    let chain: Vec<Manifest> = serde_json::from_str(chain).map_err(ApiError::BackupData)?;
    let categories: Vec<Category> = serde_json::from_str(categories).map_err(ApiError::BackupData)?;
    let local: Vec<Entry> = serde_json::from_str(local).map_err(ApiError::BackupData)?;
    Ok(urg_storage::backup::restore(&chain, &categories, &local)?)
}

/// One of `hits`, a JSON array of hits as [`search_library`] gives them, picked from `seed`.
///
/// # Errors
///
/// Returns [`ApiError::Library`] for JSON that is not such hits.
pub fn pick_card(hits: &str, seed: u64) -> Result<Option<urg_library::Hit>, ApiError> {
    let hits: Vec<urg_library::Hit> = serde_json::from_str(hits).map_err(ApiError::Library)?;
    Ok(urg_library::pick(&hits, seed).cloned())
}

/// Which scores two levels share (D202), from two JSON identities `{package?, content, file?, remote?: {server,
/// chart}}`, as `{history, online, file}`.
///
/// # Errors
///
/// [`ApiError::Library`] for identities that are not such JSON.
pub fn shared_scores(a: &str, b: &str) -> Result<SharedScores, ApiError> {
    let a: urg_library::identity::Identity = serde_json::from_str(a).map_err(ApiError::Library)?;
    let b: urg_library::identity::Identity = serde_json::from_str(b).map_err(ApiError::Library)?;
    Ok(SharedScores {
        history: a.shares_history(&b),
        online: a.shares_online_scores(&b),
        file: a.is_same_file(&b),
    })
}

/// What [`shared_scores`] finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct SharedScores {
    /// The two share their local play history.
    pub history: bool,
    /// The two share online scores, as the same chart on the same server.
    pub online: bool,
    /// The two were read from the same file.
    pub file: bool,
}

/// `links`, a JSON array of chart links, with the link from `source` to `target` added (D202), and whether it was
/// new. Charts of the same content share their history and get no link. `relation` is `converted` or `edited`.
///
/// # Errors
///
/// [`ApiError::Library`] for links or a relation that are not such JSON.
pub fn add_chart_link(
    links: &str,
    source: &str,
    target: &str,
    relation: &str,
) -> Result<(urg_library::identity::Links, bool), ApiError> {
    let mut links: urg_library::identity::Links = serde_json::from_str(links).map_err(ApiError::Library)?;
    let relation = serde_json::from_value(serde_json::Value::String(relation.to_owned())).map_err(ApiError::Library)?;
    let is_added = links.add(source, target, relation);
    Ok((links, is_added))
}

/// The links to and from `hash` and every chart related to it through links (D202), from a JSON array of links.
///
/// # Errors
///
/// [`ApiError::Library`] for links that are not such JSON.
pub fn chart_links(links: &str, hash: &str) -> Result<ChartLinks, ApiError> {
    let links: urg_library::identity::Links = serde_json::from_str(links).map_err(ApiError::Library)?;
    Ok(ChartLinks {
        sources: links.sources(hash).into_iter().cloned().collect(),
        derived: links.derived(hash).into_iter().cloned().collect(),
        related: links.related(hash),
    })
}

/// What [`chart_links`] finds.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChartLinks {
    /// The links to the charts it was made from.
    pub sources: Vec<urg_library::identity::Link>,
    /// The links to the charts made from it.
    pub derived: Vec<urg_library::identity::Link>,
    /// Every chart linked to it through any number of links, in hash order.
    pub related: Vec<String>,
}

fn browse_inputs(
    settings: &str,
    viewport: &str,
    metrics: Option<&str>,
) -> Result<
    (
        urg_library::browse::Settings,
        urg_library::browse::Viewport,
        urg_library::browse::Metrics,
    ),
    ApiError,
> {
    let settings: urg_library::browse::Settings = serde_json::from_str(settings).map_err(ApiError::Browse)?;
    let viewport = serde_json::from_str(viewport).map_err(ApiError::Browse)?;
    let metrics = match metrics {
        Some(metrics) => serde_json::from_str(metrics).map_err(ApiError::Browse)?,
        None => urg_library::browse::Metrics::for_view(settings.view),
    };
    Ok((settings, viewport, metrics))
}

/// The cards to draw among `count` results for the library view `settings`, JSON `{view, paging, page_size,
/// columns}`, and the visible part `viewport`, JSON `{width, height, scroll}`, with the card sizes `metrics`, JSON
/// `{row_height, cell_width}`, or the view's defaults (`urg_library::browse`, D173).
///
/// # Errors
///
/// [`ApiError::Browse`] for settings, a viewport or sizes that are not such JSON.
pub fn library_window(
    count: usize,
    settings: &str,
    viewport: &str,
    metrics: Option<&str>,
) -> Result<urg_library::browse::Shown, ApiError> {
    let (settings, viewport, metrics) = browse_inputs(settings, viewport, metrics)?;
    Ok(urg_library::browse::window(count, &settings, &metrics, &viewport))
}

/// The page and scroll offset to come back to after leaving the library at `place`, JSON `{page, scroll}`, with the
/// selected card at `selected` among `count` results, as [`library_window`] takes the rest (`urg_library::browse`,
/// D173).
///
/// # Errors
///
/// [`ApiError::Browse`] for a place, settings, a viewport or sizes that are not such JSON.
pub fn restore_library_place(
    place: &str,
    selected: Option<usize>,
    count: usize,
    settings: &str,
    viewport: &str,
    metrics: Option<&str>,
) -> Result<urg_library::browse::Restored, ApiError> {
    let place = serde_json::from_str(place).map_err(ApiError::Browse)?;
    let (settings, viewport, metrics) = browse_inputs(settings, viewport, metrics)?;
    Ok(urg_library::browse::restore(
        &place, selected, count, &settings, &metrics, &viewport,
    ))
}

/// The visual mods a scene draws with (`urg_renderer::Visuals`, D312) from the JSON array `mods` of the run's mods,
/// as `urg_gameplay::mods` describes them: Hidden, Sudden, fade out and fade in veil the notes, note size scales
/// them, and hide lines and hide slide tracks leave those parts out. The other mods change nothing drawn here. No
/// mods draw the scene as it is.
///
/// # Errors
///
/// Returns the errors of [`check_mods`].
pub fn scene_visuals(mods: Option<&str>) -> Result<urg_renderer::Visuals, ApiError> {
    let Some(mods) = mods else {
        return Ok(urg_renderer::Visuals::default());
    };
    let mods: Vec<urg_gameplay::mods::Mod> = serde_json::from_str(mods).map_err(ApiError::Mods)?;
    urg_gameplay::mods::check(&mods)?;
    Ok(urg_renderer::Visuals {
        veils: urg_gameplay::mods::veils(&mods),
        note_size: urg_gameplay::mods::note_size(&mods),
        hides_slide_tracks: urg_gameplay::mods::hides_slide_tracks(&mods),
        hides_lines: urg_gameplay::mods::hides_lines(&mods),
    })
}

/// Checks a JSON array of mods as `urg_gameplay::mods` describes them.
///
/// # Errors
///
/// Returns [`ApiError::Mods`] for JSON that is not such an array and [`ApiError::ModSettings`] for a rate, note
/// speed, window scale, touch area scale, note size or human play spread that is not a finite number above zero.
pub fn check_mods(json: &str) -> Result<ModCheckJson, ApiError> {
    let mods: Vec<urg_gameplay::mods::Mod> = serde_json::from_str(json).map_err(ApiError::Mods)?;
    urg_gameplay::mods::check(&mods)?;
    let blockers = urg_gameplay::mods::best_blockers(&mods);
    Ok(ModCheckJson {
        conflicts: urg_gameplay::mods::conflicts(&mods),
        counts_for_best: blockers.is_empty(),
        blockers,
        categories: mods.iter().map(urg_gameplay::mods::Mod::category).collect(),
        auto_kinds: urg_gameplay::mods::auto_kinds(&mods),
        plays_slides: urg_gameplay::mods::plays_slides(&mods),
        plays_touches: urg_gameplay::mods::plays_touches(&mods),
    })
}

fn snap_beat_text(beat: &str) -> Result<urg_core::Rational, ApiError> {
    beat.parse().map_err(ApiError::SnapBeat)
}

/// `beat`, such as `"3/2"`, moved to the nearest line of a grid of `divisions` parts per beat
/// (`urg_editor::snap`, D178).
///
/// # Errors
///
/// [`ApiError::SnapBeat`] for a beat that cannot be read and [`ApiError::Snap`] for a grid that cannot be made or a
/// beat too large to snap.
pub fn snap_beat(beat: &str, divisions: u32) -> Result<urg_core::Rational, ApiError> {
    Ok(urg_editor::snap::Grid::new(divisions)?.snap(snap_beat_text(beat)?)?)
}

/// `beat` moved by `steps` steps of a grid of `divisions` parts per beat (`urg_editor::snap`, D178).
///
/// # Errors
///
/// As [`snap_beat`].
pub fn step_beat(beat: &str, divisions: u32, steps: i64) -> Result<urg_core::Rational, ApiError> {
    Ok(urg_editor::snap::Grid::new(divisions)?.step(snap_beat_text(beat)?, steps)?)
}

/// The slide segments from key `start` (1 to 8) that `stroke`, a JSON array of `[x, y]` points in ring
/// coordinates, could mean, best first (`urg_editor::draw::fit_slide`, D244).
///
/// # Errors
///
/// [`ApiError::Key`] for a key outside 1 to 8 and [`ApiError::Stroke`] for a stroke that cannot be read.
pub fn fit_slide(start: u8, stroke: &str) -> Result<Vec<urg_editor::draw::SlideFit>, ApiError> {
    let start = urg_urc::ring::Key::new(start)?;
    let points: Vec<[f64; 2]> = serde_json::from_str(stroke).map_err(ApiError::Stroke)?;
    let points: Vec<urg_urc::geometry::Point> = points
        .into_iter()
        .map(|[x, y]| urg_urc::geometry::Point { x, y })
        .collect();
    Ok(urg_editor::draw::fit_slide(start, &points))
}

/// Where the drag `drag`, JSON `{origin, units_per_beat, grid}`, puts the held note after the pointer moved
/// `distance` units (`urg_editor::snap::Drag`, D178).
///
/// # Errors
///
/// [`ApiError::SnapDrag`] for a drag that cannot be read and [`ApiError::Snap`] for a distance that does not fit.
pub fn drag_beat(drag: &str, distance: f64, fine: bool) -> Result<urg_core::Rational, ApiError> {
    let drag: urg_editor::snap::Drag = serde_json::from_str(drag).map_err(ApiError::SnapDrag)?;
    Ok(drag.beat(distance, fine)?)
}

/// The coarsest grid, in divisions per beat, that every one of `beats` is on (`urg_editor::snap`, D178).
///
/// # Errors
///
/// [`ApiError::SnapBeat`] for a beat that cannot be read.
pub fn finest_division(beats: &[String]) -> Result<Option<u32>, ApiError> {
    let beats = beats
        .iter()
        .map(|beat| snap_beat_text(beat))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(urg_editor::snap::finest_division(beats).map(urg_editor::snap::Grid::divisions))
}
