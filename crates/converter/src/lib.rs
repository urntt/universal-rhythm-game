//! Converting charts between gameplay styles, with a report of everything that changed.
//!
//! Format adapters only translate files to and from URC. This crate changes what a chart is played on: it turns a
//! ring playfield (Simai) into a judgment line playfield (RPE) and back. Every object that cannot be carried over
//! exactly gets an entry in the [`Report`], which points at the source object and lists the objects made from it.
//!
//! [`Strategy::Strict`] stops at the first entry that loses or approximates gameplay content. The other strategies
//! convert everything they can and report the rest: [`Strategy::BestEffort`] by default, [`Strategy::Gameplay`]
//! keeping notes where players of the target expect them, and [`Strategy::Presentation`] adding helper lines and fake
//! notes that recreate effects of the source, such as spinning stars. [`Options`] picks between the reasonable answers
//! of rules that have more than one, such as what a flick becomes on the ring; each strategy has its own defaults for
//! them. [`html`] writes a report as a page to read in a browser, [`diff`] lists what differs between two
//! documents, and [`transform`] mirrors or rotates a chart.
//!
//! # Examples
//!
//! ```
//! use urg_converter::{FlickMapping, Options, Strategy, Target, convert, convert_with};
//! use urg_format_simai::Simai;
//! use urg_urc::ChartFormat;
//!
//! let imported = Simai.import(b"&inote_5=(120){4}1,2,3-7[8:1],E\n")?;
//! let (converted, report) = convert(&imported.document, Target::Lines, Strategy::BestEffort)?;
//! assert!(converted.charts[0].lines.is_some());
//! // The slide became drags, and the report says so, pointing at its object ID.
//! assert!(report.entries.iter().any(|entry| entry.diagnostic.code == "convert.slide_to_drags"));
//! assert_eq!(report.summary.source_objects, 3);
//!
//! // Strict conversion stops instead of approximating.
//! assert!(convert(&imported.document, Target::Lines, Strategy::Strict).is_err());
//!
//! // Options choose between reasonable rules, here for converting back.
//! let options = Options { flicks: FlickMapping::Tap, ..Options::default() };
//! let (round_trip, _) = convert_with(&converted, Target::Ring, &options)?;
//! assert!(round_trip.charts[0].ring.is_some());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod diff;
mod file_report;
pub mod html;
mod lines_to_ring;
mod presentation;
mod ring_to_lines;
pub mod transform;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_core::{Diagnostic, Location, Severity};
use urg_urc::{Document, ObjectId, SourceMap};

/// The playfield a chart is converted to.
pub use urg_urc::PlayfieldKind as Target;

pub use file_report::{ChangeCounts, FileReport, changes_by_code};
pub use lines_to_ring::{GesturePlacement, KeptGesture, RingGestures, RingPreview, lines_to_ring, preview_ring};
pub use presentation::{TouchSide, touch_square_half};
pub use ring_to_lines::{
    LANE_SPACING, LINE_Y, LanePoint, LaneTrack, LineFirework, LinePreview, SlideTarget, preview_lines, ring_to_lines,
};

/// How to handle content that has no exact equivalent in the target.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    /// Fail at the first warning: nothing that affects play may be lost or approximated.
    Strict,
    /// Convert what can be converted and report the rest.
    #[default]
    BestEffort,
    /// Like [`Strategy::BestEffort`], with defaults that favor how the target plays: notes stay where the target's
    /// players expect them, with no added effects.
    Gameplay,
    /// Like [`Strategy::BestEffort`], with defaults that favor how the source looks: extra lines and fake notes
    /// recreate its effects.
    Presentation,
}

impl Strategy {
    /// Whether the strategy stops at the first change that affects play.
    pub fn is_strict(self) -> bool {
        self == Self::Strict
    }

