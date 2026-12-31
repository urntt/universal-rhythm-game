//! The judgment line playfield: notes that fall onto moving lines.
//!
//! This is the gameplay object layer for line-style charts such as RPE. Coordinates use a canvas whose size is
//! stored in [`LinePlayfield`]. The origin is the canvas center, `x` grows to the right and `y` grows upwards.
//! Rotation is in degrees and positive values turn clockwise. Opacity goes from 0 (invisible) to 255 (opaque).

use serde::{Deserialize, Serialize};
use urg_core::Rational;

use crate::expression::Expression;
use crate::extension::Extensions;
use crate::id::ObjectId;

/// A named easing curve that shapes how an animated value moves from its start to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum EasingCurve {
    Linear,
    SineIn,
    SineOut,
    SineInOut,
    QuadIn,
    QuadOut,
    QuadInOut,
    CubicIn,
    CubicOut,
    CubicInOut,
    QuartIn,
    QuartOut,
    QuartInOut,
    QuintIn,
    QuintOut,
    QuintInOut,
    ExpoIn,
    ExpoOut,
    ExpoInOut,
    CircIn,
    CircOut,
    CircInOut,
    BackIn,
    BackOut,
    BackInOut,
    ElasticIn,
    ElasticOut,
    ElasticInOut,
    BounceIn,
    BounceOut,
    BounceInOut,
}

/// How an event's value moves over time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Easing {
    /// The curve.
    pub curve: EasingCurve,
    /// Only this part of the curve is used, as fractions of its input from 0 to 1. `None` uses the whole curve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<[f64; 2]>,
    /// A cubic Bézier curve that replaces `curve`, given as the two control points `[x1, y1, x2, y2]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bezier: Option<[f64; 4]>,
    /// A math expression of the event's progress that replaces `curve`, `range` and `bezier`, such as
    /// `sin(p * tau * 2)` for two full swings. The `urg_urc::expression` module lists its variables and
    /// functions. One that can't be read, or gives no finite number, falls back to the rest of the easing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub expression: Option<Expression>,
}

impl Easing {
    /// A linear easing over the whole range.
    pub const LINEAR: Self = Self {
        curve: EasingCurve::Linear,
        range: None,
        bezier: None,
        expression: None,
    };
}

/// The value of an animation event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum EventValue {
    /// A number, such as a position or an angle.
    Number(f64),
    /// An RGB color.
    Color([u8; 3]),
    /// Text shown on the line.
    Text(String),
}

/// A value that changes from `from` to `to` between two beats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Event {
    /// The beat where the change starts.
    pub start: Rational,
    /// The beat where the change ends.
    pub end: Rational,
    /// The value at `start`.
    pub from: EventValue,
    /// The value at `end`.
    pub to: EventValue,
    /// How the value moves between the two.
    pub easing: Easing,
    /// Extension data, such as format-specific fields.
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

/// One layer of basic line animations. The values of all layers add up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct EventLayer {
    /// Horizontal position.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub move_x: Vec<Event>,
    /// Vertical position.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub move_y: Vec<Event>,
    /// Rotation.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rotate: Vec<Event>,
    /// Opacity.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub alpha: Vec<Event>,
    /// How fast notes approach the line.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub speed: Vec<Event>,
}

impl EventLayer {
    /// Returns every event of the layer.
    pub fn events(&self) -> impl Iterator<Item = &Event> {
        self.move_x
            .iter()
            .chain(&self.move_y)
            .chain(&self.rotate)
            .chain(&self.alpha)
            .chain(&self.speed)
    }
}

/// Animations beyond the basic layers. They do not stack.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct ExtendedEvents {
    /// Horizontal scale.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scale_x: Vec<Event>,
    /// Vertical scale.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scale_y: Vec<Event>,
    /// Line color.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub color: Vec<Event>,
    /// Text drawn instead of the line.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<Event>,
    /// Tilt towards the viewer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub incline: Vec<Event>,
    /// How far through its animation an animated GIF [`texture`](JudgeLine::texture) is, from 0 at its first frame
    /// to 1 at the end of its last (D329). With this set the texture plays: at its own speed, looping, before the
    /// first event, between events and after the last one, carrying on from the last event's `to`, and as the
    /// events say during them. Without it an animated texture shows its first frame. An empty list plays the
    /// texture at its own speed from the start, as RPE's `gifEvents` do in Phira.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gif: Option<Vec<Event>>,
    /// The size of the brush that a line without a [`texture`](JudgeLine::texture) paints with in place of being
    /// drawn (D815), as RPE's `paintEvents` in Phira: while the size is above 0 the line leaves a filled circle
    /// with a radius of that many canvas units at 1920 units of canvas width, scaled by the line's scale, in its
    /// color and in its opacity times 2.55, on a picture of the whole canvas that stays. A size of 0 or less, also
    /// before a first event that starts after beat 0, wipes the picture. Painting is rebuilt 60 times a chart
    /// second, so a seek or a pause shows the same strokes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paint: Option<Vec<Event>>,
}

