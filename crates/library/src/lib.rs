//! The song library of Universal Rhythm Game: song cards and the search, filters, sorting and random pick of
//! VISION's song selection.
//!
//! The library is kept by song package, as VISION says: a [`Card`] is one package with the levels in it, so the same
//! song in a Simai package and in two Phira packages is three cards. A [`Query`] combines a text search with
//! filters on the card and on its levels, and sorts what it finds. Progress filters and sorts, such as charts with
//! no full combo yet or the best score, read the play history kept by `urg_gameplay::history`. A query is plain
//! data with serde, so a host saves a filter preset as the query's JSON.
//!
//! ```
//! use urg_gameplay::history::{History, Playfield, Record, System};
//! use urg_library::{Card, Goal, Level, Query, search};
//!
//! let level = |hash: &str, name: &str, constant| Level {
//!     hash: hash.to_owned(),
//!     name: name.to_owned(),
//!     level: String::new(),
//!     constant: Some(constant),
//!     color: None,
//!     designer: "Mira".to_owned(),
//!     playfields: vec![Playfield::Ring],
//!     bpm_min: 150.0,
//!     bpm_max: 150.0,
//!     length: 120.0,
//! };
//! let card = Card {
//!     id: "pack-1".to_owned(),
//!     title: "Starlight".to_owned(),
//!     levels: vec![level("a", "Expert", 12.5), level("b", "Master", 13.8)],
//!     ..Card::default()
//! };
//! let mut history = History::new();
//! history.add(Record {
//!     played_at: 1_000,
//!     chart: "b".to_owned(),
//!     playfield: Playfield::Ring,
//!     system: System::Achievement,
//!     score: 99.1,
//!     full_combo: true,
//!     all_perfect: false,
//!     cleared: true,
//!     mods: Vec::new(),
//!     source: None,
//! });
//! // Levels of 13 and over with no all perfect yet.
//! let query = Query { constant_min: Some(13.0), goal: Some(Goal::NoAllPerfect), ..Query::default() };
//! let hits = search(&[card], &history, &query);
//! assert_eq!(hits.len(), 1);
//! assert_eq!(hits[0].levels, [1]);
//! ```
//!
//! [`browse`] lays the results out in the four library views, in pages or a virtual list, and finds the place to
//! come back to, and [`select`] keeps the cards selected for a batch action. [`imports`] decides what to ask when an
//! imported package is already in the library, and remembers the answers given for a whole batch. [`identity`]
//! says which scores two charts share and remembers which chart a changed conversion came from. [`migration`] holds
//! the rules shared by every player URG migrates from: what comes over, how items find their charts and how they
//! merge.

pub mod browse;
pub mod identity;
pub mod imports;
pub mod local;
pub mod migration;
pub mod select;

use std::cmp::Ordering;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use urg_gameplay::history::{History, Playfield, Record, System};
use urg_urc::{Chart, Document};

/// One song package in the library, with every level in it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    /// The host's ID for the package, such as the path or the key it was saved under.
    pub id: String,
    /// The song title.
    pub title: String,
    /// The song artist.
    pub artist: String,
    /// Where the package came from, such as a folder, a website or a server, as the host names it.
    pub source: String,
    /// The format the package was read from, such as `simai` or `rpe`.
    pub format: String,
    /// The folder the card is filed under, if any.
    pub folder: Option<String>,
    /// The player's tags and the song lists the card is in.
    pub tags: Vec<String>,
    /// Whether the player marked the card as a favorite.
    pub favorite: bool,
    /// When the card was added, in milliseconds since the Unix epoch.
    pub added_at: i64,
    /// The levels in the package, in package order.
    pub levels: Vec<Level>,
}

/// One level of a song package.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Level {
    /// The content hash of the chart (`urg_urc::Chart::content_hash`), which the play history is kept under.
    pub hash: String,
    /// The level's name, such as `Master`.
    pub name: String,
    /// The level as the chart gives it, such as `13+`.
    pub level: String,
    /// The level as a number, such as 13.8, for a range filter and the level sort. `None` when the package gives
    /// no number; a level without one fails a range filter.
    pub constant: Option<f64>,
    /// The color the chart is shown in, as red, green and blue, when it gives one (D274).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    /// The chart designer.
    pub designer: String,
    /// The playfields the chart was written for. Any chart can be played on either playfield through conversion;
    /// the playfield filter goes by these.
    pub playfields: Vec<Playfield>,
    /// The lowest BPM.
    pub bpm_min: f64,
    /// The highest BPM.
    pub bpm_max: f64,
    /// The time from beat 0 to the end of the last note, in seconds.
    pub length: f64,
}