    /// Checks the final writer's diagnostics before publishing any bytes. In particular, PEZ can preserve a
    /// remainder that the inner RPE writer had to round. Resource and purely visual warnings are independent.
    ///
    /// # Errors
    ///
    /// Returns [`ConversionError::NotExact`] for the first reported timing or gameplay loss in strict mode.
    pub fn check_export(self, diagnostics: &[Diagnostic]) -> Result<(), ConversionError> {
        if !self.is_strict() {
            return Ok(());
        }
        for diagnostic in diagnostics {
            let kind = match diagnostic.code.as_str() {
                "ma2.export.offset"
                | "ma2.export.negative_beat"
                | "ma2.export.mine"
                | "ma2.export.empty_slide"
                | "ma2.export.raw"
                | "ma2.export.ex_slide"
                | "ma2.export.slide_code"
                | "ma2.export.speed_changes"
                | "simai.export.negative_beat"
                | "simai.export.foreign_raw"
                | "simai.export.too_many_charts"
                | "simai.export.no_ring"
                | "pgr.export.fake_notes" => ChangeKind::Lost,
                "rpe.export.offset_rounded"
                | "rpe.export.bpm_rounded"
                | "rpe.export.beat_rounded"
                | "rpe.export.canvas_size"
                | "pez.export.offset_rounded"
                | "ma2.export.rounded"
                | "ma2.export.bpm_rounded"
                | "ma2.export.ambiguous_connection"
                | "ma2.export.split_duration"
                | "ma2.export.bend"
                | "ma2.export.hidden_head"
                | "simai.export.inexact_number"
                | "simai.export.rounded"
                | "pec.export.beat_rounded"
                | "pec.export.phira_beat_collision"
                | "pec.export.offset_rounded"
                | "pec.export.bpm_rounded"
                | "pbc.export.time_rounded"
                | "pbc.export.time_range"
                | "pgr.export.offset_rounded"
                | "pgr.export.time_rounded"
                | "pgr.export.tempo" => ChangeKind::Approximated,
                _ => continue,
            };
            return Err(ConversionError::NotExact(Box::new(ReportEntry {
                kind,
                diagnostic: diagnostic.clone(),
                produced: Vec::new(),
            })));
        }
        Ok(())
    }
}

/// Which position of a line note decides its key on the ring.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaneSource {
    /// Where the note is on screen when it is judged, after line movement, rotation and parent lines.
    #[default]
    Screen,
    /// Where the note is along its own line, as if the line never moved.
    Line,
}

/// What drags become on the ring.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DragMapping {
    /// Drags that trail one another become slides, holds or taps; a lone drag becomes an EX tap.
    #[default]
    Slide,
    /// Every drag becomes an EX tap.
    Tap,
}

/// What flicks become on the ring.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlickMapping {
    /// A break EX tap: it stands out and any hit in its window is a perfect.
    #[default]
    BreakEx,
    /// A break tap.
    Break,
    /// An EX tap.
    Ex,
    /// A plain tap.
    Tap,
}

/// What break taps and break slide heads become on the judgment line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BreakLayout {
    /// A tap, with a fake drag just above it to mark it.
    #[default]
    Marker,
    /// A flick, which needs a flick to hit and stands out without a marker.
    Flick,
}

/// Which part of each slide becomes a flick on the judgment line, as VISION's Slide head or end to Flick (D278).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlideFlickLayout {
    /// None: the head is a tap and every point of the path a drag.
    #[default]
    None,
    /// The tap for a visible head.
    Head,
    /// The last drag of each track.
    End,
}

/// Where touch notes go on the judgment line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TouchLayout {
    /// Drawn above the lane of their area, higher for areas nearer the center, and judged as if on the line.
    #[default]
    Hover,
    /// Four small notes close in on the touch's position from four sides and meet as a square; one is judged.
    Converge,
    /// Plain notes on the line, in the lane of their area.
    Line,
}

/// How star-shaped taps look on the judgment line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StarLayout {
    /// Plain taps.
    #[default]
    Plain,
    /// Taps that spin as they fall and lie level again before they can be judged.
    Spin,
}

