//! Searching an online chart library (D200), as VISION's online chart library describes it: what to search for,
//! which filters and order to use and which page to show, written as the query of a web address so that a search
//! can be bookmarked, shared or sent to a server.
//!
//! A third-party server may offer only some filters and orders. [`Capabilities`] lists what a server offers, and
//! [`Query::unsupported`] says which parts of a search it cannot run, so the client can grey them out instead of
//! sending a search that silently returns the wrong charts.
//!
//! ```
//! use urg_protocol::catalog::{Capabilities, Filter, Query, Range, Sort};
//!
//! let mut query = Query { text: "flower".into(), sort: Sort::Popular, ..Query::default() };
//! query.constant = Range { min: Some(12.0), max: Some(13.5) };
//! query.playfields.insert("ring".into());
//! let text = query.to_query_string();
//! assert_eq!(text, "q=flower&playfield=ring&constant=12..13.5&sort=popular");
//! assert_eq!(Query::parse(&text).unwrap(), query);
//!
//! let basic = Capabilities { filters: [Filter::Text, Filter::Playfield].into(), ..Capabilities::default() };
//! assert_eq!(query.unsupported(&basic), [Filter::Constant]);
//! ```

use std::collections::BTreeSet;
use std::fmt::Write;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::share::{decode, encode_into};

#[cfg(test)]
mod tests;

/// The longest search text, in characters.
pub const MAX_TEXT: usize = 200;

/// The most results a page may hold.
pub const MAX_PER_PAGE: u32 = 100;

/// Results per page when the search does not say.
pub const DEFAULT_PER_PAGE: u32 = 20;

/// The most values one list filter may hold, such as formats or tags.
pub const MAX_VALUES: usize = 32;

/// The order of the results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "seed")]
pub enum Sort {
    /// Newest or most recently updated first. The default.
    #[default]
    Latest,
    /// Most played and liked first, as the server counts it.
    Popular,
    /// The server's recommendations.
    Recommended,
    /// Best rated first.
    Rating,
    /// A random order from the seed, so the same seed gives the same order on every page.
    Random(u64),
}

impl Sort {
    /// The name in a query string, without the seed.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Latest => "latest",
            Self::Popular => "popular",
            Self::Recommended => "recommended",
            Self::Rating => "rating",
            Self::Random(_) => "random",
        }
    }
}

/// An inclusive range, open at an end that is `None`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Range {
    /// The smallest value, if any.
    pub min: Option<f64>,
    /// The largest value, if any.
    pub max: Option<f64>,
}

impl Range {
    /// Whether neither end is set.
    pub const fn is_any(&self) -> bool {
        self.min.is_none() && self.max.is_none()
    }

    /// Whether `value` is within the range.
    pub fn contains(&self, value: f64) -> bool {
        self.min.is_none_or(|min| value >= min) && self.max.is_none_or(|max| value <= max)
    }

    /// Whether both ends are finite numbers and the smallest is not above the largest.
    fn is_valid(&self) -> bool {
        let finite = [self.min, self.max].into_iter().flatten().all(f64::is_finite);
        finite && !matches!((self.min, self.max), (Some(min), Some(max)) if min > max)
    }

    /// The range as `min..max`, with an open end left empty.
    fn write(&self) -> String {
        let end = |value: Option<f64>| value.map(|value| value.to_string()).unwrap_or_default();
        format!("{}..{}", end(self.min), end(self.max))
    }

    fn read(text: &str) -> Option<Self> {
        let (min, max) = text.split_once("..")?;
        let end = |text: &str| {
            if text.is_empty() {
                Ok(None)
            } else {
                text.parse().map(Some)
            }
        };
        Some(Self {
            min: end(min).ok()?,
            max: end(max).ok()?,
        })
    }
}

/// A part of a search a server may or may not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    /// Search text over the title, artist, charter and tags.
    Text,
    /// A chart's ID on the server.
    ChartId,
    /// Charts with all of some tags.
    Tags,
    /// The chart's original format.
    Format,
    /// The playfield.
    Playfield,
    /// The difficulty level as written, such as `13+`.
    Level,
    /// The chart constant.
    Constant,
    /// The tempo in beats per minute.
    Bpm,
    /// The length in seconds.
    Duration,
    /// Charts that have all of some note kinds.
    NoteKinds,
    /// How elaborate the presentation is, from 0 (none) to 5.
    Complexity,
}