impl ExtendedEvents {
    /// Returns every event.
    pub fn events(&self) -> impl Iterator<Item = &Event> {
        self.scale_x
            .iter()
            .chain(&self.scale_y)
            .chain(&self.color)
            .chain(&self.text)
            .chain(&self.incline)
            .chain(self.gif.iter().flatten())
            .chain(self.paint.iter().flatten())
    }
}

/// The kind of a line note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum LineNoteKind {
    /// Hit when it reaches the line.
    Tap,
    /// Held from its start to its end.
    Hold,
    /// Swiped when it reaches the line.
    Flick,
    /// Touched or slid over when it reaches the line.
    Drag,
}

/// Which side of the line a note falls from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum LineSide {
    /// From above the line.
    #[default]
    Above,
    /// From below the line.
    Below,
}

/// A note attached to a judgment line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LineNote {
    /// The stable ID.
    pub id: ObjectId,
    /// The kind of note.
    pub kind: LineNoteKind,
    /// The beat where the note reaches the line.
    pub beat: Rational,
    /// The beat where a hold ends. Equal to `beat` for other kinds.
    pub end_beat: Rational,
    /// The position along the line, in canvas units from the line's center.
    pub position_x: f64,
    /// Which side the note falls from.
    #[serde(default)]
    pub side: LineSide,
    /// A fake note is drawn but never judged.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_fake: bool,
    /// A multiplier on the line's speed.
    pub speed: f64,
    /// A multiplier on the note's width.
    pub size: f64,
    /// A multiplier on how far from the note, along the line, a touch still hits it. Independent of `size`; the
    /// same as RPE's `judgeArea`.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub judge_area: f64,
    /// An offset away from the line, in canvas units.
    pub y_offset: f64,
    /// How many seconds before its beat the note becomes visible.
    pub visible_time: f64,
    /// Opacity from 0 to 255.
    pub alpha: f64,
    /// A custom hit sound, as a resource path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hitsound: Option<String>,
    /// A color the note is multiplied by as it is drawn, as red, green and blue from 0 to 255; RPE's `tint` (D332).
    /// Without one the note is drawn in its own colors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<[u8; 3]>,
    /// The color of the effect a hit on the note leaves, in place of the color the judgment gives it; RPE's
    /// `tintHitEffects` (D332).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_effect_tint: Option<[u8; 3]>,
    /// Extension data.
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

/// One point of a control curve.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ControlPoint {
    /// How far a note is from the line, in the units RPE uses for it.
    pub distance: f64,
    /// The value at this distance: a multiplier, or the skew for [`LineControls::skew`].
    pub value: f64,
    /// How the value moves from this point to the next.
    #[serde(default = "linear_curve", skip_serializing_if = "is_linear")]
    pub curve: EasingCurve,
}

fn linear_curve() -> EasingCurve {
    EasingCurve::Linear
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_linear(curve: &EasingCurve) -> bool {
    *curve == EasingCurve::Linear
}

/// Curves that change how a line's notes look by how far they are from the line, like RPE's `alphaControl`,
/// `posControl`, `sizeControl`, `yControl` and `skewControl`. Points are in order of distance. An empty curve
/// changes nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct LineControls {
    /// Multiplies the note's opacity.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub alpha: Vec<ControlPoint>,
    /// Multiplies the note's position along the line.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub position_x: Vec<ControlPoint>,
    /// Multiplies the note's size.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub size: Vec<ControlPoint>,
    /// Multiplies the note's distance from the line.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub y: Vec<ControlPoint>,
    /// Skews the note.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skew: Vec<ControlPoint>,
}

impl LineControls {
    /// Whether no curve has points.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.alpha.is_empty()
            && self.position_x.is_empty()
            && self.size.is_empty()
            && self.y.is_empty()
            && self.skew.is_empty()
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[allow(clippy::trivially_copy_pass_by_ref, clippy::float_cmp)]
fn is_one(value: &f64) -> bool {
    *value == 1.0
}

/// The axes a child line's own position is measured along.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum OffsetAxes {
    /// Along the parent's axes: the offset turns as the parent turns, so the line circles the parent. RPE and Phira
    /// work this way.
    #[default]
    Parent,
    /// Along the screen's axes: the line keeps the same offset from the parent however the parent turns.
    Screen,
}

impl OffsetAxes {
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn is_parent(&self) -> bool {
        *self == Self::Parent
    }
}

/// A part of the game screen that a line can carry (D330), as RPE's `attachUI` names them.
///
/// Phira draws the element moved, turned, scaled, faded and tinted with the line that carries it, and draws neither
/// that line nor its notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum UiElement {
    /// The pause button.
    Pause,
    /// The combo count.
    ComboNumber,
    /// The word under the combo count.
    Combo,
    /// The score.
    Score,
    /// The progress bar.
    Bar,
    /// The song name.
    Name,
    /// The difficulty and level.
    Level,
}

impl UiElement {
    /// Every element, in the order RPE and PBC number them from 1.
    pub const ALL: [Self; 7] = [
        Self::Pause,
        Self::ComboNumber,
        Self::Combo,
        Self::Score,
        Self::Bar,
        Self::Name,
        Self::Level,
    ];