/// What touches with a firework effect add on the judgment line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FireworkLayout {
    /// Nothing: the effect is reported as dropped.
    #[default]
    None,
    /// Six rainbow lines that flash through the touch, then turn and fade.
    Lines,
}

/// What ring mines become on the judgment line, which has no mines (D828).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MineLayout {
    /// Nothing: the mine is reported as dropped. What an exported chart gets.
    #[default]
    Drop,
    /// Fake notes in [`MINE_TINT`], never judged, so that a preview still shows where the mines are.
    Fake,
    /// Noise areas where the mines are judged (D830): a finger that touches one stops judging until it lifts. Only
    /// official charts and the file Phira Pro reads next to an RPE chart in a package can hold them, and official
    /// Phira ignores them, so there the mines are simply gone.
    Block,
}

/// The gray that [`MineLayout::Fake`] tints a mine's notes with, as red, green and blue (D828).
pub const MINE_TINT: [u8; 3] = [112, 117, 130];

/// How a conversion handles inexact content and the rules that have more than one reasonable answer.
///
/// Each [`Strategy`] comes with its own defaults for the other fields, given by `Options::from(strategy)`. It
/// deserializes from JSON with every field optional, such as `{"strategy": "presentation", "stars": "plain"}`: the
/// fields that are left out take the defaults of the strategy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Options {
    /// Whether inexact content stops the conversion, and the defaults of the other fields.
    pub strategy: Strategy,
    /// Judgment lines to ring: which position decides a note's key.
    pub lanes: LaneSource,
    /// Judgment lines to ring: the width of one lane in canvas units. `None` fits the lanes to the chart.
    pub lane_width: Option<f64>,
    /// Judgment lines to ring: what drags become.
    pub drags: DragMapping,
    /// Judgment lines to ring: what flicks become.
    pub flicks: FlickMapping,
    /// Ring to judgment lines: where touch notes go.
    pub touches: TouchLayout,
    /// Ring to judgment lines: how star-shaped taps look.
    pub stars: StarLayout,
    /// Ring to judgment lines: what firework effects add.
    pub fireworks: FireworkLayout,
    /// Ring to judgment lines: what break taps and break slide heads become.
    pub breaks: BreakLayout,
    /// Ring to judgment lines: which part of each slide becomes a flick.
    pub slide_flicks: SlideFlickLayout,
    /// Ring to judgment lines: what mines become.
    pub mines: MineLayout,
}

impl From<Strategy> for Options {
    fn from(strategy: Strategy) -> Self {
        let (touches, stars, fireworks) = match strategy {
            Strategy::Strict | Strategy::BestEffort => (TouchLayout::Hover, StarLayout::Plain, FireworkLayout::None),
            Strategy::Gameplay => (TouchLayout::Line, StarLayout::Plain, FireworkLayout::None),
            Strategy::Presentation => (TouchLayout::Converge, StarLayout::Spin, FireworkLayout::Lines),
        };
        Self {
            strategy,
            lanes: LaneSource::default(),
            lane_width: None,
            drags: DragMapping::default(),
            flicks: FlickMapping::default(),
            touches,
            stars,
            fireworks,
            breaks: BreakLayout::default(),
            slide_flicks: SlideFlickLayout::default(),
            mines: MineLayout::default(),
        }
    }
}

