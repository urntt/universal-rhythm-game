//! Grades and scores of ring charts.
//!
//! The windows and the score follow MajdataPlay (checked against `NoteDrop.cs`, `TouchDrop.cs` and
//! `ObjectCounter.cs` of its `urntt/MajdataPlay` fork, GPL-3.0; only the behavior is followed, no code is used).
//! Windows are counted in frames of 1/60 s of real time:
//!
//! | Offset | Tap, Hold head and slide head | Touch and Touch Hold head |
//! | --- | --- | --- |
//! | Critical Perfect | 1 frame either way | up to 9 frames early, or up to 9 late |
//! | Perfect (2nd, 3rd) | 2, 3 | 10.5, 12 late |
//! | Great (1st, 2nd, 3rd) | 4, 5, 6 | 13, 14, 15 late |
//! | Good | up to 9 | up to 18 late |
//!
//! A Touch pressed more than 9 frames early is not judged. An EX note that is hit is always a Critical Perfect.
//!
//! [`Score`] counts each note as MajdataPlay does: a Tap or Touch is worth 500, a Hold or Touch Hold 1000, a slide
//! path 1500 and a Break 2500 with a bonus of up to 100. A slide head is a Tap of its own, or a Break when the head
//! is one, and a slide without a head counts only its paths.
//!
//! [`Strictness`] lowers grades as MajdataPlay's MAJI, GACHI and GORI judge styles do, with the same windows.

use urg_urc::Chart;
use urg_urc::ring::{RingNoteKind, SlideHead};

mod keys;
pub mod touch;

pub use keys::{
    ButtonScheme, JudgeMode, Judgment, KeyJudge, Part, PathPassed, Rules, Schemes, SlideScheme, TouchScheme,
};
pub use touch::TouchJudge;

/// The length of one frame of the windows, in seconds.
pub const FRAME: f64 = 1.0 / 60.0;

/// How well a ring note was played, from best to worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Grade {
    /// Critical Perfect.
    CriticalPerfect,
    /// Perfect, in its 2nd band.
    Perfect2,
    /// Perfect, in its 3rd band.
    Perfect3,
    /// Great, in its 1st band.
    Great1,
    /// Great, in its 2nd band.
    Great2,
    /// Great, in its 3rd band.
    Great3,
    /// Good.
    Good,
    /// Not hit, or a mine that was hit.
    Miss,
}

impl Grade {
    /// Every grade, from best to worst.
    pub const ALL: [Self; 8] = [
        Self::CriticalPerfect,
        Self::Perfect2,
        Self::Perfect3,
        Self::Great1,
        Self::Great2,
        Self::Great3,
        Self::Good,
        Self::Miss,
    ];

