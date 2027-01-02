//! Portable records for an offline library. A record contains metadata and digests, never file contents
//! or host paths. Managed originals belong to the storage backend. Recent previews need no file copy.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use urg_playback::{Bookmark, Bookmarks, MAX_OFFSET, SAME_BOOKMARK};
use urg_urc::Document;
use urg_urc::source::{sha256_hex, try_sha256_hex};

use crate::Card;

const HASH_CHUNK_BYTES: usize = 256 * 1024;

/// A chart or one explicitly selected attachment. The name is for matching assets, never a host path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    /// Relative name as supplied to the reader.
    pub name: String,
    /// Byte count of the original.
    pub bytes: u64,
    /// SHA-256 of the unmodified bytes, in lowercase hex.
    pub hash: String,
}

impl File {
    /// Describe one original without retaining it.
    pub fn describe(name: &str, contents: &[u8]) -> Self {
        let Ok(file) = Self::try_describe(name, contents, || Ok::<_, std::convert::Infallible>(()));
        file
    }

    /// Describe an original, letting the caller interrupt a long read between blocks of bytes.
    ///
    /// # Errors
    ///
    /// Returns the first error from `check` without producing a partial file record.
    pub fn try_describe<E>(name: &str, contents: &[u8], mut check: impl FnMut() -> Result<(), E>) -> Result<Self, E> {
        let chunks = contents.chunks(HASH_CHUNK_BYTES).map(|chunk| check().map(|()| chunk));
        Ok(Self {
            name: name.to_owned(),
            bytes: contents.len() as u64,
            hash: try_sha256_hex(chunks)?,
        })
    }

    /// Whether these are the exact bytes identified by this record.
    pub fn matches(&self, contents: &[u8]) -> bool {
        self.bytes == contents.len() as u64 && self.hash == sha256_hex(contents)
    }

    fn valid(&self) -> bool {
        self.hash.len() == 64
            && self
                .hash
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            && urg_urc::validate::check_relative_path(&self.name).is_ok()
    }
}

/// A package in its original format, including sidecars for a loose chart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    /// The first file is the chart. Subsequent entries are the explicitly selected media in name order.
    pub files: Vec<File>,
    /// Optional reader-specific level, distinct from the selected chart ID of a multi-level package.
    pub selector: Option<String>,
}

/// Why a local record cannot be used. Do not replace a valid record with invalid imported data.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A name, digest, file order or byte count is invalid.
    #[error("invalid set of original files")]
    Files,
    /// Cannot serialize the package identity.
    #[error("cannot encode the original file list")]
    Identity(#[from] serde_json::Error),
    /// A record does not match its files.
    #[error("the library key does not match the package")]
    Key,
    /// A level was lost, duplicated or selected outside the package.
    #[error("invalid library difficulty")]
    Difficulty,
    /// A bookmark refers to another package or is out of order.
    #[error("invalid chart bookmarks")]
    Bookmarks,
    /// A visual correction refers to another difficulty or exceeds the calibration range.
    #[error("invalid chart visual offset")]
    VisualOffset,
    /// An unfinished position has no corresponding visit or difficulty, or is not a finite time.
    #[error("invalid chart resume position")]
    Resume,
    /// A difficulty has empty or invalid view preferences, or no longer exists.
    #[error("invalid chart view overrides")]
    ViewOverrides,
}

impl Package {
    /// Preserve the chart's role and sort sidecars independently of the file picker's order.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Files`] for missing, duplicate or invalid names, invalid digests or byte count overflow.
    pub fn new(mut files: Vec<File>, selector: Option<String>) -> Result<Self, Error> {
        if let Some((_, rest)) = files.split_first_mut() {
            rest.sort_by(|a, b| a.name.cmp(&b.name));
        }
        let package = Self { files, selector };
        package.check()?;
        Ok(package)
    }