impl<'de> Deserialize<'de> for Options {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// Every field optional, so that the ones left out take the defaults of the strategy.
        #[derive(Deserialize)]
        #[serde(default)]
        #[derive(Default)]
        struct Partial {
            strategy: Strategy,
            lanes: Option<LaneSource>,
            lane_width: Option<f64>,
            drags: Option<DragMapping>,
            flicks: Option<FlickMapping>,
            touches: Option<TouchLayout>,
            stars: Option<StarLayout>,
            fireworks: Option<FireworkLayout>,
            breaks: Option<BreakLayout>,
            slide_flicks: Option<SlideFlickLayout>,
            mines: Option<MineLayout>,
        }
        let partial = Partial::deserialize(deserializer)?;
        let defaults = Self::from(partial.strategy);
        Ok(Self {
            strategy: partial.strategy,
            lanes: partial.lanes.unwrap_or(defaults.lanes),
            lane_width: partial.lane_width.or(defaults.lane_width),
            drags: partial.drags.unwrap_or(defaults.drags),
            flicks: partial.flicks.unwrap_or(defaults.flicks),
            touches: partial.touches.unwrap_or(defaults.touches),
            stars: partial.stars.unwrap_or(defaults.stars),
            fireworks: partial.fireworks.unwrap_or(defaults.fireworks),
            breaks: partial.breaks.unwrap_or(defaults.breaks),
            slide_flicks: partial.slide_flicks.unwrap_or(defaults.slide_flicks),
            mines: partial.mines.unwrap_or(defaults.mines),
        })
    }
}

/// How much a change matters for play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// Gameplay content was carried over in a different form, such as a slide turned into drags.
    Approximated,
    /// Gameplay content was dropped.
    Lost,
    /// Only how something looks changed, such as a star-shaped tap drawn as a round one.
    Cosmetic,
}

/// One change made by a conversion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReportEntry {
    /// How much the change matters.
    pub kind: ChangeKind,
    /// What happened. The location points at the source object.
    pub diagnostic: Diagnostic,
    /// The objects in the converted chart that were made from the source object.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub produced: Vec<ObjectId>,
}

/// Counts that summarize a conversion.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// Gameplay objects in the source charts.
    pub source_objects: usize,
    /// Gameplay objects in the converted charts.
    pub target_objects: usize,
    /// Source objects carried over without any change.
    pub exact: usize,
    /// Entries about content that was approximated.
    pub approximated: usize,
    /// Entries about content that was dropped.
    pub lost: usize,
    /// Entries about looks only.
    pub cosmetic: usize,
}

/// A note of a converted playfield and the note of the source playfield it was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Origin {
    /// The ID of the chart.
    pub chart: String,
    /// The note made by the conversion.
    pub note: ObjectId,
    /// The source note it was made from. A note made from several merged source notes names the first.
    pub source: ObjectId,
}

/// The Drags that one path of a ring slide became on a judgment line, in order along the path: its check points,
/// for grading the slide as the source chart does, as `urg_gameplay::ring::Grade::of_check_points` does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SlidePoints {
    /// The ID of the chart.
    pub chart: String,
    /// The source slide.
    pub source: ObjectId,
    /// Which path of the slide, from 0.
    pub track: usize,
    /// The Drags, in order along the path.
    pub points: Vec<ObjectId>,
}

/// Everything a conversion changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// The entries, in source order.
    pub entries: Vec<ReportEntry>,
    /// Totals.
    pub summary: Summary,
    /// Where every note of the converted playfields came from, fake ones included, in the order they were made.
    /// A player can use it to play a converted chart with the keys of the source chart. It is left out of the JSON
    /// report, which would otherwise grow by an entry for every note.
    pub origins: Vec<Origin>,
    /// The other source notes of converted notes made from several source notes merged together, such as a chain
    /// of Drags that became one slide: one entry for each converted note and each source note after the first, in
    /// the order they were made. With [`Self::origins`] it names every source note a converted note was made from.
    /// It is left out of the JSON report like [`Self::origins`].
    pub merged: Vec<Origin>,
    /// The check points of every slide path that became Drags, for grading slides as the source chart does. Like
    /// [`Self::origins`], it is left out of the JSON report.
    pub slide_points: Vec<SlidePoints>,
}

impl ReportEntry {
    /// Creates an entry. Approximations and losses are warnings; cosmetic changes are informational.
    pub fn new(kind: ChangeKind, code: &str, message: impl Into<String>, source: Location) -> Self {
        let severity = if kind == ChangeKind::Cosmetic {
            Severity::Info
        } else {
            Severity::Warning
        };
        Self {
            kind,
            diagnostic: Diagnostic::new(severity, code, message).at(source),
            produced: Vec::new(),
        }
    }