    /// The grade's name in saved results and the JSON of the CLI and the web library, such as `critical_perfect` or
    /// `great_2`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::CriticalPerfect => "critical_perfect",
            Self::Perfect2 => "perfect_2",
            Self::Perfect3 => "perfect_3",
            Self::Great1 => "great_1",
            Self::Great2 => "great_2",
            Self::Great3 => "great_3",
            Self::Good => "good",
            Self::Miss => "miss",
        }
    }

    /// The grade group shown to players: Critical Perfect, Perfect, Great, Good or Miss.
    pub const fn group(self) -> Group {
        match self {
            Self::CriticalPerfect => Group::CriticalPerfect,
            Self::Perfect2 | Self::Perfect3 => Group::Perfect,
            Self::Great1 | Self::Great2 | Self::Great3 => Group::Great,
            Self::Good => Group::Good,
            Self::Miss => Group::Miss,
        }
    }

    /// The grade this one becomes under `strictness`. Each step down keeps fewer grades: [`Strictness::Maji`] lowers
    /// a 3rd-band Perfect to a Great and every Great to a Good, [`Strictness::Gachi`] keeps only Critical Perfects and
    /// lowers 2nd and 3rd-band Perfects to a Great and a Good, and [`Strictness::Gori`] keeps only Critical Perfects.
    /// Grades they do not keep are Misses.
    ///
    /// ```
    /// use urg_gameplay::ring::{Grade, Strictness};
    ///
    /// assert_eq!(Grade::Perfect3.under(Strictness::Maji), Grade::Great1);
    /// assert_eq!(Grade::Perfect3.under(Strictness::Gachi), Grade::Good);
    /// assert_eq!(Grade::Perfect2.under(Strictness::Gori), Grade::Miss);
    /// ```
    #[must_use]
    pub const fn under(self, strictness: Strictness) -> Self {
        match (strictness, self) {
            (Strictness::Normal, grade)
            | (_, grade @ (Self::CriticalPerfect | Self::Miss))
            | (Strictness::Maji, grade @ Self::Perfect2) => grade,
            (Strictness::Maji, Self::Perfect3) | (Strictness::Gachi, Self::Perfect2) => Self::Great1,
            (Strictness::Maji, Self::Great1 | Self::Great2 | Self::Great3) | (Strictness::Gachi, Self::Perfect3) => {
                Self::Good
            }
            (Strictness::Maji, Self::Good)
            | (Strictness::Gachi, Self::Great1 | Self::Great2 | Self::Great3 | Self::Good)
            | (Strictness::Gori, _) => Self::Miss,
        }
    }

    /// The grade of a Tap, Hold head or slide head hit `offset` real seconds from its time (negative when early),
    /// or `None` when the press is outside the 9-frame window and hits nothing.
    pub fn of_tap(offset: f64) -> Option<Self> {
        let frames = offset.abs() / FRAME;
        Some(match frames {
            _ if frames <= 1.0 => Self::CriticalPerfect,
            _ if frames <= 2.0 => Self::Perfect2,
            _ if frames <= 3.0 => Self::Perfect3,
            _ if frames <= 4.0 => Self::Great1,
            _ if frames <= 5.0 => Self::Great2,
            _ if frames <= 6.0 => Self::Great3,
            _ if frames <= 9.0 => Self::Good,
            _ => return None,
        })
    }

    /// The grade of a slide played as a row of check points, such as the Drags a slide becomes on a judgment line,
    /// from whether each point was hit, in order along the path. It is the better of two grades, as in Falling
    /// Mode:
    ///
    /// - by position: every point hit is a Critical Perfect, the first and the last a 2nd-band Perfect, the first and
    ///   at least one more a 1st-band Great, any point a Good, and none a Miss;
    /// - by share: of `x` points, at least `max(1, ⌊x⌋)` hits is a Critical Perfect, `max(1, ⌊0.75x⌋)` a 2nd-band
    ///   Perfect, `max(1, ⌊0.5x⌋)` a 1st-band Great and `max(1, ⌊0.25x⌋)` a Good.
    ///
    /// A slide with no check points is a Critical Perfect.
    ///
    /// ```
    /// use urg_gameplay::ring::Grade;
    ///
    /// // Only the ends of five points: a Perfect by position.
    /// assert_eq!(Grade::of_check_points(&[true, false, false, false, true]), Grade::Perfect2);
    /// // Six of eight without the first: a Perfect by share.
    /// let hits = [false, true, true, true, true, true, true, false];
    /// assert_eq!(Grade::of_check_points(&hits), Grade::Perfect2);
    /// ```
    #[must_use]
    pub fn of_check_points(hits: &[bool]) -> Self {
        let total = hits.len();
        let hit = hits.iter().filter(|&&is_hit| is_hit).count();
        let (first, last) = (hits.first() == Some(&true), hits.last() == Some(&true));
        let by_position = match () {
            () if hit == total => Self::CriticalPerfect,
            () if first && last => Self::Perfect2,
            () if first && hit >= 2 => Self::Great1,
            () if hit > 0 => Self::Good,
            () => Self::Miss,
        };
        // max(1, ⌊x × quarters / 4⌋) in whole numbers, so no rounding moves a threshold.
        let needs = |quarters: usize| (total * quarters / 4).max(1);
        let by_share = match hit {
            0 => Self::Miss,
            _ if hit >= needs(4) => Self::CriticalPerfect,
            _ if hit >= needs(3) => Self::Perfect2,
            _ if hit >= needs(2) => Self::Great1,
            _ if hit >= needs(1) => Self::Good,
            _ => Self::Miss,
        };
        by_position.min(by_share)
    }

    /// The grade of a Touch or Touch Hold head hit `offset` real seconds from its time, or `None` when the press is
    /// more than 9 frames early or more than 18 frames late.
    pub fn of_touch(offset: f64) -> Option<Self> {
        let frames = offset.abs() / FRAME;
        if offset < 0.0 {
            return (frames <= 9.0).then_some(Self::CriticalPerfect);
        }
        Some(match frames {
            _ if frames <= 9.0 => Self::CriticalPerfect,
            _ if frames <= 10.5 => Self::Perfect2,
            _ if frames <= 12.0 => Self::Perfect3,
            _ if frames <= 13.0 => Self::Great1,
            _ if frames <= 14.0 => Self::Great2,
            _ if frames <= 15.0 => Self::Great3,
            _ if frames <= 18.0 => Self::Good,
            _ => return None,
        })
    }
}

/// How strictly a [`KeyJudge`] grades, as MajdataPlay's judge styles and VISION's strict judgment presets: the
/// windows stay the same and [`Grade::under`] lowers each grade the stricter levels do not keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strictness {
    /// Every grade as its window gives it.
    #[default]
    Normal,
    /// MAJI: Perfects that are not in the 3rd band and Critical Perfects stay.
    Maji,
    /// GACHI: only Critical Perfects stay; 2nd and 3rd-band Perfects become a Great and a Good.
    Gachi,
    /// GORI: anything but a Critical Perfect is a Miss.
    Gori,
}

/// The grade groups shown to players.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    /// Critical Perfect.
    CriticalPerfect,
    /// Perfect.
    Perfect,
    /// Great.
    Great,
    /// Good.
    Good,
    /// Miss.
    Miss,
}

/// What a judged note counts as in the score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A Tap or a slide head, worth 500.
    Tap,
    /// A Touch, worth 500.
    Touch,
    /// A Hold or a Touch Hold, worth 1000.
    Hold,
    /// A slide path, worth 1500.
    Slide,
    /// A Break of any shape, worth 2500 and a bonus of up to 100.
    Break,
}

impl Kind {
    /// Points to show for this judgment, including a Break's bonus. Achievement percentages
    /// still normalize the base and bonus separately.
    pub const fn judgment_points(self, grade: Grade) -> u64 {
        let (base, bonus, _) = points_of(self, grade);
        base + bonus
    }

    /// The base score of a note of this kind that is a Critical Perfect.
    pub const fn base(self) -> u64 {
        match self {
            Self::Tap | Self::Touch => 500,
            Self::Hold => 1000,
            Self::Slide => 1500,
            Self::Break => 2500,
        }
    }