impl Level {
    /// The level of `chart`, with the chart's own constant and color (D274), or else the constant read from its level
    /// when the level is a plain number such as `13.7`.
    pub fn of(chart: &Chart) -> Self {
        let tempo = chart.timing.tempo.changes();
        let bpms = || tempo.iter().map(|change| change.bpm.to_f64());
        let info = urg_urc::summary::chart_info(chart);
        let mut playfields = Vec::new();
        if chart.ring.is_some() {
            playfields.push(Playfield::Ring);
        }
        if chart.lines.is_some() {
            playfields.push(Playfield::Lines);
        }
        Self {
            hash: info.content_hash,
            name: chart.name.clone(),
            level: chart.level.clone(),
            constant: chart
                .constant
                .map(|constant| constant.to_f64())
                .or_else(|| chart.level.trim().parse::<f64>().ok())
                .filter(|constant| constant.is_finite()),
            color: chart.color,
            designer: chart.designer.clone(),
            playfields,
            bpm_min: bpms().fold(f64::INFINITY, f64::min),
            bpm_max: bpms().fold(0.0, f64::max),
            length: info.length_seconds,
        }
    }
}

impl Card {
    /// The card of a document read from `format`, with every chart as a level. The host fills in the source,
    /// folder, tags and favorite.
    pub fn of(id: &str, document: &Document, format: &str, added_at: i64) -> Self {
        let Ok(card) = Self::try_of(id, document, format, added_at, || Ok::<_, std::convert::Infallible>(()));
        card
    }

    fn try_of<E>(
        id: &str,
        document: &Document,
        format: &str,
        added_at: i64,
        mut check: impl FnMut() -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut levels = Vec::with_capacity(document.charts.len());
        for chart in &document.charts {
            check()?;
            levels.push(Level::of(chart));
        }
        Ok(Self {
            id: id.to_owned(),
            title: document.metadata.title.clone(),
            artist: document.metadata.artist.clone(),
            format: format.to_owned(),
            added_at,
            levels,
            ..Self::default()
        })
    }
}

/// A play progress to filter by: levels that have not reached it yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Goal {
    /// Never played.
    Unplayed,
    /// Never cleared.
    Uncleared,
    /// No full combo yet.
    NoFullCombo,
    /// No all perfect yet.
    NoAllPerfect,
}

/// What a query sorts by. Sorts by something that is a level's go by the matching level that ranks first, and
/// cards that have none of it, such as a card never played under [`Sort::LastPlayed`] or one with no artist under
/// [`Sort::Artist`] (or no title under [`Sort::Title`]), come last either way. Names sort without the spaces around
/// them, and as searches match them: in any case, full-width letters as ASCII ones and katakana, half-width
/// ones too, as hiragana.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// The song title.
    #[default]
    Title,
    /// The song artist.
    Artist,
    /// The chart designer.
    Designer,
    /// The level constant.
    Level,
    /// The highest BPM.
    Bpm,
    /// The length.
    Length,
    /// When the card was added.
    Added,
    /// The last run.
    LastPlayed,
    /// The number of runs.
    Plays,
    /// The personal best in the query's scoring system.
    Best,
    /// The order of [`Query::cards`], as a playlist keeps it. Without that list, every card ties and sorts by
    /// title.
    Listed,
}