    fn check(&self) -> Result<(), Error> {
        let (primary, rest) = self.files.split_first().ok_or(Error::Files)?;
        if !self.files.iter().all(File::valid)
            || rest.iter().any(|file| file.name == primary.name)
            || rest.windows(2).any(|w| w[0].name >= w[1].name)
            || self.bytes().is_none()
        {
            return Err(Error::Files);
        }
        Ok(())
    }

    /// Total size of all originals, or `None` if their sum overflows.
    pub fn bytes(&self) -> Option<u64> {
        self.files
            .iter()
            .try_fold(0_u64, |sum, file| sum.checked_add(file.bytes))
    }

    /// Stable identity for this set of named files. Hash the compact JSON array of name/digest pairs, as in
    /// the web player. A reader-specific selector, when present, separates independent imports of the same file.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid package data or if the identity cannot be serialized.
    pub fn key(&self) -> Result<String, Error> {
        self.check()?;
        let pairs: Vec<_> = self.files.iter().map(|file| (&file.name, &file.hash)).collect();
        let bytes = match &self.selector {
            None => serde_json::to_vec(&pairs)?,
            Some(selector) => serde_json::to_vec(&(pairs, selector))?,
        };
        Ok(sha256_hex(&bytes))
    }
}

/// Which tap replaces each falling Flick in the ring preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RingFlicks {
    /// Replace a Flick with a Break EX tap.
    BreakEx,
    /// Keep only the Break flag.
    Break,
    /// Keep only the EX flag.
    Ex,
    /// Use an ordinary tap.
    Tap,
    /// Keep the Flick action at its projected ring key.
    Key,
    /// Keep the Flick on its original line.
    Line,
}

/// How consecutive falling Drags appear in the ring preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RingDrags {
    /// Merge adjacent trails into one path, hold or tap where possible.
    Slide,
    /// Replace each Drag with an independent EX tap.
    Tap,
    /// Keep independent Drags at their projected ring keys.
    Key,
    /// Keep independent Drags on their original lines.
    Line,
}

/// Where the ring preview samples the position of a note on a moving line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RingLanes {
    /// Use the on-screen position at judgment, including the line hierarchy.
    Screen,
    /// Ignore the movement of the line and its parents.
    Line,
}

/// How a ring slide appears in the falling preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlideStyle {
    /// Follow each track on the main line.
    Track,
    /// Follow each track on a secondary line.
    Floating,
    /// Keep the original slide path and head on the ring.
    Original,
    /// Map the track to independently judged Drags.
    Independent,
}

/// Replace a whole falling path, keeping its head.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathFlick {
    /// Keep the path.
    None,
    /// Replace it at the first movement after the wait.
    Start,
    /// Replace it at the end of the final segment.
    End,
}

/// Replace only part of an independent Drag sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DragFlick {
    /// Keep all notes as mapped.
    None,
    /// Turn a visible slide head into a Flick.
    Head,
    /// Turn the final Drag of each track into a Flick.
    End,
}

/// Where the active view displays grade text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradePosition {
    /// At the judged position.
    Hit,
    /// By the combo.
    Combo,
    /// Hide the text.
    Hidden,
}

/// How to label a Critical Perfect on the ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerfectLabel {
    /// Shorten Critical Perfect to Perfect.
    Perfect,
    /// Spell out the full grade.
    Critical,
}

/// What to show when a Break scores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BreakLabel {
    /// Show the earned points.
    Score,
    /// Show the grade.
    Grade,
}

/// Whether to label the start of a ring Hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldLabel {
    /// Only at settlement.
    End,
    /// Include the initial press.
    Both,
}

/// A ring grade threshold. Apply to the original grade before shortening its label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RingFilter {
    /// Show all grades.
    All,
    /// Exclude Critical Perfect.
    BelowCp,
    /// Show Great, Good and Miss.
    BelowPerfect,
    /// Show Good and Miss.
    BelowGreat,
    /// Show only missed notes.
    Miss,
    /// Hide all grades.
    Off,
}