    /// What every judged part of a ring chart counts as, in the order of the chart: each note, and for a slide its
    /// head (unless it has none) and then each of its paths. Raw notes are not judged.
    pub fn of_chart(chart: &Chart) -> Vec<Self> {
        let mut kinds = Vec::new();
        let notes = chart.ring.iter().flat_map(|ring| &ring.notes);
        for note in notes {
            let or_break = |kind: Self, is_break: bool| if is_break { Self::Break } else { kind };
            let is_break = note.modifiers.is_break;
            match &note.kind {
                RingNoteKind::Tap { .. } => kinds.push(or_break(Self::Tap, is_break)),
                RingNoteKind::Touch { .. } => kinds.push(or_break(Self::Touch, is_break)),
                RingNoteKind::Hold { .. } | RingNoteKind::TouchHold { .. } => {
                    kinds.push(or_break(Self::Hold, is_break));
                }
                RingNoteKind::Slide { head, tracks, .. } => {
                    if !matches!(head, SlideHead::Hidden { .. }) {
                        kinds.push(or_break(Self::Tap, is_break));
                    }
                    kinds.extend(
                        tracks
                            .iter()
                            .map(|track| or_break(Self::Slide, track.modifiers.is_break)),
                    );
                }
                RingNoteKind::Raw { .. } => {}
            }
        }
        kinds
    }
}

/// Which way a judgment missed its time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Timing {
    /// Early.
    Fast,
    /// Late.
    Late,
}

/// The rank shown for an achievement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Rank {
    /// Below 50%.
    D,
    /// From 50%.
    C,
    /// From 60%.
    B,
    /// From 70%.
    BB,
    /// From 75%.
    BBB,
    /// From 80%.
    A,
    /// From 90%.
    AA,
    /// From 94%.
    AAA,
    /// From 97%.
    S,
    /// From 98%.
    SPlus,
    /// From 99%.
    SS,
    /// From 99.5%.
    SSPlus,
    /// From 100%.
    SSS,
    /// From 100.5%.
    SSSPlus,
}

impl Rank {
    /// The rank's name in the JSON of the CLI and the web library: `sss_plus`, `sss`, `ss_plus`, `ss`, `s_plus`,
    /// `s`, `aaa`, `aa`, `a`, `bbb`, `bb`, `b`, `c` or `d`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::SSSPlus => "sss_plus",
            Self::SSS => "sss",
            Self::SSPlus => "ss_plus",
            Self::SS => "ss",
            Self::SPlus => "s_plus",
            Self::S => "s",
            Self::AAA => "aaa",
            Self::AA => "aa",
            Self::A => "a",
            Self::BBB => "bbb",
            Self::BB => "bb",
            Self::B => "b",
            Self::C => "c",
            Self::D => "d",
        }
    }

    /// The rank of an achievement in percent.
    pub fn of(achievement: f64) -> Self {
        const STEPS: [(f64, Rank); 13] = [
            (100.5, Rank::SSSPlus),
            (100.0, Rank::SSS),
            (99.5, Rank::SSPlus),
            (99.0, Rank::SS),
            (98.0, Rank::SPlus),
            (97.0, Rank::S),
            (94.0, Rank::AAA),
            (90.0, Rank::AA),
            (80.0, Rank::A),
            (75.0, Rank::BBB),
            (70.0, Rank::BB),
            (60.0, Rank::B),
            (50.0, Rank::C),
        ];
        STEPS
            .iter()
            .find(|(floor, _)| achievement >= *floor)
            .map_or(Self::D, |&(_, rank)| rank)
    }
}

/// The bonus of a Break that is a Critical Perfect.
const BREAK_BONUS: u64 = 100;

/// The DX score a grade loses.
const fn dx_loss(grade: Grade) -> u64 {
    match grade.group() {
        Group::CriticalPerfect => 0,
        Group::Perfect => 1,
        Group::Great => 2,
        Group::Good | Group::Miss => 3,
    }
}

/// The base score, bonus and classic bonus a note of `kind` earns with `grade`.
const fn points_of(kind: Kind, grade: Grade) -> (u64, u64, u64) {
    if let Kind::Break = kind {
        return match grade {
            Grade::CriticalPerfect => (2500, BREAK_BONUS, 100),
            Grade::Perfect2 => (2500, 75, 50),
            Grade::Perfect3 => (2500, 50, 0),
            Grade::Great1 => (2000, 40, 0),
            Grade::Great2 => (1500, 40, 0),
            Grade::Great3 => (1250, 40, 0),
            Grade::Good => (1000, 30, 0),
            Grade::Miss => (0, 0, 0),
        };
    }
    let full = kind.base();
    let base = match grade.group() {
        Group::CriticalPerfect | Group::Perfect => full,
        Group::Great => full * 4 / 5,
        Group::Good => full / 2,
        Group::Miss => 0,
    };
    (base, 0, 0)
}

/// One check point of a note played as several, for [`Score::add_check_points`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckPoint {
    /// The point's grade.
    pub grade: Grade,
    /// Which way it missed its time, if it did.
    pub timing: Option<Timing>,
    /// The point's share of the note, against the other points' weights.
    pub weight: u32,
}

/// The weights of `count` check points along a slide path, for [`Score::add_check_points`]: each end weighs
/// `end_weight` and every other point 1, as in VISION's mixed scoring, where only the shares change and the slide
/// keeps its whole score. With `end_weight` 1 the points share alike; a single point weighs 1.
///
/// ```
/// use urg_gameplay::ring::check_point_weights;
///
/// assert_eq!(check_point_weights(5, 2), [2, 1, 1, 1, 2]);
/// assert_eq!(check_point_weights(1, 3), [1]);
/// ```
#[must_use]
pub fn check_point_weights(count: usize, end_weight: u32) -> Vec<u32> {
    let mut weights = vec![1; count];
    if count >= 2 {
        weights[0] = end_weight;
        weights[count - 1] = end_weight;
    }
    weights
}

/// How fully a chart was combo'd, from best to worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Combo {
    /// Every note is a Critical Perfect.
    AllPerfectPlus,
    /// Every note is a Perfect or better.
    AllPerfect,
    /// No Good or Miss.
    FullComboPlus,
    /// No Miss.
    FullCombo,
    /// At least one Miss, or nothing judged yet.
    None,
}