/// A search with filters and a sort, saved as a preset by saving its JSON. Every field left at its default
/// filters nothing.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Query {
    /// Words that must each appear in the title, artist, source, a tag or a level's name or designer. Letters
    /// match whatever their case, and full-width letters and digits match their ASCII forms.
    pub text: String,
    /// Only cards from one of these sources.
    pub sources: Vec<String>,
    /// Only cards read from one of these formats.
    pub formats: Vec<String>,
    /// Only cards in this folder.
    pub folder: Option<String>,
    /// Only cards with every one of these tags.
    pub tags: Vec<String>,
    /// Only favorite cards.
    pub favorites_only: bool,
    /// Only the cards with these IDs, such as the cards of a playlist; [`Sort::Listed`] keeps this order. `None`
    /// filters nothing, and an empty list finds nothing.
    pub cards: Option<Vec<String>>,
    /// Only levels written for one of these playfields. With one playfield, progress also counts only runs on it.
    pub playfields: Vec<Playfield>,
    /// Only levels at or over this constant.
    pub constant_min: Option<f64>,
    /// Only levels at or under this constant.
    pub constant_max: Option<f64>,
    /// Only levels that have not reached this progress yet.
    pub goal: Option<Goal>,
    /// The scoring system that progress and the best score are read in.
    pub system: Option<System>,
    /// What to sort by.
    pub sort: Sort,
    /// Whether to sort from the highest value down.
    pub descending: bool,
}

/// A level's play progress, worked out from the play history.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Progress {
    /// Every run, whatever its mods.
    pub plays: usize,
    /// The personal best: the highest score of a run that counts toward it.
    pub best: Option<f64>,
    /// Whether a run that counts toward the best was a clear.
    pub cleared: bool,
    /// Whether a run that counts toward the best was a full combo.
    pub full_combo: bool,
    /// Whether a run that counts toward the best was an all perfect.
    pub all_perfect: bool,
    /// When the last run ended, in milliseconds since the Unix epoch.
    pub last_played: Option<i64>,
}

impl Progress {
    /// The progress of `runs`, the runs of one chart, on `playfield` or on either, in `system`. Runs in another
    /// scoring system count as plays and marks but not toward the best, since their scores are not comparable.
    pub fn of<'a>(runs: impl IntoIterator<Item = &'a Record>, playfield: Option<Playfield>, system: System) -> Self {
        let mut progress = Self::default();
        for run in runs {
            if playfield.is_some_and(|playfield| run.playfield != playfield) {
                continue;
            }
            progress.plays += 1;
            progress.last_played = progress.last_played.max(Some(run.played_at));
            if !run.counts_for_best() {
                continue;
            }
            progress.cleared |= run.cleared;
            progress.full_combo |= run.full_combo;
            progress.all_perfect |= run.all_perfect;
            if run.system == system && progress.best.is_none_or(|best| run.score > best) {
                progress.best = Some(run.score);
            }
        }
        progress
    }

    /// Whether the progress has not reached `goal` yet.
    pub fn lacks(&self, goal: Goal) -> bool {
        match goal {
            Goal::Unplayed => self.plays == 0,
            Goal::Uncleared => !self.cleared,
            Goal::NoFullCombo => !self.full_combo,
            Goal::NoAllPerfect => !self.all_perfect,
        }
    }
}

/// A card a query found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    /// The index of the card in the cards searched.
    pub card: usize,
    /// The indexes of the card's levels that passed the level filters, in package order.
    pub levels: Vec<usize>,
}

/// The cards in `cards` that `query` finds, in its order. A card is found when it passes the card filters and at
/// least one of its levels passes the level filters; [`Hit::levels`] lists those levels. Ties sort by title and
/// then keep library order.
pub fn search(cards: &[Card], history: &History, query: &Query) -> Vec<Hit> {
    search_iter(cards, history, query)
}

/// As [`search`], borrowing cards held in other records without copying their metadata.
/// [`Hit::card`] is the zero-based position in the input iterator, before any filtering or sorting.
pub fn search_iter<'a>(cards: impl IntoIterator<Item = &'a Card>, history: &History, query: &Query) -> Vec<Hit> {
    let mut runs: HashMap<&str, Vec<&Record>> = HashMap::new();
    for record in history.records() {
        runs.entry(record.chart.as_str()).or_default().push(record);
    }
    let playfield = match query.playfields.as_slice() {
        [only] => Some(*only),
        _ => None,
    };
    let system = query.system.unwrap_or(System::Achievement);
    let terms = words(&query.text);
    let mut found: Vec<(Hit, Key)> = Vec::new();
    for (index, card) in cards.into_iter().enumerate() {
        if !card_passes(card, query)
            || !terms
                .iter()
                .all(|word| fields(card).any(|field| fold(field).contains(word)))
        {
            continue;
        }
        let progress: Vec<Progress> = card
            .levels
            .iter()
            .map(|level| {
                let runs = runs.get(level.hash.as_str()).into_iter().flatten().copied();
                Progress::of(runs, playfield, system)
            })
            .collect();
        let levels: Vec<usize> = (0..card.levels.len())
            .filter(|&level| level_passes(&card.levels[level], &progress[level], query))
            .collect();
        if levels.is_empty() {
            continue;
        }
        let key = key(card, &levels, &progress, query);
        found.push((Hit { card: index, levels }, key));
    }
    found.sort_by(|(_, a), (_, b)| compare(a, b, query.descending));
    found.into_iter().map(|(hit, _)| hit).collect()
}