/// Grade thresholds available on falling notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineFilter {
    /// Show all grades.
    All,
    /// Show Good, Bad and Miss.
    BelowPerfect,
    /// Show Bad and Miss.
    BelowGood,
    /// Show only missed notes.
    Miss,
    /// Hide all grades.
    Off,
}

/// Static artwork behind the chart. Videos and the library cover remain unfiltered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverBlur {
    /// Use the original artwork at its normal resolution.
    Off,
    /// A mild blur to soften sharp edges.
    Light,
    /// The initial background treatment on both hosts.
    #[default]
    Soft,
    /// Spread bright shapes more widely.
    Strong,
}

/// Aspect of a native falling canvas. Does not affect approximated layouts or alter the chart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineAspect {
    /// Use the chart's aspect limit if present. Phira packages default to a 16:9 limit.
    #[default]
    Chart,
    /// Keep the unmodified coordinates of the original chart format.
    Original,
    /// Fit the available stage, including the space remaining beside open panels.
    Screen,
    /// Fixed 16:9.
    #[serde(rename = "16:9")]
    Ratio16x9,
    /// Fixed 16:10.
    #[serde(rename = "16:10")]
    Ratio16x10,
    /// Fixed 4:3.
    #[serde(rename = "4:3")]
    Ratio4x3,
    /// Fixed 1:1.
    #[serde(rename = "1:1")]
    Ratio1x1,
    /// Fixed 9:16.
    #[serde(rename = "9:16")]
    Ratio9x16,
}

/// How to color a plain judgment line without an authored color (D886).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineIndicator {
    /// Follow the skin's colors for all Perfect and Full Combo.
    #[default]
    ApFc,
    /// Never show progress through the line's color.
    White,
    /// Follow the remaining achievement, starting at 101%.
    Achievement,
    /// Follow the lowest judgment so far.
    Judgment,
}

/// Arrow placement along connected ring Slide segments (D891).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlideSpacing {
    /// Lay out each section independently, leaving its endpoints clear.
    #[default]
    Classic,
    /// Also put an arrow where consecutive arcs on the judgment circle meet.
    ArcFill,
    /// Space arrows by the length of the whole path.
    Continuous,
}

/// Statistic shown at a selected ring HUD position.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RingMeter {
    /// Current achievement.
    #[default]
    Achievement,
    /// Maximum achievement still possible including future Break bonuses.
    Maximum,
    /// All consecutive hits.
    Combo,
    /// Remaining base points plus earned Break bonuses.
    FromBase,
    /// Earned classic achievement.
    Classic,
    /// Remaining base points plus earned classic bonuses.
    ClassicBase,
    /// Points already lost from the maximum DX score.
    DxLoss,
    /// Points available to lose before a star is lost.
    DxRank,
    /// Margin above 97%.
    SBorder,
    /// Margin above 99%.
    SsBorder,
    /// Margin above 100%.
    SssBorder,
    /// Consecutive Perfect or better hits.
    PerfectCombo,
    /// Consecutive Critical Perfect hits.
    CriticalCombo,
}

/// How simulated contacts are distinguished from idle ring areas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SensorStyle {
    /// Thin idle contours, stronger active contours.
    #[default]
    Outline,
    /// A neutral shade that darkens under each finger.
    Brightness,
    /// Blue idle areas and red pressed areas.
    Classic,
}

/// Contact geometry shown over the ring, independent of the touch map and trails.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TouchRadius {
    /// No contact geometry.
    #[default]
    Off,
    /// Draw only a center mark and the simulated radius.
    Base,
    /// Include the perimeter samples used for touch coverage.
    All,
}

/// Which ring areas show a brief press effect. D is excluded from every pulse mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AreaFeedback {
    /// Only the eight outer A areas.
    #[default]
    Outer,
    /// B, C and E areas.
    Inner,
    /// All eligible areas.
    All,
    /// No pulses.
    Off,
}