/// A search of an online chart library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Query {
    /// Text to look for in the title, artist, charter and tags. Empty for none.
    pub text: String,
    /// A chart's ID on the server, to find it directly.
    pub chart_id: Option<String>,
    /// Tags a chart must all have.
    pub tags: BTreeSet<String>,
    /// Original formats to include, such as `simai` or `rpe`. Empty for any.
    pub formats: BTreeSet<String>,
    /// Playfields to include, `ring` or `falling`. Empty for any.
    pub playfields: BTreeSet<String>,
    /// Difficulty levels to include as written, such as `13+`. Empty for any.
    pub levels: BTreeSet<String>,
    /// The chart constant.
    pub constant: Range,
    /// The tempo in beats per minute.
    pub bpm: Range,
    /// The length in seconds.
    pub duration: Range,
    /// Note kinds a chart must all have, such as `slide` or `flick`.
    pub note_kinds: BTreeSet<String>,
    /// How elaborate the presentation is, from 0 to 5.
    pub complexity: Range,
    /// The order of the results.
    pub sort: Sort,
    /// The page to show, from 1.
    pub page: u32,
    /// Results per page.
    pub per_page: u32,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            text: String::new(),
            chart_id: None,
            tags: BTreeSet::new(),
            formats: BTreeSet::new(),
            playfields: BTreeSet::new(),
            levels: BTreeSet::new(),
            constant: Range::default(),
            bpm: Range::default(),
            duration: Range::default(),
            note_kinds: BTreeSet::new(),
            complexity: Range::default(),
            sort: Sort::default(),
            page: 1,
            per_page: DEFAULT_PER_PAGE,
        }
    }
}

/// What a server can search by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capabilities {
    /// The filters it runs.
    pub filters: BTreeSet<Filter>,
    /// The orders it offers, by [`Sort::name`]. `latest` is always offered.
    pub sorts: BTreeSet<String>,
}

impl Default for Capabilities {
    /// A server that offers only search text and the latest charts.
    fn default() -> Self {
        Self {
            filters: BTreeSet::from([Filter::Text]),
            sorts: BTreeSet::new(),
        }
    }
}

impl Capabilities {
    /// Everything a URG server offers.
    pub fn full() -> Self {
        Self {
            filters: [
                Filter::Text,
                Filter::ChartId,
                Filter::Tags,
                Filter::Format,
                Filter::Playfield,
                Filter::Level,
                Filter::Constant,
                Filter::Bpm,
                Filter::Duration,
                Filter::NoteKinds,
                Filter::Complexity,
            ]
            .into(),
            sorts: ["popular", "recommended", "rating", "random"].map(str::to_owned).into(),
        }
    }
}

/// What is wrong with a search.
#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "detail")]
pub enum QueryError {
    /// The search text is longer than [`MAX_TEXT`] characters.
    #[error("the search text is longer than {MAX_TEXT} characters")]
    TextTooLong,
    /// A range is not numbers, or its smallest value is above its largest.
    #[error("the range for {0} is not valid")]
    BadRange(String),
    /// The page is 0, or a page holds 0 or more than [`MAX_PER_PAGE`] results.
    #[error("the page or page size is out of range")]
    BadPage,
    /// A list filter has more than [`MAX_VALUES`] values, or an empty one.
    #[error("the {0} filter has an empty value or too many values")]
    BadValues(String),
    /// A part of the query string is not percent-encoded properly, or a value cannot be read.
    #[error("cannot read {0} in the search")]
    BadValue(String),
}