/// The level of `hit` to open when the player picks its card: `last`, the hash of the level they chose on this card
/// before, when it is still among the levels the query found, and otherwise the first of them. VISION has the
/// library remember the last choice instead of a global difficulty switch, so the host keeps `last` per card. An
/// index into `card.levels`, or `None` for a hit with no levels.
pub fn level_to_open(card: &Card, hit: &Hit, last: Option<&str>) -> Option<usize> {
    last.and_then(|hash| {
        hit.levels
            .iter()
            .copied()
            .find(|&level| card.levels.get(level).is_some_and(|level| level.hash == hash))
    })
    .or_else(|| hit.levels.first().copied())
}

/// Where the card with the ID `id` stands in `hits`, the result of searching `cards`, so that a host coming back
/// to the library can scroll to the card or open its page (the position divided by the page size). `None` when
/// the search no longer finds it.
pub fn position(cards: &[Card], hits: &[Hit], id: &str) -> Option<usize> {
    hits.iter()
        .position(|hit| cards.get(hit.card).is_some_and(|card| card.id == id))
}

/// One of `hits`, picked from `seed`: the same seed and hits give the same card on every platform. `None` when
/// there are no hits. Pass the hits of an empty query to pick from the whole library.
pub fn pick(hits: &[Hit], seed: u64) -> Option<&Hit> {
    let count = u64::try_from(hits.len()).ok().filter(|&count| count > 0)?;
    let index = usize::try_from(mix(seed) % count).ok()?;
    hits.get(index)
}

/// SplitMix64's finalizer, which spreads nearby seeds far apart.
fn mix(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn card_passes(card: &Card, query: &Query) -> bool {
    (query.sources.is_empty() || query.sources.contains(&card.source))
        && (query.formats.is_empty() || query.formats.contains(&card.format))
        && query
            .folder
            .as_ref()
            .is_none_or(|folder| card.folder.as_ref() == Some(folder))
        && query.tags.iter().all(|tag| card.tags.contains(tag))
        && (!query.favorites_only || card.favorite)
        && query.cards.as_ref().is_none_or(|ids| ids.contains(&card.id))
}

fn level_passes(level: &Level, progress: &Progress, query: &Query) -> bool {
    let in_range = |bound: Option<f64>, ok: fn(f64, f64) -> bool| {
        bound.is_none_or(|bound| level.constant.is_some_and(|constant| ok(constant, bound)))
    };
    (query.playfields.is_empty() || level.playfields.iter().any(|item| query.playfields.contains(item)))
        && in_range(query.constant_min, |constant, min| constant >= min)
        && in_range(query.constant_max, |constant, max| constant <= max)
        && query.goal.is_none_or(|goal| progress.lacks(goal))
}

fn fields(card: &Card) -> impl Iterator<Item = &str> {
    [card.title.as_str(), &card.artist, &card.source]
        .into_iter()
        .chain(card.tags.iter().map(String::as_str))
        .chain(
            card.levels
                .iter()
                .flat_map(|level| [level.name.as_str(), level.designer.as_str()]),
        )
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(fold).collect()
}

/// Folded text for repeated queries over one immutable snapshot of a song library.
///
/// Search once with an empty [`Query::text`] to apply the other filters and sort order, then
/// [`filter`](Self::filter) that result on each keystroke. Rebuild this index whenever a searchable
/// field or the order of the input cards changes. It holds only the folded search fields.
#[derive(Debug)]
pub struct TextIndex {
    rows: Vec<String>,
}

impl TextIndex {
    /// Index each card in the same order as the input to [`search`] or [`search_iter`].
    pub fn new<'a>(cards: impl IntoIterator<Item = &'a Card>) -> Self {
        // No search term can include a space. A separator prevents a term from
        // matching across fields while still allowing different terms in each.
        let mut buffer = String::new();
        let rows = cards
            .into_iter()
            .map(|card| {
                buffer.clear();
                for field in fields(card) {
                    buffer.push_str(field);
                    buffer.push(' ');
                }
                fold(&buffer)
            })
            .collect();
        Self { rows }
    }

    /// Keep matches in their current order with their original level selections.
    /// Hits outside this snapshot are omitted.
    pub fn filter(&self, hits: &[Hit], text: &str) -> Vec<Hit> {
        let terms = words(text);
        hits.iter()
            .filter(|hit| {
                self.rows
                    .get(hit.card)
                    .is_some_and(|row| terms.iter().all(|term| row.contains(term)))
            })
            .cloned()
            .collect()
    }
}