/// Song-time visibility of falling notes, independent of scroll speed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineFade {
    /// Follow the chart's own opacity.
    #[default]
    Off,
    /// Appear shortly before the onset.
    FadeIn,
    /// Disappear shortly before the onset.
    FadeOut,
}

/// Reflection in the selected playfield, independent of the source chart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mirror {
    /// Preserve the original positions.
    #[default]
    Off,
    /// Swap the left and right halves.
    Horizontal,
    /// Swap the upper and lower halves.
    Vertical,
    /// Reflect on both axes, equivalent to a half turn.
    Both,
}

impl Mirror {
    /// Whether to reverse x and y respectively.
    #[must_use]
    pub fn axes(self) -> [bool; 2] {
        [
            matches!(self, Self::Horizontal | Self::Both),
            matches!(self, Self::Vertical | Self::Both),
        ]
    }
}

/// Rotation in whole keys. Both turn directions are kept for the settings menu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "i8")]
pub struct RingRotation(i8);

impl TryFrom<i8> for RingRotation {
    type Error = &'static str;

    fn try_from(steps: i8) -> Result<Self, Self::Error> {
        (-7..=7)
            .contains(&steps)
            .then_some(Self(steps))
            .ok_or("ring rotation must be between -7 and 7")
    }
}

impl RingRotation {
    /// Signed clockwise steps of 45 degrees each.
    #[must_use]
    pub fn steps(self) -> i8 {
        self.0
    }
}

mod feedback;
pub use feedback::{Adjustment, Feedback};
mod hit_levels;
pub use hit_levels::{HitGroup, HitLevels};

