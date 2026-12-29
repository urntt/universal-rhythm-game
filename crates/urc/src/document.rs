//! The top level of a URC document.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use urg_core::{Rational, TempoMap};

use crate::extension::Extensions;
use crate::id::ObjectId;
use crate::line::LinePlayfield;
use crate::ring::RingPlayfield;
use crate::version::{CURRENT_VERSION, FormatVersion};

/// The value of the `format` field that marks a JSON file as a URC document.
pub const FORMAT_TAG: &str = "urc";

/// Information about the song and the people who made the charts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct Metadata {
    /// The song title.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// The song artist.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub artist: String,
    /// The artist of the cover image.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub illustrator: String,
    /// A tempo shown to players, such as `150` or `120-180`. It does not affect timing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_bpm: Option<String>,
    /// Free-form tags.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The licence of the chart data and the default for resources without rights of their own
    /// ([`rights`](crate::rights), D179). A new project has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rights: Option<crate::rights::Rights>,
    /// Extension data, such as source-format metadata that has no field here.
    #[serde(skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

/// What a resource is used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    /// The song audio.
    Music,
    /// The cover or background image.
    Illustration,
    /// A background video.
    Video,
    /// A sound played when a note is hit.
    Hitsound,
    /// An image used by a judgment line or a note.
    Texture,
    /// Anything else.
    Other,
}

/// A file that charts refer to, stored next to the document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Resource {
    /// The ID charts use to refer to this resource.
    pub id: String,
    /// What the resource is used for.
    pub kind: ResourceKind,
    /// The path relative to the document's folder, with `/` as the separator.
    pub path: String,
    /// Who made the file and on what terms it may be shared ([`rights`](crate::rights), D179).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rights: Option<crate::rights::Rights>,
    /// Extension data.
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

/// How chart beats map to the song audio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Timing {
    /// The time in the audio, in seconds, of beat 0. Negative values mean beat 0 comes before the audio starts.
    #[serde(default)]
    pub offset: Rational,
    /// The tempo map.
    pub tempo: TempoMap,
    /// Time signatures, in order of beat (D230). Without any, the chart is in 4/4. See [`crate::meter`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meters: Vec<crate::meter::Meter>,
}

impl Timing {
    /// Returns the audio time in seconds of `beat`.
    ///
    /// # Errors
    ///
    /// Returns an error when the exact result does not fit.
    pub fn audio_seconds_at(&self, beat: Rational) -> Result<Rational, urg_core::TempoError> {
        Ok(self.tempo.seconds_at(beat)?.checked_add(self.offset)?)
    }

    /// Returns where `beat` falls in its bar under [`Timing::meters`].
    ///
    /// # Errors
    ///
    /// Returns an error when the bar number or the beat does not fit.
    pub fn bar_position(&self, beat: Rational) -> Result<crate::meter::BarPosition, urg_core::RationalError> {
        crate::meter::position(&self.meters, beat)
    }

    /// Returns the beat `beat` beats into `bar`, both counted from 0, under [`Timing::meters`].
    ///
    /// # Errors
    ///
    /// Returns an error when the result does not fit.
    pub fn beat_at_bar(&self, bar: i64, beat: Rational) -> Result<Rational, urg_core::RationalError> {
        crate::meter::beat_at(&self.meters, bar, beat)
    }
}

/// One of the independent playfields that a chart can contain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayfieldKind {
    /// A ring of keys and touch regions.
    Ring,
    /// Notes on judgment lines.
    Lines,
}

/// One playable chart of the song, such as one difficulty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Chart {
    /// An ID unique within the document, such as `master`.
    pub id: String,
    /// The difficulty name shown to players, such as `Master`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The level shown to players, such as `13+`. It is text because games write levels differently.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub level: String,
    /// Who made the chart.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub designer: String,
    /// The difficulty constant, such as `14.7`, a finer measure than the level that ratings and sorting use (D269).
    /// It does not affect play.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constant: Option<Rational>,
    /// The color the difficulty is shown in, as red, green and blue from 0 to 255 (D269), or `None` for the
    /// player's color for its name or place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    /// The resource ID of the audio this chart is timed against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<String>,
    /// The resource ID of the cover image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub illustration: Option<String>,
    /// The resource ID of a background video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<String>,
    /// How beats map to audio time.
    pub timing: Timing,
    /// The ring playfield, for ring-style gameplay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring: Option<RingPlayfield>,
    /// The judgment line playfield, for line-style gameplay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<LinePlayfield>,
    /// Extension data.
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

impl Chart {
    /// Whether the chart contains the requested field, including an explicitly empty playfield.
    pub fn has_playfield(&self, kind: PlayfieldKind) -> bool {
        match kind {
            PlayfieldKind::Ring => self.ring.is_some(),
            PlayfieldKind::Lines => self.lines.is_some(),
        }
    }

