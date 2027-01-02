//! Seekable perfect play for a chart preview, independent of the playback clock and input devices.
//!
//! Prepare a [`Demo`] once per playfield. Each lookup includes all hits at the requested time, even in
//! a chord. Moving backwards, looping and revisiting the same time need no reset. These values describe
//! the preview only and must not be saved as a player's run.

use urg_urc::line::LineNoteKind;
use urg_urc::{Chart, ObjectId, PlayfieldKind};

use crate::{falling, ring};

/// What earns one judgment in the preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A ring note, a visible slide head or one path. Breaks use their own scoring weight.
    Ring {
        /// Which part of the note.
        part: ring::Part,
        /// How the part scores.
        kind: ring::Kind,
    },
    /// A non-fake note on a judgment line.
    Line {
        /// The zero-based line index.
        line: usize,
        /// Which gesture is played.
        kind: LineNoteKind,
    },
}

/// One perfectly played part. Times are in song seconds, including the chart offset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// The source note. Several parts can share this ID.
    pub id: ObjectId,
    /// When the gesture begins, after the wait for a slide path.
    pub start: f64,
    /// When it earns its judgment, at the end for a Hold or a slide path.
    pub at: f64,
    /// What was played.
    pub target: Target,
}

/// What the preview has earned so far, in the playfield's own units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    /// Ring achievement in percent, from 0 to 101 including the Break bonus.
    Achievement(f64),
    /// Judgment-line points, from 0 to 1,000,000.
    Points(u32),
}

/// A snapshot for the preview display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct State {
    /// How many parts have scored. Perfect play never breaks combo.
    pub combo: usize,
    /// Score from those parts. Zero before the first judgment, including on an empty field.
    pub score: Value,
    /// Remaining achievable percentage on the ring, live accuracy percentage on lines.
    pub progress: f64,
    /// The last judgment so far, for timing the grade display.
    pub last: Option<Hit>,
}

/// Results in settlement order and the score after each one.
#[derive(Debug, Clone, PartialEq)]
pub struct Demo {
    hits: Vec<Hit>,
    // prefix[0] is the initial value, prefix[i] includes exactly the first i hits.
    prefix: Vec<Value>,
    // Both additional readings stay constant throughout a perfect demonstration. Avoid a copy per note.
    progress: f64,
}

impl Demo {
    /// Prepare the selected playfield. Returns `None` for a missing field, but includes empty fields.
    pub fn new(chart: &Chart, field: PlayfieldKind) -> Option<Self> {
        Self::prepare(chart, field, false)
    }

    /// Score a generated ring together with the Flicks and Drags left on its source lines.
    /// Each retained gesture earns one ordinary key's weight, keeping the ring achievement scale.
    /// Use [`Self::new`] for authored dual-layout charts where the two fields are alternatives.
    pub fn ring_with_line_gestures(chart: &Chart) -> Option<Self> {
        Self::prepare(chart, PlayfieldKind::Ring, true)
    }

    fn prepare(chart: &Chart, field: PlayfieldKind, keep_gestures: bool) -> Option<Self> {
        if !chart.has_playfield(field) {
            return None;
        }
        let mut hits = match field {
            PlayfieldKind::Ring => ring::KeyJudge::demo_hits(chart),
            PlayfieldKind::Lines => falling::demo_hits(chart),
        };
        let ring_count = hits.len();
        if keep_gestures {
            hits.extend(falling::demo_hits(chart).into_iter().filter(|hit| {
                matches!(
                    hit.target,
                    Target::Line {
                        kind: LineNoteKind::Drag | LineNoteKind::Flick,
                        ..
                    }
                )
            }));
        }
        hits.sort_by(|a, b| a.at.total_cmp(&b.at));
        let mut prefix = Vec::with_capacity(hits.len() + 1);
        let progress = match field {
            PlayfieldKind::Ring => {
                let mut kinds = ring::Kind::of_chart(chart);
                kinds.extend(std::iter::repeat_n(ring::Kind::Tap, hits.len() - ring_count));
                let mut score = ring::Score::new(&kinds);
                prefix.push(Value::Achievement(0.0));
                for hit in &hits {
                    let kind = match hit.target {
                        Target::Ring { kind, .. } => kind,
                        Target::Line { .. } => ring::Kind::Tap,
                    };
                    score.add(kind, ring::Grade::CriticalPerfect, None);
                    prefix.push(Value::Achievement(score.achievement()));
                }
                score.achievement_left()
            }
            PlayfieldKind::Lines => {
                let mut score = falling::Score::new(hits.len());
                prefix.push(Value::Points(0));
                for _ in &hits {
                    score.add_grade(falling::Grade::Perfect, None);
                    prefix.push(Value::Points(score.score()));
                }
                score.live_accuracy() * 100.0
            }
        };
        Some(Self { hits, prefix, progress })
    }

    /// Account for gestures that begin before the note that represents their settlement.
    /// The result order, combo and score are unchanged. Invalid or later onsets are ignored.
    #[must_use]
    pub fn with_gesture_starts(mut self, start: impl Fn(ObjectId) -> Option<f64>) -> Self {
        for hit in &mut self.hits {
            if let Some(time) = start(hit.id).filter(|t| t.is_finite() && *t < hit.start) {
                hit.start = time;
            }
        }
        self
    }

    /// All judgments sorted by [`Hit::at`]. A fake note earns no judgment.
    pub fn hits(&self) -> &[Hit] {
        &self.hits
    }

    /// Look up the score in logarithmic time, without allocating.
    pub fn at(&self, seconds: f64) -> State {
        let combo = self.hits.partition_point(|hit| hit.at <= seconds);
        State {
            combo,
            score: self.prefix[combo],
            progress: self.progress,
            last: self.hits[..combo].last().copied(),
        }
    }

    /// Judgments after `previous` and up to and including `now`, for effects across frame boundaries.
    /// A backwards step emits nothing. On a loop, query the two forward stretches separately.
    pub fn settled(&self, previous: f64, now: f64) -> &[Hit] {
        let start = self.hits.partition_point(|hit| hit.at <= previous);
        let rest = &self.hits[start..];
        &rest[..rest.partition_point(|hit| hit.at <= now)]
    }
}
