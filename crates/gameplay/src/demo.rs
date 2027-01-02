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

/// Alternative ring readings from the same settled notes as [`State::score`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RingDetails {
    /// Base points still achievable plus only the Break bonuses earned so far.
    pub from_base: f64,
    /// Classic achievement earned so far.
    pub classic: f64,
    /// Remaining base points plus the classic bonus already earned.
    pub classic_from_base: f64,
    /// DX points lost. A perfect demonstration loses none.
    pub dx_loss: u64,
    /// Highest DX star level still available.
    pub dx_rank: Option<ring::DxRank>,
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
    /// Additional achievement and DX readings, absent on a falling playfield.
    pub ring: Option<RingDetails>,
    /// The last judgment so far, for timing the grade display.
    pub last: Option<Hit>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Achievement {
    current: f64,
    from_base: f64,
    classic: f64,
    classic_from_base: f64,
}

impl From<&ring::Score> for Achievement {
    fn from(score: &ring::Score) -> Self {
        Self {
            current: score.achievement(),
            from_base: score.achievement_from_base(),
            classic: score.classic_achievement(),
            classic_from_base: score.classic_from_base(),
        }
    }
}

// Keep falling scores compact. A perfect run never loses a DX point, so a single DX
// reading per chart is sufficient even when seeking between thousands of notes.
#[derive(Debug, Clone, PartialEq)]
enum Scores {
    Ring {
        prefix: Vec<Achievement>,
        dx_loss: u64,
        dx_rank: Option<ring::DxRank>,
    },
    Lines(Vec<u32>),
}

/// Results in settlement order and the score after each one.
#[derive(Debug, Clone, PartialEq)]
pub struct Demo {
    hits: Vec<Hit>,
    // prefix[0] is the initial value, prefix[i] includes exactly the first i hits.
    scores: Scores,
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
        let (scores, progress) = match field {
            PlayfieldKind::Ring => {
                let mut kinds = ring::Kind::of_chart(chart);
                kinds.extend(std::iter::repeat_n(ring::Kind::Tap, hits.len() - ring_count));
                let mut score = ring::Score::new(&kinds);
                let mut prefix = Vec::with_capacity(hits.len() + 1);
                prefix.push(Achievement::from(&score));
                for hit in &hits {
                    let kind = match hit.target {
                        Target::Ring { kind, .. } => kind,
                        Target::Line { .. } => ring::Kind::Tap,
                    };
                    score.add(kind, ring::Grade::CriticalPerfect, None);
                    prefix.push(Achievement::from(&score));
                }
                let scores = Scores::Ring {
                    prefix,
                    dx_loss: score.dx_loss(),
                    dx_rank: score.dx_rank(),
                };
                (scores, score.achievement_left())
            }
            PlayfieldKind::Lines => {
                let mut score = falling::Score::new(hits.len());
                let mut prefix = Vec::with_capacity(hits.len() + 1);
                prefix.push(0);
                for _ in &hits {
                    score.add_grade(falling::Grade::Perfect, None);
                    prefix.push(score.score());
                }
                (Scores::Lines(prefix), score.live_accuracy() * 100.0)
            }
        };
        Some(Self { hits, scores, progress })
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
        let (score, ring) = match &self.scores {
            Scores::Ring {
                prefix,
                dx_loss,
                dx_rank,
            } => {
                let value = prefix[combo];
                let details = RingDetails {
                    from_base: value.from_base,
                    classic: value.classic,
                    classic_from_base: value.classic_from_base,
                    dx_loss: *dx_loss,
                    dx_rank: *dx_rank,
                };
                (Value::Achievement(value.current), Some(details))
            }
            Scores::Lines(prefix) => (Value::Points(prefix[combo]), None),
        };
        State {
            combo,
            score,
            ring,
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