/// Lowercases `text`, turns full-width ASCII letters, digits and signs and the ideographic space into their ASCII
/// forms, and katakana into hiragana (D361), so that a search matches either way of typing them. Half-width katakana
/// count as full-width ones, and a kana followed by a separate voicing mark (half-width, or combining as in file names
/// that macOS decomposes) counts as the one voiced kana (D370).
fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let mut folded = String::with_capacity(text.len());
    let mut last = None;
    for c in text.chars() {
        if c.is_ascii() {
            // A voicing mark after an ASCII character cannot belong to an earlier kana.
            last = None;
            folded.push(c.to_ascii_lowercase());
            continue;
        }
        let mark = match c {
            '\u{ff9e}' | '\u{3099}' => Some(Voicing::Voiced),
            '\u{ff9f}' | '\u{309a}' => Some(Voicing::SemiVoiced),
            _ => None,
        };
        if let Some(voiced) = mark.zip(last).and_then(|(mark, kana)| voice(kana, mark)) {
            folded.pop();
            folded.push(voiced);
            last = None;
            continue;
        }
        let c = width_folded(c);
        let c = match c {
            // Katakana ァ to ヶ sit 0x60 above hiragana ぁ to ゖ, letter for letter.
            '\u{30a1}'..='\u{30f6}' => char::from_u32(u32::from(c) - 0x60).unwrap_or(c),
            _ => c,
        };
        last = Some(c);
        folded.extend(c.to_lowercase());
    }
    folded
}

/// Which mark follows a kana: dakuten (as in が) or handakuten (as in ぱ).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Voicing {
    Voiced,
    SemiVoiced,
}

/// The hiragana `kana` with `mark`, if it takes that mark.
fn voice(kana: char, mark: Voicing) -> Option<char> {
    let code = u32::from(kana);
    let step = match (code, mark) {
        // か to ち and つ to と: each voiced kana follows its plain one.
        (0x304b..=0x3062, Voicing::Voiced) if (code - 0x304b).is_multiple_of(2) => 1,
        (0x3064..=0x3069, Voicing::Voiced) if (code - 0x3064).is_multiple_of(2) => 1,
        // は to ほ: each plain kana is followed by its voiced and its semi-voiced one.
        (0x306f..=0x307d, _) if (code - 0x306f).is_multiple_of(3) => match mark {
            Voicing::Voiced => 1,
            Voicing::SemiVoiced => 2,
        },
        // う with a dakuten is ゔ, which sits apart.
        (0x3046, Voicing::Voiced) => return Some('\u{3094}'),
        _ => return None,
    };
    char::from_u32(code + step)
}