/// Explicit preferences for one difficulty, shared between views or specific to a playfield.
/// Absence means inheritance, even when the current global value equals an explicit value.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ViewOverrides {
    /// Signed percentage points added to the global music gain on this chart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub music_offset: Option<i8>,
    /// Apply the measured loudness correction before the final music fader limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normalize_music: Option<bool>,
    /// Relative hit gains, inherited independently of the master hit volume.
    #[serde(skip_serializing_if = "HitLevels::is_empty")]
    pub hit_levels: HitLevels,
    /// Artwork and movie brightness, in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<f64>,
    /// Suppress all videos on this chart. A false value still respects the host's video switch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_video: Option<bool>,
    /// Ring tap and hold speed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring_speed: Option<f64>,
    /// Ring touch and touch hold speed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub touch_speed: Option<f64>,
    /// Ring note growth per unit of travel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appear_rate: Option<f64>,
    /// Signed Slide arrow fade-in offset in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slide_fade_ms: Option<i16>,
    /// Falling scroll multiplier.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll: Option<f64>,
    /// Map ring touches to the judgment line in the falling playfield.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub touch_line: Option<bool>,
    /// Turn falling Break taps and Slide heads into Flicks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub break_flick: Option<bool>,
    /// Mark ring notes and Slide tracks as Breaks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all_break: Option<bool>,
    /// Mark ring notes and Slide heads as EX.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all_ex: Option<bool>,
    /// Replace presses and holds on ring keys with Touches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all_touch: Option<bool>,
    /// Which tap replaces each falling Flick in the ring preview.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring_flicks: Option<RingFlicks>,
    /// How consecutive falling Drags appear in the ring preview.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring_drags: Option<RingDrags>,
    /// Where the ring preview samples the position of a note on a moving line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring_lanes: Option<RingLanes>,
    /// How a ring slide appears in the falling preview.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slide_style: Option<SlideStyle>,
    /// Replace a whole falling path, keeping its head.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_flick: Option<PathFlick>,
    /// Replace only part of an independent Drag sequence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drag_flick: Option<DragFlick>,
    /// Where ring judgments appear.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring_grade: Option<GradePosition>,
    /// Where falling judgments appear.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_grade: Option<GradePosition>,
    /// How to label a Critical Perfect on the ring.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub perfect_label: Option<PerfectLabel>,
    /// What to show when a Break scores.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub break_label: Option<BreakLabel>,
    /// Whether to label the start of a ring Hold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold_label: Option<HoldLabel>,
    /// Which regular ring grades to show.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note_filter: Option<RingFilter>,
    /// Which Touch grades to show.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub touch_filter: Option<RingFilter>,
    /// Which path grades to show.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slide_filter: Option<RingFilter>,
    /// Which Break grades to show.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub break_filter: Option<RingFilter>,
    /// When to show a real timing direction on non-Break hits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fast_late: Option<RingFilter>,
    /// When to show a real timing direction on Break hits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub break_fast_late: Option<RingFilter>,
    /// Which falling grades to show.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_filter: Option<LineFilter>,
    /// Visibility as falling notes approach their onset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_fade: Option<LineFade>,
    /// Areas that pulse when a simulated finger enters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area_feedback: Option<AreaFeedback>,
    /// Whether to draw the simulated contact radius and samples.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub touch_radius: Option<TouchRadius>,
    /// Color scheme of the ring touch map.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sensor_style: Option<SensorStyle>,
    /// Main ring reading in the score area.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring_primary: Option<RingMeter>,
    /// Optional second ring reading in the score area.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring_secondary: Option<RingMeter>,
    /// Reading behind the notes in the middle of the ring.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring_center: Option<RingMeter>,
    /// Arrow placement at joints on a chained ring Slide.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slide_spacing: Option<SlideSpacing>,
    /// Fallback color of a plain judgment line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_indicator: Option<LineIndicator>,
    /// Signed rotation in steps of one ring key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring_rotation: Option<RingRotation>,
    /// Axes to reflect before turning ring keys.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ring_mirror: Option<Mirror>,
    /// Axes to reflect in the falling playfield.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_mirror: Option<Mirror>,
    /// Aspect of the native falling canvas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_aspect: Option<LineAspect>,
    /// How strongly to soften the background illustration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_blur: Option<CoverBlur>,
    /// Placement of key grades near the rim, in percent. Zero hides them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outer_distance: Option<u8>,
    /// Placement of Touch grades, in percent. Zero hides them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inner_distance: Option<u8>,
    /// Grade and hit visuals when previewing the ring.
    #[serde(skip_serializing_if = "Feedback::is_empty")]
    pub ring_feedback: Feedback,
    /// Grade and hit visuals when previewing falling notes.
    #[serde(skip_serializing_if = "Feedback::is_empty")]
    pub line_feedback: Feedback,
}

impl ViewOverrides {
    fn valid(self) -> bool {
        [self.ring_speed, self.touch_speed, self.scroll, self.appear_rate]
            .into_iter()
            .flatten()
            .all(|speed| speed.is_finite() && speed > 0.0)
            && self.music_offset.is_none_or(|value| (-100..=100).contains(&value))
            && self.brightness.is_none_or(|value| (0.0..=100.0).contains(&value))
            && self.outer_distance.is_none_or(|value| value <= 100)
            && self.inner_distance.is_none_or(|value| value <= 100)
            && self.ring_feedback.valid_for(true)
            && self.line_feedback.valid_for(false)
    }