    /// Sets the objects made from the source object.
    #[must_use]
    pub fn produced(mut self, ids: Vec<ObjectId>) -> Self {
        self.produced = ids;
        self
    }
}

impl Report {
    pub(crate) fn push(&mut self, entry: ReportEntry, strategy: Strategy) -> Result<(), ConversionError> {
        match entry.kind {
            ChangeKind::Approximated => self.summary.approximated += 1,
            ChangeKind::Lost => self.summary.lost += 1,
            ChangeKind::Cosmetic => self.summary.cosmetic += 1,
        }
        if strategy.is_strict() && entry.kind != ChangeKind::Cosmetic {
            return Err(ConversionError::NotExact(Box::new(entry)));
        }
        self.entries.push(entry);
        Ok(())
    }

    /// The key of the source ring that plays each note of `chart`, a judgment-line chart converted from a ring
    /// chart, for the key mode that keeps a chart's keys. Keys are numbered from 0. A Touch or Touch Hold takes the
    /// key of its area's number, as key 2 for `A3`, and one in the center area `C` gives `None`, a note that any key
    /// plays. Notes this conversion did not make from a note of `chart`'s ring are left out.
    pub fn source_keys(&self, chart: &urg_urc::Chart) -> BTreeMap<ObjectId, Option<u8>> {
        use urg_urc::ring::RingNoteKind;
        let Some(ring) = &chart.ring else {
            return BTreeMap::new();
        };
        let keys: BTreeMap<_, _> = ring
            .notes
            .iter()
            .filter_map(|note| {
                let key = match &note.kind {
                    RingNoteKind::Tap { key, .. }
                    | RingNoteKind::Hold { key, .. }
                    | RingNoteKind::Slide { key, .. } => Some(key.number() - 1),
                    RingNoteKind::Touch { area, .. } | RingNoteKind::TouchHold { area, .. } => {
                        (1..=8).contains(&area.index()).then(|| area.index() - 1)
                    }
                    RingNoteKind::Raw { .. } => return None,
                };
                Some((note.id, key))
            })
            .collect();
        self.origins
            .iter()
            .filter(|origin| origin.chart == chart.id)
            .filter_map(|origin| Some((origin.note, *keys.get(&origin.source)?)))
            .collect()
    }

    /// Replaces source object locations with positions in the source file where `source_map` knows them.
    pub fn locate(&mut self, source_map: &SourceMap) {
        for entry in &mut self.entries {
            source_map.locate(std::slice::from_mut(&mut entry.diagnostic));
        }
    }

    fn merge(&mut self, other: Self) {
        self.entries.extend(other.entries);
        self.origins.extend(other.origins);
        self.merged.extend(other.merged);
        self.slide_points.extend(other.slide_points);
        let (a, b) = (&mut self.summary, other.summary);
        a.source_objects += b.source_objects;
        a.target_objects += b.target_objects;
        a.exact += b.exact;
        a.approximated += b.approximated;
        a.lost += b.lost;
        a.cosmetic += b.cosmetic;
    }
}