    /// The name RPE writes in `attachUI`, such as `combonumber`.
    #[must_use]
    pub const fn rpe_name(self) -> &'static str {
        match self {
            Self::Pause => "pause",
            Self::ComboNumber => "combonumber",
            Self::Combo => "combo",
            Self::Score => "score",
            Self::Bar => "bar",
            Self::Name => "name",
            Self::Level => "level",
        }
    }

    /// The element RPE names this way, if any.
    #[must_use]
    pub fn from_rpe_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|element| element.rpe_name() == name)
    }
}

/// A judgment line with its animations and notes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct JudgeLine {
    /// The stable ID.
    pub id: ObjectId,
    /// A name shown in editors.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// An image drawn instead of the default line, as a resource path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    /// The line whose position this line follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ObjectId>,
    /// Whether the line also follows its parent's rotation.
    #[serde(default, skip_serializing_if = "is_false")]
    pub rotate_with_parent: bool,
    /// The axes the line's own position is measured along while it follows a parent.
    #[serde(default, skip_serializing_if = "OffsetAxes::is_parent")]
    pub offset_axes: OffsetAxes,
    /// The part of the game screen this line carries (D330). Such a line is drawn as that element, without the line
    /// or its notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach_ui: Option<UiElement>,
    /// Drawing order. Larger values are drawn on top.
    #[serde(default)]
    pub z_order: i32,
    /// Whether notes are hidden while they are on the far side of the line.
    #[serde(default)]
    pub is_cover: bool,
    /// A multiplier on the chart tempo for this line's beat positions. 1 uses the chart tempo.
    #[serde(default = "one")]
    pub bpm_factor: f64,
    /// Basic animation layers whose values add up.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<EventLayer>,
    /// Where the line is for judgment, when that differs from where it is drawn. Only `move_x`, `move_y` and
    /// `rotate` are read, and their layers add up as in `layers`. Without it, notes are judged where the line is
    /// drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_layers: Option<Vec<EventLayer>>,
    /// Other animations.
    #[serde(default)]
    pub extended: ExtendedEvents,
    /// Curves that change how notes look by their distance from the line.
    #[serde(default, skip_serializing_if = "LineControls::is_empty")]
    pub controls: LineControls,
    /// The notes, sorted by beat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<LineNote>,
    /// Extension data.
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

fn one() -> f64 {
    1.0
}

impl JudgeLine {
    /// Returns every animation event of the line.
    pub fn events(&self) -> impl Iterator<Item = &Event> {
        self.layers
            .iter()
            .chain(self.judge_layers.iter().flatten())
            .flat_map(EventLayer::events)
            .chain(self.extended.events())
    }
}

/// The canvas width of RPE charts, also the default for new line playfields.
pub const DEFAULT_CANVAS_WIDTH: f64 = 1350.0;
/// The canvas height of RPE charts, also the default for new line playfields.
pub const DEFAULT_CANVAS_HEIGHT: f64 = 900.0;
/// A note's width at size 1 as a share of the canvas width, as Phira draws notes, for drawing and for touch judgment.
pub const NOTE_WIDTH: f64 = 0.131_750_16;

/// How long Phira draws a judgment line of an RPE chart, end to end in canvas units, at scale 1 and without a
/// texture; also the default for new line playfields (D333).
pub const DEFAULT_LINE_LENGTH: f64 = 4000.0;

fn default_line_length() -> f64 {
    DEFAULT_LINE_LENGTH
}

#[allow(clippy::trivially_copy_pass_by_ref, clippy::float_cmp)]
fn is_default_line_length(length: &f64) -> bool {
    *length == DEFAULT_LINE_LENGTH
}

/// The judgment line playfield of a chart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LinePlayfield {
    /// The canvas width in coordinate units.
    pub canvas_width: f64,
    /// The canvas height in coordinate units.
    pub canvas_height: f64,
    /// How long a line without a texture is drawn, end to end in canvas units, before its `scale_x` (D333). Phira
    /// draws the lines of each format at its own length: [`DEFAULT_LINE_LENGTH`] for RPE, and longer for Phigros
    /// and PhiEditor charts.
    #[serde(default = "default_line_length", skip_serializing_if = "is_default_line_length")]
    pub line_length: f64,
    /// The judgment lines.
    pub lines: Vec<JudgeLine>,
}

impl Default for LinePlayfield {
    fn default() -> Self {
        Self {
            canvas_width: DEFAULT_CANVAS_WIDTH,
            canvas_height: DEFAULT_CANVAS_HEIGHT,
            line_length: DEFAULT_LINE_LENGTH,
            lines: Vec::new(),
        }
    }
}

impl LinePlayfield {
    /// Whether the lines are drawn at `length` canvas units, allowing for the rounding a format's own scale brings.
    #[must_use]
    pub fn has_line_length(&self, length: f64) -> bool {
        (self.line_length - length).abs() <= length.abs().max(1.0) * 1e-6
    }
}