impl Combo {
    /// The combo's name in the JSON of the CLI and the web library: `all_perfect_plus`, `all_perfect`,
    /// `full_combo_plus` or `full_combo`, and `None` for [`Combo::None`].
    pub const fn name(self) -> Option<&'static str> {
        match self {
            Self::AllPerfectPlus => Some("all_perfect_plus"),
            Self::AllPerfect => Some("all_perfect"),
            Self::FullComboPlus => Some("full_combo_plus"),
            Self::FullCombo => Some("full_combo"),
            Self::None => None,
        }
    }
}

/// A DX star level and how many more DX points may be lost without dropping below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DxRank {
    /// One to five stars.
    pub stars: u8,
    /// Distance to the lowest integer score that still earns this star level.
    pub margin: u64,
}

impl DxRank {
    /// MajdataPlay's DXScoreRank uses strict percentage thresholds. Exactly 97% earns
    /// four stars. Use integer arithmetic so the first point over a boundary is stable.
    pub fn of(score: u64, maximum: u64) -> Option<Self> {
        if maximum == 0 || score > maximum {
            return None;
        }
        for (stars, percent) in [(5, 97_u128), (4, 95), (3, 93), (2, 90), (1, 85)] {
            let lower = (u128::from(maximum) * percent / 100) as u64;
            if score > lower {
                return Some(Self {
                    stars,
                    margin: score - lower - 1,
                });
            }
        }
        None
    }
}

/// Achievement, DX score and combo from judgments, as MajdataPlay counts them.
///
/// Integer points are kept, so the order of the judgments never changes the result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Score {
    total_base: u64,
    total_bonus: u64,
    notes: u64,
    base: u64,
    bonus: u64,
    classic_bonus: u64,
    lost_base: u64,
    lost_bonus: u64,
    lost_dx: u64,
    counts: [u64; 8],
    judged: u64,
    combo: u64,
    max_combo: u64,
    fast: u64,
    late: u64,
}

impl Score {
    /// No judgments yet, out of notes of the given kinds.
    pub fn new(kinds: &[Kind]) -> Self {
        let breaks = kinds.iter().filter(|kind| **kind == Kind::Break).count() as u64;
        Self {
            total_base: kinds.iter().map(|kind| kind.base()).sum(),
            total_bonus: breaks * 100,
            notes: kinds.len() as u64,
            base: 0,
            bonus: 0,
            classic_bonus: 0,
            lost_base: 0,
            lost_bonus: 0,
            lost_dx: 0,
            counts: [0; 8],
            judged: 0,
            combo: 0,
            max_combo: 0,
            fast: 0,
            late: 0,
        }
    }

    /// No judgments yet, out of the notes of a ring chart. See [`Kind::of_chart`].
    pub fn of_chart(chart: &Chart) -> Self {
        Self::new(&Kind::of_chart(chart))
    }

    /// Adds the judgment of a note of `kind`. `timing` is which way it missed its time, if it did; only Greats and
    /// Goods are counted as fast or late.
    pub fn add(&mut self, kind: Kind, grade: Grade, timing: Option<Timing>) {
        self.count_judgment(grade, timing);
        self.lost_dx += dx_loss(grade);
        let (base, bonus, classic) = points_of(kind, grade);
        self.earn(kind, base, bonus, classic);
    }

    /// Adds a note of `kind` that was played as several check points, each judged on its own, such as a slide path
    /// that became Drags on a judgment line, scored in VISION's mixed way: every point is a judgment of its own
    /// and keeps the combo going or breaks it, while the points share the note's score by their weights (see
    /// [`check_point_weights`]). The note earns the weighted share of what each point's grade would earn it,
    /// rounded down, and loses the weighted share of DX score, rounded up, so it still counts as one note in the
    /// highest DX score. Points whose weights are all 0 share alike; no points add nothing.
    ///
    /// ```
    /// use urg_gameplay::ring::{CheckPoint, Grade, Kind, Score, check_point_weights};
    ///
    /// let mut score = Score::new(&[Kind::Slide]);
    /// // Ten points with the ends twice as heavy; only the ends hit: 4 of 12 shares of 1500.
    /// let weights = check_point_weights(10, 2);
    /// let points: Vec<CheckPoint> = weights
    ///     .iter()
    ///     .enumerate()
    ///     .map(|(index, &weight)| {
    ///         let grade = if index == 0 || index == 9 { Grade::CriticalPerfect } else { Grade::Miss };
    ///         CheckPoint { grade, timing: None, weight }
    ///     })
    ///     .collect();
    /// score.add_check_points(Kind::Slide, &points);
    /// assert_eq!(score.combo(), 1);
    /// assert_eq!(score.max_combo(), 1);
    /// assert!((score.achievement() - 100.0 / 3.0).abs() < 1e-9);
    /// ```
    pub fn add_check_points(&mut self, kind: Kind, points: &[CheckPoint]) {
        if points.is_empty() {
            return;
        }
        let total: u64 = points.iter().map(|point| u64::from(point.weight)).sum();
        let weight = |point: &CheckPoint| if total == 0 { 1 } else { u64::from(point.weight) };
        let total = if total == 0 { points.len() as u64 } else { total };
        let (mut base, mut bonus, mut classic, mut dx) = (0, 0, 0, 0);
        for point in points {
            self.count_judgment(point.grade, point.timing);
            let (point_base, point_bonus, point_classic) = points_of(kind, point.grade);
            base += weight(point) * point_base;
            bonus += weight(point) * point_bonus;
            classic += weight(point) * point_classic;
            dx += weight(point) * dx_loss(point.grade);
        }
        self.lost_dx += dx.div_ceil(total);
        self.earn(kind, base / total, bonus / total, classic / total);
    }