    /// Fill gaps from a backup without overriding a value chosen on this device.
    pub fn fill_missing(&mut self, other: Self) {
        self.music_offset = self.music_offset.or(other.music_offset);
        self.normalize_music = self.normalize_music.or(other.normalize_music);
        self.hit_levels = self.hit_levels.over(other.hit_levels);
        self.brightness = self.brightness.or(other.brightness);
        self.skip_video = self.skip_video.or(other.skip_video);
        self.ring_speed = self.ring_speed.or(other.ring_speed);
        self.touch_speed = self.touch_speed.or(other.touch_speed);
        self.appear_rate = self.appear_rate.or(other.appear_rate);
        self.slide_fade_ms = self.slide_fade_ms.or(other.slide_fade_ms);
        self.scroll = self.scroll.or(other.scroll);
        self.touch_line = self.touch_line.or(other.touch_line);
        self.break_flick = self.break_flick.or(other.break_flick);
        self.all_break = self.all_break.or(other.all_break);
        self.all_ex = self.all_ex.or(other.all_ex);
        self.all_touch = self.all_touch.or(other.all_touch);
        self.ring_flicks = self.ring_flicks.or(other.ring_flicks);
        self.ring_drags = self.ring_drags.or(other.ring_drags);
        self.ring_lanes = self.ring_lanes.or(other.ring_lanes);
        self.slide_style = self.slide_style.or(other.slide_style);
        self.path_flick = self.path_flick.or(other.path_flick);
        self.drag_flick = self.drag_flick.or(other.drag_flick);
        self.ring_grade = self.ring_grade.or(other.ring_grade);
        self.line_grade = self.line_grade.or(other.line_grade);
        self.perfect_label = self.perfect_label.or(other.perfect_label);
        self.break_label = self.break_label.or(other.break_label);
        self.hold_label = self.hold_label.or(other.hold_label);
        self.note_filter = self.note_filter.or(other.note_filter);
        self.touch_filter = self.touch_filter.or(other.touch_filter);
        self.slide_filter = self.slide_filter.or(other.slide_filter);
        self.break_filter = self.break_filter.or(other.break_filter);
        self.fast_late = self.fast_late.or(other.fast_late);
        self.break_fast_late = self.break_fast_late.or(other.break_fast_late);
        self.line_filter = self.line_filter.or(other.line_filter);
        self.line_fade = self.line_fade.or(other.line_fade);
        self.area_feedback = self.area_feedback.or(other.area_feedback);
        self.touch_radius = self.touch_radius.or(other.touch_radius);
        self.sensor_style = self.sensor_style.or(other.sensor_style);
        self.ring_primary = self.ring_primary.or(other.ring_primary);
        self.ring_secondary = self.ring_secondary.or(other.ring_secondary);
        self.ring_center = self.ring_center.or(other.ring_center);
        self.slide_spacing = self.slide_spacing.or(other.slide_spacing);
        self.line_indicator = self.line_indicator.or(other.line_indicator);
        self.ring_rotation = self.ring_rotation.or(other.ring_rotation);
        self.ring_mirror = self.ring_mirror.or(other.ring_mirror);
        self.line_mirror = self.line_mirror.or(other.line_mirror);
        self.line_aspect = self.line_aspect.or(other.line_aspect);
        self.cover_blur = self.cover_blur.or(other.cover_blur);
        self.outer_distance = self.outer_distance.or(other.outer_distance);
        self.inner_distance = self.inner_distance.or(other.inner_distance);
        self.ring_feedback = self.ring_feedback.over(other.ring_feedback);
        self.line_feedback = self.line_feedback.over(other.line_feedback);
    }
}

/// The index data of one package, including per-difficulty bookmarks. A host may keep a record when the
/// originals are missing, for example after restoring an index-only backup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Searchable metadata, including the package key and favorite flag.
    pub card: Card,
    /// The selected chart and all files necessary to reopen it.
    pub package: Package,
    /// The chart ID of each level, in the order of [`Card::levels`].
    pub ids: Vec<String>,
    /// Most recently selected difficulty.
    pub selected: String,
    /// Last successful preview in Unix milliseconds. Clearing history sets it to `None`.
    pub last_opened: Option<i64>,
    /// Whether the backend has retained the original bytes separately from the index.
    pub managed: bool,
    /// Named song positions by chart ID.
    pub marks: BTreeMap<String, Vec<Bookmark>>,
    /// Additional visual correction in wall milliseconds by difficulty. Positive values advance the image.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub visual_offsets_ms: BTreeMap<String, i32>,
    /// Unfinished playback in song seconds per difficulty. Clearing recent visits removes these positions.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub resume_seconds: BTreeMap<String, f64>,
    /// Sparse per-playfield preferences by difficulty, independent of recent visits.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub view_overrides: BTreeMap<String, ViewOverrides>,
}