impl Query {
    /// The ranges with their names in the query string.
    fn ranges(&self) -> [(&'static str, &Range); 4] {
        [
            ("constant", &self.constant),
            ("bpm", &self.bpm),
            ("duration", &self.duration),
            ("complexity", &self.complexity),
        ]
    }

    /// The list filters with their names in the query string.
    fn lists(&self) -> [(&'static str, &BTreeSet<String>); 5] {
        [
            ("tag", &self.tags),
            ("format", &self.formats),
            ("playfield", &self.playfields),
            ("level", &self.levels),
            ("note", &self.note_kinds),
        ]
    }

    /// Whether the search can be sent.
    ///
    /// # Errors
    ///
    /// The first problem found, in the order of [`QueryError`].
    pub fn check(&self) -> Result<(), QueryError> {
        if self.text.chars().count() > MAX_TEXT {
            return Err(QueryError::TextTooLong);
        }
        if let Some((name, _)) = self.ranges().into_iter().find(|(_, range)| !range.is_valid()) {
            return Err(QueryError::BadRange(name.to_owned()));
        }
        if self.page == 0 || !(1..=MAX_PER_PAGE).contains(&self.per_page) {
            return Err(QueryError::BadPage);
        }
        let bad_list = |values: &BTreeSet<String>| values.len() > MAX_VALUES || values.iter().any(String::is_empty);
        if let Some((name, _)) = self.lists().into_iter().find(|(_, values)| bad_list(values)) {
            return Err(QueryError::BadValues(name.to_owned()));
        }
        Ok(())
    }

    /// The filters the search uses, in order.
    pub fn filters(&self) -> Vec<Filter> {
        let used = [
            (Filter::Text, !self.text.is_empty()),
            (Filter::ChartId, self.chart_id.is_some()),
            (Filter::Tags, !self.tags.is_empty()),
            (Filter::Format, !self.formats.is_empty()),
            (Filter::Playfield, !self.playfields.is_empty()),
            (Filter::Level, !self.levels.is_empty()),
            (Filter::Constant, !self.constant.is_any()),
            (Filter::Bpm, !self.bpm.is_any()),
            (Filter::Duration, !self.duration.is_any()),
            (Filter::NoteKinds, !self.note_kinds.is_empty()),
            (Filter::Complexity, !self.complexity.is_any()),
        ];
        used.into_iter()
            .filter(|(_, is_used)| *is_used)
            .map(|(filter, _)| filter)
            .collect()
    }

    /// The filters the search uses that `server` does not run.
    pub fn unsupported(&self, server: &Capabilities) -> Vec<Filter> {
        self.filters()
            .into_iter()
            .filter(|filter| !server.filters.contains(filter))
            .collect()
    }

    /// Whether `server` offers the order of the search.
    pub fn is_sort_supported(&self, server: &Capabilities) -> bool {
        self.sort == Sort::Latest || server.sorts.contains(self.sort.name())
    }

    /// The search as the query of a web address, leaving out what is at its default. List filters repeat their
    /// name, ranges are written `min..max` with an open end left empty, and a random order is `random:<seed>`.
    pub fn to_query_string(&self) -> String {
        let mut pairs: Vec<(&str, String)> = Vec::new();
        if !self.text.is_empty() {
            pairs.push(("q", self.text.clone()));
        }
        if let Some(id) = &self.chart_id {
            pairs.push(("id", id.clone()));
        }
        for (name, values) in self.lists() {
            pairs.extend(values.iter().map(|value| (name, value.clone())));
        }
        for (name, range) in self.ranges() {
            if !range.is_any() {
                pairs.push((name, range.write()));
            }
        }
        match self.sort {
            Sort::Latest => {}
            Sort::Random(seed) => pairs.push(("sort", format!("random:{seed}"))),
            other => pairs.push(("sort", other.name().to_owned())),
        }
        if self.page != 1 {
            pairs.push(("page", self.page.to_string()));
        }
        if self.per_page != DEFAULT_PER_PAGE {
            pairs.push(("per_page", self.per_page.to_string()));
        }
        let mut out = String::new();
        for (index, (name, value)) in pairs.iter().enumerate() {
            if index > 0 {
                out.push('&');
            }
            // Writing to a string cannot fail.
            let _ = write!(out, "{name}=");
            encode_into(&mut out, value);
        }
        out
    }

    /// Reads a search back from the query of a web address, with or without its leading `?`. Unknown names are
    /// ignored, so a newer client's search still opens, without the filters this one does not know.
    ///
    /// # Errors
    ///
    /// [`QueryError::BadValue`] for a part that cannot be read, and any problem [`Query::check`] finds.
    pub fn parse(text: &str) -> Result<Self, QueryError> {
        let mut query = Self::default();
        let text = text.strip_prefix('?').unwrap_or(text);
        for pair in text.split('&').filter(|pair| !pair.is_empty()) {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            let bad = || QueryError::BadValue(name.to_owned());
            let value = decode(value).map_err(|_| bad())?;
            let range = |value: &str| Range::read(value).ok_or_else(bad);
            match name {
                "q" => query.text = value,
                "id" => query.chart_id = Some(value),
                "tag" => _ = query.tags.insert(value),
                "format" => _ = query.formats.insert(value),
                "playfield" => _ = query.playfields.insert(value),
                "level" => _ = query.levels.insert(value),
                "note" => _ = query.note_kinds.insert(value),
                "constant" => query.constant = range(&value)?,
                "bpm" => query.bpm = range(&value)?,
                "duration" => query.duration = range(&value)?,
                "complexity" => query.complexity = range(&value)?,
                "sort" => query.sort = read_sort(&value).ok_or_else(bad)?,
                "page" => query.page = value.parse().map_err(|_| bad())?,
                "per_page" => query.per_page = value.parse().map_err(|_| bad())?,
                _ => {}
            }
        }
        query.check()?;
        Ok(query)
    }
}

fn read_sort(text: &str) -> Option<Sort> {
    Some(match text {
        "latest" => Sort::Latest,
        "popular" => Sort::Popular,
        "recommended" => Sort::Recommended,
        "rating" => Sort::Rating,
        _ => Sort::Random(text.strip_prefix("random:")?.parse().ok()?),
    })
}