    fn count_judgment(&mut self, grade: Grade, timing: Option<Timing>) {
        self.counts[grade as usize] += 1;
        self.judged += 1;
        if grade == Grade::Miss {
            self.combo = 0;
        } else {
            self.combo += 1;
            self.max_combo = self.max_combo.max(self.combo);
        }
        if matches!(grade.group(), Group::Great | Group::Good) {
            match timing {
                Some(Timing::Fast) => self.fast += 1,
                Some(Timing::Late) => self.late += 1,
                None => {}
            }
        }
    }

    fn earn(&mut self, kind: Kind, base: u64, bonus: u64, classic: u64) {
        self.base += base;
        self.bonus += bonus;
        self.classic_bonus += classic;
        self.lost_base += kind.base() - base;
        if kind == Kind::Break {
            self.lost_bonus += BREAK_BONUS - bonus;
        }
    }

    /// The achievement in percent so far, from 0 to 101, counting only what has been earned.
    pub fn achievement(&self) -> f64 {
        self.percent(self.base, self.bonus)
    }

    /// The highest achievement still possible, in percent, which starts at 101 (100 for a chart without Breaks) and
    /// only falls.
    pub fn achievement_left(&self) -> f64 {
        self.percent(
            self.total_base.saturating_sub(self.lost_base),
            self.total_bonus.saturating_sub(self.lost_bonus),
        )
    }

    /// MajdataPlay's Achievement_100. Start with the remaining base points and add
    /// only the Break bonuses actually earned, excluding future bonuses.
    pub fn achievement_from_base(&self) -> f64 {
        self.percent(self.total_base.saturating_sub(self.lost_base), self.bonus)
    }

    /// The classic achievement in percent, where a Break's bonus is 100 for a Critical Perfect, 50 for a Perfect in
    /// its 2nd band and nothing otherwise, and counts in the main score, so the highest is above 100.
    pub fn classic_achievement(&self) -> f64 {
        self.classic_percent(self.base)
    }

    /// MajdataPlay's AchievementClassical_100, with classic bonuses earned so far.
    pub fn classic_from_base(&self) -> f64 {
        self.classic_percent(self.total_base.saturating_sub(self.lost_base))
    }

    fn classic_percent(&self, base: u64) -> f64 {
        if self.total_base == 0 {
            return 0.0;
        }
        (base + self.classic_bonus) as f64 / self.total_base as f64 * 100.0
    }

    fn percent(&self, base: u64, bonus: u64) -> f64 {
        let main = if self.total_base == 0 {
            0.0
        } else {
            base as f64 / self.total_base as f64 * 100.0
        };
        // MajdataPlay divides by at least 1 so that a chart without Breaks has no bonus.
        main + bonus as f64 / self.total_bonus.max(1) as f64
    }

    /// The DX score so far, counting down from the highest: 3 for each note, less 1 for a Perfect, 2 for a Great and
    /// 3 for a Good or Miss.
    pub fn dx_score(&self) -> u64 {
        (self.notes * 3).saturating_sub(self.lost_dx)
    }

    /// Number of DX points lost so far, after weighting any split check points.
    pub fn dx_loss(&self) -> u64 {
        self.max_dx_score() - self.dx_score()
    }

    /// Highest DX star level still within reach, if any.
    pub fn dx_rank(&self) -> Option<DxRank> {
        DxRank::of(self.dx_score(), self.max_dx_score())
    }

    /// The highest DX score of the chart.
    pub const fn max_dx_score(&self) -> u64 {
        self.notes * 3
    }

    /// How many judgments have each grade.
    pub const fn count(&self, grade: Grade) -> u64 {
        self.counts[grade as usize]
    }

    /// How many judgments are in a grade group.
    pub fn count_group(&self, group: Group) -> u64 {
        Grade::ALL
            .iter()
            .filter(|grade| grade.group() == group)
            .map(|&grade| self.count(grade))
            .sum()
    }

    /// The current combo.
    pub const fn combo(&self) -> u64 {
        self.combo
    }

    /// The longest combo.
    pub const fn max_combo(&self) -> u64 {
        self.max_combo
    }

    /// How many Greats and Goods were early and late.
    pub const fn fast_late(&self) -> (u64, u64) {
        (self.fast, self.late)
    }

    /// How fully the judgments so far were combo'd.
    pub fn full_combo(&self) -> Combo {
        let count = |group| self.count_group(group);
        if self.judged == 0 || count(Group::Miss) > 0 {
            Combo::None
        } else if count(Group::Good) > 0 {
            Combo::FullCombo
        } else if count(Group::Great) > 0 {
            Combo::FullComboPlus
        } else if count(Group::Perfect) > 0 {
            Combo::AllPerfect
        } else {
            Combo::AllPerfectPlus
        }
    }