fn valid_visual_offset(ms: i32) -> bool {
    f64::from(ms).abs() <= MAX_OFFSET * 1000.0
}

/// The immutable part of a local index entry. Reuse only for the same parsed document.
/// Building it computes every level's content hash. It contains no visit history or personal settings.
#[derive(Clone, Debug)]
pub struct EntryTemplate {
    card: Card,
    ids: Vec<String>,
}

impl EntryTemplate {
    /// Summarize a document once, before any difficulty is added to the catalog.
    pub fn new(document: &Document, format: &str) -> Self {
        let Ok(template) = Self::try_new(document, format, || Ok::<_, std::convert::Infallible>(()));
        template
    }

    /// Check for cancellation before summarizing each level of a multi-chart package.
    ///
    /// # Errors
    ///
    /// Returns the first error from `check` without publishing a partial template.
    pub fn try_new<E>(document: &Document, format: &str, check: impl FnMut() -> Result<(), E>) -> Result<Self, E> {
        Ok(Self {
            card: Card::try_of("", document, format, 0, check)?,
            ids: document.charts.iter().map(|chart| chart.id.clone()).collect(),
        })
    }

    /// Create a fresh visit after a successful preview, without carrying over any earlier user's state.
    ///
    /// # Errors
    ///
    /// Returns an error if the package or selected difficulty is invalid.
    pub fn opened(&self, package: Package, source: &str, selected: &str, now: i64) -> Result<Entry, Error> {
        let key = package.key()?;
        self.clone().visit(package, key, source, selected, now)
    }

    fn visit(self, package: Package, key: String, source: &str, selected: &str, now: i64) -> Result<Entry, Error> {
        let mut card = self.card;
        card.id = key;
        card.added_at = now;
        if card.title.trim().is_empty() {
            card.title.clone_from(&package.files[0].name);
        }
        card.source = source.to_owned();
        let entry = Entry {
            card,
            package,
            ids: self.ids,
            selected: selected.to_owned(),
            last_opened: Some(now),
            managed: false,
            marks: BTreeMap::new(),
            visual_offsets_ms: BTreeMap::new(),
            resume_seconds: BTreeMap::new(),
            view_overrides: BTreeMap::new(),
        };
        entry.check()?;
        Ok(entry)
    }
}

impl Entry {
    /// Index a successful preview without implicitly importing the files.
    /// For repeated visits to the same immutable document, reuse an [`EntryTemplate`].
    ///
    /// # Errors
    ///
    /// Returns an error if the package or selected difficulty is invalid.
    pub fn opened(
        package: Package,
        document: &Document,
        format: &str,
        source: &str,
        selected: &str,
        now: i64,
    ) -> Result<Self, Error> {
        let key = package.key()?;
        EntryTemplate::new(document, format).visit(package, key, source, selected, now)
    }

    /// Validate an index entry before trusting names or using the selected difficulty.
    ///
    /// # Errors
    ///
    /// Reports malformed files, identity mismatches, invalid levels, progress, bookmarks or visual adjustments.
    pub fn check(&self) -> Result<(), Error> {
        if self.package.key()? != self.card.id {
            return Err(Error::Key);
        }
        let ids: BTreeSet<_> = self.ids.iter().map(String::as_str).collect();
        if ids.len() != self.card.levels.len() || ids.len() != self.ids.len() || !ids.contains(self.selected.as_str()) {
            return Err(Error::Difficulty);
        }
        for (id, &ms) in &self.visual_offsets_ms {
            if !ids.contains(id.as_str()) || ms == 0 || !valid_visual_offset(ms) {
                return Err(Error::VisualOffset);
            }
        }
        for (id, &at) in &self.resume_seconds {
            if self.last_opened.is_none() || !ids.contains(id.as_str()) || !at.is_finite() {
                return Err(Error::Resume);
            }
        }
        for (id, &prefs) in &self.view_overrides {
            if !ids.contains(id.as_str()) || prefs == ViewOverrides::default() || !prefs.valid() {
                return Err(Error::ViewOverrides);
            }
        }
        for (id, marks) in &self.marks {
            if !ids.contains(id.as_str())
                || marks.iter().any(|mark| !mark.position.is_finite())
                || marks.windows(2).any(|w| w[1].position - w[0].position <= SAME_BOOKMARK)
            {
                return Err(Error::Bookmarks);
            }
        }
        Ok(())
    }