/// Full-width ASCII and the ideographic space as ASCII, and half-width katakana and signs as full-width ones.
fn width_folded(c: char) -> char {
    /// Half-width ｦ to ﾝ in order, as full-width katakana.
    const HALF_WIDTH_KANA: [char; 56] = [
        'ヲ', 'ァ', 'ィ', 'ゥ', 'ェ', 'ォ', 'ャ', 'ュ', 'ョ', 'ッ', 'ー', 'ア', 'イ', 'ウ', 'エ', 'オ', 'カ', 'キ',
        'ク', 'ケ', 'コ', 'サ', 'シ', 'ス', 'セ', 'ソ', 'タ', 'チ', 'ツ', 'テ', 'ト', 'ナ', 'ニ', 'ヌ', 'ネ', 'ノ',
        'ハ', 'ヒ', 'フ', 'ヘ', 'ホ', 'マ', 'ミ', 'ム', 'メ', 'モ', 'ヤ', 'ユ', 'ヨ', 'ラ', 'リ', 'ル', 'レ', 'ロ',
        'ワ', 'ン',
    ];
    match c {
        '\u{3000}' => ' ',
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(u32::from(c) - 0xfee0).unwrap_or(c),
        '\u{ff61}' => '。',
        '\u{ff62}' => '「',
        '\u{ff63}' => '」',
        '\u{ff64}' => '、',
        '\u{ff65}' => '・',
        '\u{ff66}'..='\u{ff9d}' => HALF_WIDTH_KANA[(u32::from(c) - 0xff66) as usize],
        '\u{ff9e}' => '\u{309b}',
        '\u{ff9f}' => '\u{309c}',
        _ => c,
    }
}

/// What a card sorts by, with the library order to keep ties stable. `None` sorts last either way.
struct Key {
    value: Option<Value>,
    title: String,
}

enum Value {
    Text(String),
    Number(f64),
}

fn key(card: &Card, levels: &[usize], progress: &[Progress], query: &Query) -> Key {
    let numbers = |of: &dyn Fn(usize) -> Option<f64>| {
        let values = levels
            .iter()
            .filter_map(|&level| of(level))
            .filter(|value| !value.is_nan());
        let best = if query.descending {
            values.fold(None, |best: Option<f64>, value| {
                Some(best.map_or(value, |best| best.max(value)))
            })
        } else {
            values.fold(None, |best: Option<f64>, value| {
                Some(best.map_or(value, |best| best.min(value)))
            })
        };
        best.map(Value::Number)
    };
    let level = |index: usize| &card.levels[index];
    // Names sort without the spaces around them, which a player never sees (D353).
    let text = |text: &str| (!text.trim().is_empty()).then(|| Value::Text(fold(text.trim())));
    let value = match query.sort {
        // A card with no title or artist, or with no designer on its matching levels, has none of it and comes last
        // (D338).
        Sort::Title => text(&card.title),
        Sort::Artist => text(&card.artist),
        Sort::Designer => {
            let mut names: Vec<String> = levels
                .iter()
                .map(|&index| &level(index).designer)
                .filter(|designer| !designer.trim().is_empty())
                .map(|designer| fold(designer.trim()))
                .collect();
            names.sort();
            let name = if query.descending {
                names.pop()
            } else {
                names.into_iter().next()
            };
            name.map(Value::Text)
        }
        Sort::Level => numbers(&|index| level(index).constant),
        Sort::Bpm => numbers(&|index| Some(level(index).bpm_max)),
        Sort::Length => numbers(&|index| Some(level(index).length)),
        Sort::Added => Some(Value::Number(card.added_at as f64)),
        Sort::LastPlayed => numbers(&|index| progress[index].last_played.map(|at| at as f64)),
        Sort::Plays => Some(Value::Number(
            levels.iter().map(|&index| progress[index].plays as f64).sum(),
        )),
        Sort::Best => numbers(&|index| progress[index].best),
        Sort::Listed => query
            .cards
            .as_ref()
            .and_then(|ids| ids.iter().position(|id| *id == card.id))
            .map(|position| Value::Number(position as f64)),
    };
    Key {
        value,
        title: fold(card.title.trim()),
    }
}

fn compare(a: &Key, b: &Key, descending: bool) -> Ordering {
    let value = match (&a.value, &b.value) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => return Ordering::Greater,
        (Some(_), None) => return Ordering::Less,
        (Some(Value::Text(a)), Some(Value::Text(b))) => a.cmp(b),
        (Some(Value::Number(a)), Some(Value::Number(b))) => a.total_cmp(b),
        (Some(Value::Text(_)), Some(Value::Number(_))) => Ordering::Less,
        (Some(Value::Number(_)), Some(Value::Text(_))) => Ordering::Greater,
    };
    let value = if descending { value.reverse() } else { value };
    // Ties go by title, with untitled cards after the rest (D338).
    let untitled = |key: &Key| key.title.trim().is_empty();
    value.then_with(|| (untitled(a), &a.title).cmp(&(untitled(b), &b.title)))
}

#[cfg(test)]
mod tests;