/// Errors that stop a conversion.
#[derive(Debug, Error)]
pub enum ConversionError {
    /// The chart has no unused ID above its highest object ID.
    #[error(transparent)]
    IdsExhausted(#[from] urg_urc::IdExhausted),
    /// Strict conversion met content that cannot be carried over exactly.
    #[error("strict conversion stopped: {}", .0.diagnostic)]
    NotExact(Box<ReportEntry>),
    /// The exact arithmetic of a conversion overflowed.
    #[error("chart `{chart}` has times too large to convert")]
    Overflow {
        /// The chart ID.
        chart: String,
    },
    /// A selected chart ID is not in the document.
    #[error("no chart has the ID `{chart}`")]
    UnknownChart {
        /// The requested chart ID.
        chart: String,
    },
}

impl ConversionError {
    /// Resolves a strict stop to the same source position as the corresponding best-effort report entry.
    #[must_use]
    pub fn with_source_map(mut self, source_map: &SourceMap) -> Self {
        if let Self::NotExact(entry) = &mut self {
            source_map.locate(std::slice::from_mut(&mut entry.diagnostic));
        }
        self
    }
}

pub(crate) fn object(chart: &str, id: ObjectId) -> Location {
    Location::Object {
        chart: chart.to_owned(),
        object: id.0,
    }
}

/// Converts every chart of a document to the target playfield.
///
/// Charts that already have the target playfield are left alone. Converted charts keep their source playfield next
/// to the new one, so a URC document still holds what the target format cannot express (for example the line
/// animations of an RPE chart converted for Simai). Format adapters write only the playfield their format uses.
///
/// # Errors
///
/// Returns an error for inexact strict conversions, unrepresentable times or exhausted object IDs.
pub fn convert(document: &Document, target: Target, strategy: Strategy) -> Result<(Document, Report), ConversionError> {
    convert_with(document, target, &strategy.into())
}

/// Converts every chart of a document to the target playfield, with the given choices. See [`convert`].
///
/// # Errors
///
/// Returns an error for inexact strict conversions, unrepresentable times or exhausted object IDs.
pub fn convert_with(
    document: &Document,
    target: Target,
    options: &Options,
) -> Result<(Document, Report), ConversionError> {
    let mut output = document.clone();
    let report = convert_in_place(&mut output, target, options)?;
    Ok((output, report))
}

/// Adds the missing target playfields directly to a document, preserving the source playfields.
///
/// This is the same conversion as [`convert_with`] without copying the document. A chart with
/// the requested playfield is left alone. All difficulties are committed together.
///
/// # Errors
///
/// Strict conversion losses, unrepresentable times or exhausted object IDs leave `document` unchanged.
pub fn convert_in_place(document: &mut Document, target: Target, options: &Options) -> Result<Report, ConversionError> {
    convert_selected_in_place(document, target, options, None)
}

/// Converts only the listed chart IDs, or every chart when `charts` is `None`.
///
/// Unselected difficulties stay as they were. Use this when a host writes one difficulty, so the report and a
/// strict stop describe that chart rather than every chart in the song.
///
/// # Errors
///
/// Returns [`ConversionError::UnknownChart`] when a listed ID is missing. Other failures match
/// [`convert_in_place`] and leave `document` unchanged.
pub fn convert_selected_in_place(
    document: &mut Document,
    target: Target,
    options: &Options,
    charts: Option<&[String]>,
) -> Result<Report, ConversionError> {
    if let Some(ids) = charts {
        for id in ids {
            if document.chart(id).is_none() {
                return Err(ConversionError::UnknownChart { chart: id.clone() });
            }
        }
    }
    let mut report = Report::default();
    // Keep only new playfields and their vacant slots. An error drops them without modifying any chart.
    let mut pending_lines = Vec::new();
    let mut pending_rings = Vec::new();
    for chart in &mut document.charts {
        if charts.is_some_and(|ids| !ids.iter().any(|id| id == &chart.id)) {
            continue;
        }
        let changes = match (target, &chart.ring, &chart.lines) {
            (Target::Lines, Some(ring), None) => {
                let (lines, changes, areas) = ring_to_lines(chart, ring, options)?;
                pending_lines.push((&mut chart.lines, lines, &mut chart.extensions, areas));
                changes
            }
            (Target::Ring, None, Some(lines)) => {
                let (ring, changes) = lines_to_ring(chart, lines, options)?;
                pending_rings.push((&mut chart.ring, ring));
                changes
            }
            _ => continue,
        };
        report.merge(changes);
    }
    for (slot, lines, extensions, areas) in pending_lines {
        *slot = Some(lines);
        if options.mines == MineLayout::Block {
            urg_urc::noise::set_areas(extensions, &areas);
        }
    }
    for (slot, ring) in pending_rings {
        *slot = Some(ring);
    }
    Ok(report)
}