    /// Select the previously active difficulty's bookmarks.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Bookmarks`] if any position is non-finite.
    pub fn bookmarks(&self) -> Result<Bookmarks, Error> {
        Bookmarks::from_list(self.marks.get(&self.selected).into_iter().flatten().cloned())
            .map_err(|_| Error::Bookmarks)
    }

    /// Save bookmarks only for the selected difficulty, keeping the others unchanged.
    pub fn set_bookmarks(&mut self, bookmarks: &Bookmarks) {
        if bookmarks.list().is_empty() {
            self.marks.remove(&self.selected);
        } else {
            self.marks.insert(self.selected.clone(), bookmarks.list().to_vec());
        }
    }

    /// Return only the preferences explicitly set for the current chart.
    pub fn overrides(&self) -> ViewOverrides {
        self.view_overrides.get(&self.selected).copied().unwrap_or_default()
    }

    /// Change selected fields for the current chart, omitting a fully inherited row.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ViewOverrides`] without changing the entry for a missing chart or invalid value.
    pub fn edit_overrides(&mut self, edit: impl FnOnce(&mut ViewOverrides)) -> Result<(), Error> {
        let mut prefs = self.overrides();
        edit(&mut prefs);
        if !self.ids.contains(&self.selected) || !prefs.valid() {
            return Err(Error::ViewOverrides);
        }
        if prefs == ViewOverrides::default() {
            self.view_overrides.remove(&self.selected);
        } else {
            self.view_overrides.insert(self.selected.clone(), prefs);
        }
        Ok(())
    }

    /// Additional visual correction for the selected chart, independent of the host's calibration.
    pub fn visual_offset_ms(&self) -> i32 {
        self.visual_offsets_ms.get(&self.selected).copied().unwrap_or_default()
    }

    /// Set the selected chart's correction or remove it with zero. Does not change the source or package key.
    ///
    /// # Errors
    ///
    /// Returns [`Error::VisualOffset`] if the selection is invalid or the correction exceeds [`MAX_OFFSET`].
    pub fn set_visual_offset_ms(&mut self, ms: i32) -> Result<(), Error> {
        if !self.ids.contains(&self.selected) || !valid_visual_offset(ms) {
            return Err(Error::VisualOffset);
        }
        if ms == 0 {
            self.visual_offsets_ms.remove(&self.selected);
        } else {
            self.visual_offsets_ms.insert(self.selected.clone(), ms);
        }
        Ok(())
    }

    /// Returns a saved point strictly inside the current chart, including its negative lead-in.
    pub fn resume_position(&self, start: f64, end: f64) -> Option<f64> {
        self.last_opened?;
        self.resume_seconds
            .get(&self.selected)
            .copied()
            .filter(|&at| start < at && at < end)
    }

    /// Forget the visit. Returns whether the index should retain this record for another reason.
    pub fn clear_recent(&mut self) -> bool {
        self.last_opened = None;
        self.resume_seconds.clear();
        self.managed
            || self.card.favorite
            || !self.visual_offsets_ms.is_empty()
            || !self.view_overrides.is_empty()
            || self.marks.values().any(|marks| !marks.is_empty())
    }
}

#[cfg(test)]
mod tests;