    /// Creates an empty chart with a constant tempo.
    ///
    /// # Panics
    ///
    /// Panics when `bpm` is not positive.
    pub fn new(id: impl Into<String>, bpm: Rational) -> Self {
        #[allow(clippy::expect_used)]
        let tempo = TempoMap::constant(bpm).expect("the tempo must be positive");
        Self {
            id: id.into(),
            name: String::new(),
            level: String::new(),
            designer: String::new(),
            constant: None,
            color: None,
            music: None,
            illustration: None,
            video: None,
            timing: Timing {
                offset: Rational::ZERO,
                tempo,
                meters: Vec::new(),
            },
            ring: None,
            lines: None,
            extensions: Extensions::new(),
        }
    }

    /// Returns the largest object ID used in the chart.
    pub fn max_object_id(&self) -> Option<ObjectId> {
        let ring = self.ring.iter().flat_map(|ring| ring.notes.iter().map(|note| note.id));
        let lines = self
            .lines
            .iter()
            .flat_map(|lines| lines.lines.iter())
            .flat_map(|line| std::iter::once(line.id).chain(line.notes.iter().map(|note| note.id)));
        ring.chain(lines).max()
    }
}

#[cfg(feature = "schema")]
fn format_tag_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"const": FORMAT_TAG})
}

/// A URC document: one song with its resources and charts.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Document {
    /// Always [`FORMAT_TAG`].
    #[cfg_attr(feature = "schema", schemars(schema_with = "format_tag_schema"))]
    pub format: (),
    /// The format version the document was written for.
    pub version: FormatVersion,
    /// Song information.
    #[cfg_attr(feature = "schema", schemars(default))]
    pub metadata: Metadata,
    /// Files the charts refer to.
    #[cfg_attr(feature = "schema", schemars(default, skip_serializing_if = "Vec::is_empty"))]
    pub resources: Vec<Resource>,
    /// The charts.
    #[cfg_attr(feature = "schema", schemars(default))]
    pub charts: Vec<Chart>,
    /// Extension data.
    #[cfg_attr(feature = "schema", schemars(default, skip_serializing_if = "Extensions::is_empty"))]
    pub extensions: Extensions,
    /// Optional fields from another version. Saving restores them beside their original owners.
    #[cfg_attr(feature = "schema", schemars(skip))]
    pub unknown_fields: crate::compat::UnknownFields,
}

// Keep the typed pass private. A remote derive on Document itself would shadow Document::deserialize and let
// callers accidentally bypass the preservation pass.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Document")]
pub(crate) struct KnownDocument {
    #[serde(serialize_with = "serialize_tag", deserialize_with = "deserialize_tag")]
    format: (),
    version: FormatVersion,
    #[serde(default)]
    metadata: Metadata,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    resources: Vec<Resource>,
    #[serde(default)]
    charts: Vec<Chart>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    extensions: Extensions,
    #[serde(skip)]
    unknown_fields: crate::compat::UnknownFields,
}

fn serialize_tag<S: Serializer>((): &(), serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(FORMAT_TAG)
}

fn deserialize_tag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<(), D::Error> {
    let tag = String::deserialize(deserializer)?;
    if tag == FORMAT_TAG {
        Ok(())
    } else {
        Err(serde::de::Error::custom(format!(
            "expected format `{FORMAT_TAG}`, found `{tag}`"
        )))
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// Creates an empty document for the current format version.
    pub fn new() -> Self {
        Self {
            format: (),
            version: CURRENT_VERSION,
            metadata: Metadata::default(),
            resources: Vec::new(),
            charts: Vec::new(),
            extensions: Extensions::new(),
            unknown_fields: crate::compat::UnknownFields::default(),
        }
    }

    /// Builds a single-chart document with the same song metadata, resources and extension data.
    /// Writers can supply an adjusted chart without also copying the other difficulties.
    #[must_use]
    pub fn with_chart(&self, chart: Chart) -> Self {
        Self {
            format: (),
            version: self.version,
            metadata: self.metadata.clone(),
            resources: self.resources.clone(),
            charts: vec![chart],
            extensions: self.extensions.clone(),
            unknown_fields: self.unknown_fields.clone(),
        }
    }

    /// Returns the chart with the given ID.
    pub fn chart(&self, id: &str) -> Option<&Chart> {
        self.charts.iter().find(|chart| chart.id == id)
    }

    /// Returns the resource with the given ID.
    pub fn resource(&self, id: &str) -> Option<&Resource> {
        self.resources.iter().find(|resource| resource.id == id)
    }
}

#[cfg(test)]
mod tests {
    use urg_core::Rational;

    use super::{Chart, Document};
    use crate::meter::Meter;

    #[test]
    fn a_default_document_is_a_new_one() {
        assert_eq!(Document::default(), Document::new());
    }

    #[test]
    fn beats_into_a_bar_follow_the_time_signatures() {
        let mut chart = Chart::new("master", Rational::from(120));
        chart.timing.meters = vec![Meter {
            beat: Rational::ZERO,
            numerator: 3,
            denominator: 4,
        }];
        // Bars of three beats: the second beat of bar 2 is beat 7.
        assert_eq!(chart.timing.beat_at_bar(2, Rational::ONE), Ok(Rational::from(7)));
    }
}