    /// The rank of the achievement so far.
    pub fn rank(&self) -> Rank {
        Rank::of(self.achievement())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urg_urc::ChartFormat;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    /// `count` points with those at `hit` hit.
    fn points(count: usize, hit: &[usize]) -> Vec<bool> {
        (0..count).map(|index| hit.contains(&index)).collect()
    }

    #[test]
    fn check_points_take_the_better_of_position_and_share() {
        let cases = [
            (points(5, &[0, 1, 2, 3, 4]), Grade::CriticalPerfect),
            (points(5, &[0, 4]), Grade::Perfect2),
            (points(5, &[1, 2, 3, 4]), Grade::Perfect2),
            (points(8, &[0, 3, 5]), Grade::Great1),
            (points(8, &[1, 2, 3, 4, 5, 6]), Grade::Perfect2),
            (points(8, &[3]), Grade::Good),
            (points(8, &[]), Grade::Miss),
            (points(2, &[0]), Grade::Perfect2),
            (points(0, &[]), Grade::CriticalPerfect),
            // By share alone, for eight points.
            (points(8, &[1, 2, 3, 4, 5, 6, 7]), Grade::Perfect2),
            (points(8, &[1, 2, 3, 4, 5]), Grade::Great1),
            (points(8, &[1, 2, 3, 4]), Grade::Great1),
            (points(8, &[1, 2, 3]), Grade::Good),
            (points(8, &[1, 2]), Grade::Good),
            // Few points still need at least one hit, and a share is rounded down.
            (points(3, &[1]), Grade::Great1),
            (points(3, &[1, 2]), Grade::Perfect2),
            (points(1, &[0]), Grade::CriticalPerfect),
            (points(1, &[]), Grade::Miss),
        ];
        for (hits, grade) in cases {
            assert_eq!(Grade::of_check_points(&hits), grade, "{hits:?}");
        }
    }

    #[test]
    fn taps_are_graded_by_frames() {
        let cases = [
            (0.0, Some(Grade::CriticalPerfect)),
            (-FRAME, Some(Grade::CriticalPerfect)),
            (1.5 * FRAME, Some(Grade::Perfect2)),
            (-3.0 * FRAME, Some(Grade::Perfect3)),
            (3.5 * FRAME, Some(Grade::Great1)),
            (-5.0 * FRAME, Some(Grade::Great2)),
            (6.0 * FRAME, Some(Grade::Great3)),
            (-9.0 * FRAME, Some(Grade::Good)),
            (9.5 * FRAME, None),
        ];
        for (offset, grade) in cases {
            assert_eq!(Grade::of_tap(offset), grade, "{offset}");
        }
    }

    #[test]
    fn touches_are_graded_late_only() {
        let cases = [
            (-9.0 * FRAME, Some(Grade::CriticalPerfect)),
            (-9.5 * FRAME, None),
            (9.0 * FRAME, Some(Grade::CriticalPerfect)),
            (10.5 * FRAME, Some(Grade::Perfect2)),
            (11.0 * FRAME, Some(Grade::Perfect3)),
            (13.0 * FRAME, Some(Grade::Great1)),
            (14.0 * FRAME, Some(Grade::Great2)),
            (15.0 * FRAME, Some(Grade::Great3)),
            (18.0 * FRAME, Some(Grade::Good)),
            (18.5 * FRAME, None),
        ];
        for (offset, grade) in cases {
            assert_eq!(Grade::of_touch(offset), grade, "{offset}");
        }
        assert_eq!(Grade::Great2.group(), Group::Great);
    }

    #[test]
    fn charts_count_slide_heads_and_paths() {
        let chart = urg_format_simai::Simai
            .import(b"&first=0\n&inote_5=(120){4}1,2b,3h[4:1],1-5[4:1],2?-6[4:1],3b-7[4:1]b,Ch[4:1],B1,E\n")
            .expect("the chart reads")
            .document
            .charts
            .remove(0);
        let kinds = Kind::of_chart(&chart);
        use Kind::{Break, Hold, Slide, Tap, Touch};
        assert_eq!(kinds, [Tap, Break, Hold, Tap, Slide, Slide, Break, Break, Hold, Touch]);
        let score = Score::of_chart(&chart);
        assert_eq!(score.max_dx_score(), 30);
        assert_eq!(score.total_base, 500 * 3 + 1000 * 2 + 1500 * 2 + 2500 * 3);
    }

    #[test]
    fn dx_star_thresholds_are_exclusive_and_margin_ends_at_the_first_qualifying_point() {
        for (stars, threshold) in [(1, 85), (2, 90), (3, 93), (4, 95), (5, 97)] {
            let before = stars - 1;
            for value in [threshold - 1, threshold] {
                assert_eq!(DxRank::of(value, 100).map_or(0, |rank| rank.stars), before);
            }
            assert_eq!(DxRank::of(threshold + 1, 100), Some(DxRank { stars, margin: 0 }));
        }
        assert_eq!(DxRank::of(100, 100), Some(DxRank { stars: 5, margin: 2 }));
        assert_eq!(DxRank::of(0, 0), None);
        assert_eq!(DxRank::of(211, 210), None);
        assert_eq!(DxRank::of(u64::MAX, u64::MAX).unwrap().stars, 5);
        let mut score = Score::new(&[Kind::Tap; 100]);
        assert_eq!(score.dx_rank(), Some(DxRank { stars: 5, margin: 8 }));
        for _ in 0..3 {
            score.add(Kind::Tap, Grade::Miss, None);
        }
        assert_eq!(score.dx_loss(), 9);
        assert_eq!(score.dx_rank(), Some(DxRank { stars: 4, margin: 5 }));
    }

    #[test]
    fn remaining_base_counts_only_earned_break_bonuses_in_each_system() {
        let mut score = Score::new(&[Kind::Break, Kind::Break]);
        assert_eq!(score.achievement_from_base(), 100.0);
        assert_eq!(score.classic_from_base(), 100.0);
        assert_eq!(score.achievement_left(), 101.0);
        score.add(Kind::Break, Grade::Perfect2, None);
        assert!(close(score.achievement_from_base(), 100.375));
        assert!(close(score.classic_from_base(), 101.0));
        assert!(close(score.achievement_left(), 100.875));
        score.add(Kind::Break, Grade::Miss, None);
        assert!(close(score.achievement_from_base(), score.achievement()));
        assert!(close(score.classic_from_base(), score.classic_achievement()));
        for (kinds, expected) in [(&[][..], 0.0), (&[Kind::Hold][..], 100.0)] {
            let score = Score::new(kinds);
            assert_eq!(score.achievement_left(), expected);
            assert_eq!(score.achievement_from_base(), expected);
            assert_eq!(score.classic_from_base(), expected);
        }
    }

    #[test]
    fn scores_follow_the_formula() {
        let kinds = [Kind::Tap, Kind::Hold, Kind::Break, Kind::Slide];
        let mut score = Score::new(&kinds);
        assert_eq!(score.achievement(), 0.0);
        assert!(close(score.achievement_left(), 101.0));
        assert_eq!(score.full_combo(), Combo::None);
        score.add(Kind::Tap, Grade::CriticalPerfect, None);
        score.add(Kind::Hold, Grade::Great1, Some(Timing::Late));
        assert_eq!(score.full_combo(), Combo::FullComboPlus);
        score.add(Kind::Break, Grade::Perfect2, Some(Timing::Fast));
        score.add(Kind::Slide, Grade::Good, Some(Timing::Fast));
        // 500 + 800 + 2500 + 750 out of 5500, and a bonus of 75 out of 100.
        assert!(close(score.achievement(), 4550.0 / 5500.0 * 100.0 + 0.75));
        assert!(close(score.achievement_left(), score.achievement()));
        assert!(close(score.classic_achievement(), 4600.0 / 5500.0 * 100.0));
        assert_eq!(score.dx_score(), 12 - 2 - 1 - 3);
        assert_eq!(score.fast_late(), (1, 1));
        assert_eq!((score.combo(), score.max_combo()), (4, 4));
        assert_eq!(score.full_combo(), Combo::FullCombo);
        assert_eq!(score.count_group(Group::Perfect), 1);
        assert_eq!(score.rank(), Rank::A);
        score.add(Kind::Tap, Grade::Miss, None);
        assert_eq!((score.combo(), score.full_combo()), (0, Combo::None));
    }

    #[test]
    fn breaks_and_perfect_plays() {
        let mut all = Score::new(&[Kind::Break, Kind::Touch]);
        all.add(Kind::Break, Grade::CriticalPerfect, None);
        all.add(Kind::Touch, Grade::CriticalPerfect, None);
        assert!(close(all.achievement(), 101.0));
        assert_eq!((all.rank(), all.full_combo()), (Rank::SSSPlus, Combo::AllPerfectPlus));
        let mut perfect = Score::new(&[Kind::Tap]);
        perfect.add(Kind::Tap, Grade::Perfect3, Some(Timing::Late));
        assert_eq!(perfect.full_combo(), Combo::AllPerfect);
        assert_eq!(perfect.fast_late(), (0, 0), "a Perfect is not counted as late");
        // A chart without Breaks has no bonus, so its highest achievement is 100.
        assert!(close(perfect.achievement(), 100.0));
        for (grade, base) in [
            (Grade::Perfect3, 2500),
            (Grade::Great1, 2000),
            (Grade::Great2, 1500),
            (Grade::Great3, 1250),
            (Grade::Good, 1000),
            (Grade::Miss, 0),
        ] {
            let mut score = Score::new(&[Kind::Break]);
            score.add(Kind::Break, grade, None);
            assert_eq!(score.base, base, "{grade:?}");
        }
        let empty = Score::new(&[]);
        assert_eq!((empty.achievement(), empty.classic_achievement()), (0.0, 0.0));
        assert_eq!(Rank::of(49.9), Rank::D);
        assert_eq!(Rank::of(99.5), Rank::SSPlus);
    }

    fn check_points(grades: &[Grade], weights: &[u32]) -> Vec<CheckPoint> {
        grades
            .iter()
            .zip(weights)
            .map(|(&grade, &weight)| CheckPoint {
                grade,
                timing: None,
                weight,
            })
            .collect()
    }

    #[test]
    fn check_points_that_are_all_critical_perfects_score_as_the_whole_note() {
        for kind in [Kind::Slide, Kind::Break] {
            let mut whole = Score::new(&[kind]);
            whole.add(kind, Grade::CriticalPerfect, None);
            let mut split = Score::new(&[kind]);
            split.add_check_points(
                kind,
                &check_points(&[Grade::CriticalPerfect; 4], &check_point_weights(4, 3)),
            );
            assert_eq!(split.achievement(), whole.achievement());
            assert_eq!(split.classic_achievement(), whole.classic_achievement());
            assert_eq!(split.dx_score(), whole.dx_score());
            assert_eq!(split.max_dx_score(), 3);
            assert_eq!((split.combo(), split.count(Grade::CriticalPerfect)), (4, 4));
            assert_eq!(split.full_combo(), Combo::AllPerfectPlus);
        }
    }

    #[test]
    fn check_points_share_the_note_by_weight() {
        let mut score = Score::new(&[Kind::Slide]);
        let grades = [
            Grade::CriticalPerfect,
            Grade::Miss,
            Grade::Miss,
            Grade::Great1,
            Grade::CriticalPerfect,
        ];
        // 2 + 0 + 0 + 1 × 4/5 + 2 = 4.8 of 7 shares of 1500 earned, rounded down to 1028.
        score.add_check_points(Kind::Slide, &check_points(&grades, &check_point_weights(5, 2)));
        assert!(close(score.achievement(), 1028.0 / 1500.0 * 100.0));
        assert!(close(score.achievement_left(), score.achievement()));
        // DX: (0 + 3 + 3 + 2 + 0) / 7 rounded up loses 2.
        assert_eq!(score.dx_score(), 1);
        assert_eq!((score.combo(), score.max_combo()), (2, 2));
        assert_eq!(score.full_combo(), Combo::None);
    }

    #[test]
    fn check_points_with_no_weight_share_alike_and_no_points_add_nothing() {
        let mut score = Score::new(&[Kind::Slide]);
        score.add_check_points(Kind::Slide, &[]);
        assert_eq!(score.combo(), 0);
        assert!(close(score.achievement_left(), 100.0));
        score.add_check_points(
            Kind::Slide,
            &check_points(&[Grade::CriticalPerfect, Grade::Miss], &[0, 0]),
        );
        assert!(close(score.achievement(), 50.0));
    }

    #[test]
    fn break_check_points_share_the_bonus() {
        let mut score = Score::new(&[Kind::Break]);
        score.add_check_points(
            Kind::Break,
            &check_points(&[Grade::CriticalPerfect, Grade::Good], &[1, 1]),
        );
        // (2500 + 1000) / 2 base and (100 + 30) / 2 bonus.
        assert!(close(score.achievement(), 1750.0 / 2500.0 * 100.0 + 0.65));
        assert!(close(score.achievement_left(), score.achievement()));
        assert!(close(score.classic_achievement(), (1750.0 + 50.0) / 2500.0 * 100.0));
    }

    #[test]
    fn check_point_weights_weigh_the_ends() {
        assert_eq!(check_point_weights(0, 2), Vec::<u32>::new());
        assert_eq!(check_point_weights(2, 2), [2, 2]);
        let weights = check_point_weights(10, 2);
        assert_eq!(weights.iter().sum::<u32>(), 12);
        assert_eq!(check_point_weights(3, 1), [1, 1, 1]);
    }

    fn kind_and_grade() -> impl proptest::strategy::Strategy<Value = (Kind, Grade)> {
        let kinds = [Kind::Tap, Kind::Touch, Kind::Hold, Kind::Slide, Kind::Break];
        (
            proptest::sample::select(kinds.to_vec()),
            proptest::sample::select(Grade::ALL.to_vec()),
        )
    }

    fn scored(judged: &[(Kind, Grade)]) -> Score {
        let kinds: Vec<Kind> = judged.iter().map(|&(kind, _)| kind).collect();
        let mut score = Score::new(&kinds);
        for &(kind, grade) in judged {
            score.add(kind, grade, None);
        }
        score
    }

    proptest::proptest! {
        /// A better grade never lowers any score, the order of the judgments changes no score, what is earned never
        /// passes what is still possible, and once every note is judged the two meet.
        #[test]
        fn scores_only_rise_with_better_grades(
            judged in proptest::collection::vec(kind_and_grade(), 1..20),
            pick in proptest::prelude::any::<proptest::sample::Index>(),
            better in proptest::prelude::any::<proptest::sample::Index>(),
        ) {
            let score = scored(&judged);
            proptest::prop_assert!(score.achievement() <= score.achievement_left() + 1e-9);
            proptest::prop_assert!(close(score.achievement(), score.achievement_left()));
            let mut reversed = judged.clone();
            reversed.reverse();
            let other = scored(&reversed);
            proptest::prop_assert_eq!(
                (other.achievement(), other.classic_achievement(), other.dx_score(), other.max_combo() > 0),
                (score.achievement(), score.classic_achievement(), score.dx_score(), score.max_combo() > 0)
            );
            let index = pick.index(judged.len());
            let mut improved = judged.clone();
            let grade = judged[index].1;
            improved[index].1 = Grade::ALL[better.index(grade as usize + 1)];
            let higher = scored(&improved);
            proptest::prop_assert!(higher.achievement() >= score.achievement() - 1e-9);
            proptest::prop_assert!(higher.classic_achievement() >= score.classic_achievement() - 1e-9);
            proptest::prop_assert!(higher.dx_score() >= score.dx_score());
            proptest::prop_assert!(higher.rank() >= score.rank());
            let mut partial = Score::new(&judged.iter().map(|&(kind, _)| kind).collect::<Vec<_>>());
            for &(kind, grade) in &judged[..index] {
                partial.add(kind, grade, None);
                proptest::prop_assert!(partial.achievement() <= partial.achievement_left() + 1e-9);
            }
        }

        /// A note played as check points that all take one grade scores as that grade, and a better point never
        /// lowers the note's score.
        #[test]
        fn check_points_share_a_note_score(
            kind in proptest::sample::select(vec![Kind::Tap, Kind::Hold, Kind::Slide, Kind::Break]),
            points in proptest::collection::vec(
                (proptest::sample::select(Grade::ALL.to_vec()), 0u32..4),
                1..12,
            ),
            pick in proptest::prelude::any::<proptest::sample::Index>(),
        ) {
            let checked = |points: &[(Grade, u32)]| {
                let mut score = Score::new(&[kind]);
                let points: Vec<CheckPoint> = points
                    .iter()
                    .map(|&(grade, weight)| CheckPoint { grade, timing: None, weight })
                    .collect();
                score.add_check_points(kind, &points);
                score
            };
            let score = checked(&points);
            proptest::prop_assert!(close(score.achievement(), score.achievement_left()));
            let same: Vec<(Grade, u32)> = points.iter().map(|&(_, weight)| (points[0].0, weight)).collect();
            let alike = checked(&same);
            let whole = scored(&[(kind, points[0].0)]);
            proptest::prop_assert_eq!(
                (alike.achievement(), alike.classic_achievement(), alike.dx_score()),
                (whole.achievement(), whole.classic_achievement(), whole.dx_score())
            );
            let index = pick.index(points.len());
            let mut improved = points.clone();
            improved[index].0 = Grade::CriticalPerfect;
            let higher = checked(&improved);
            proptest::prop_assert!(higher.achievement() >= score.achievement() - 1e-9);
            proptest::prop_assert!(higher.dx_score() >= score.dx_score());
        }
    }
}
