//! Timed lyrics (D211), for VISION's karaoke-style lyrics that light up word by word with the song.
//!
//! [`parse_lrc`] reads LRC: lines that start with one or more `[mm:ss.xx]` times, word times written `<mm:ss.xx>`
//! inside a line (the "enhanced" form some players write), and the `ti`, `ar`, `al`, `by` and `offset` tags. A line
//! with several times is repeated at each, and `offset` moves every time earlier by its milliseconds, as LRC
//! players do. [`Lyrics::at`] says which line is sung at a moment and how many of its characters are lit; a line
//! without word times lights up evenly until the next line starts. Lines that start at the same time, such as a
//! translation under each line, are shown together and the first in the file is sung.
//!
//! ```
//! use urg_ui::lyrics::parse_lrc;
//!
//! let (lyrics, problems) = parse_lrc("[ar:Someone]\n[00:01.00]<00:01.00>Hel<00:01.50>lo <00:02.00>world<00:03.00>\n");
//! assert!(problems.is_empty());
//! let now = lyrics.at(1.75).expect("a line is sung");
//! assert_eq!(now.line, 0);
//! assert!((now.lit - 4.5).abs() < 1e-9); // "Hel" and half of "lo ".
//! ```

use serde::{Deserialize, Serialize};

/// The most lines read; the rest are left out with a problem.
pub const MAX_LINES: usize = 10_000;

/// How long the last line lights up when nothing says when it ends, in seconds.
pub const LAST_LINE_SECONDS: f64 = 5.0;

/// A part of a line with the time it starts being sung.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    /// When it starts, in song seconds.
    pub start: f64,
    /// The text, spaces included.
    pub text: String,
}

/// One line of lyrics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// When it starts, in song seconds.
    pub start: f64,
    /// When the last word ends, if the line says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
    /// Its words, in order; one word for a line without word times.
    pub words: Vec<Word>,
}

impl Line {
    /// The text of the whole line.
    pub fn text(&self) -> String {
        self.words.iter().map(|word| word.text.as_str()).collect()
    }
}

/// The lyrics of a song.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Lyrics {
    /// The song title, from `ti`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// The artist, from `ar`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub artist: String,
    /// The album, from `al`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub album: String,
    /// Who made the lyrics file, from `by`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
    /// The lines, by start time.
    pub lines: Vec<Line>,
}

/// What is sung at a moment.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Now {
    /// The index of the line.
    pub line: usize,
    /// How many of its characters are lit, with a fraction for the one being sung.
    pub lit: f64,
    /// How many lines are shown together, from `line` on: more than one when the lines after it start at the same
    /// time, as a translation written under each line does (D360). Only `line` lights up.
    #[serde(default = "one_line")]
    pub shown: usize,
}

fn one_line() -> usize {
    1
}

/// Something in the lyrics that was left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Problem {
    /// A line that is neither a tag nor starts with a time.
    Line {
        /// The line number, from 1.
        number: usize,
    },
    /// A time or an offset that cannot be read.
    Time {
        /// The line number, from 1.
        number: usize,
    },
    /// Word times that go backwards, including a closing time before the last word.
    Order {
        /// The line number, from 1.
        number: usize,
    },
    /// Lines after the first [`MAX_LINES`].
    TooMany,
}

fn time(text: &str) -> Option<f64> {
    let (minutes, seconds) = text.split_once(':')?;
    let minutes: u32 = minutes.trim().parse().ok()?;
    let seconds: f64 = seconds.trim().replace(':', ".").parse().ok()?;
    (seconds.is_finite() && (0.0..60.0).contains(&seconds)).then(|| f64::from(minutes) * 60.0 + seconds)
}

/// Whether `text`, found between `<` and `>`, is meant as a word time: a digit and then a colon, as in `00:12.34`.
/// Anything else in angle brackets, such as `<3` or `<Intro>`, is words.
fn is_time_like(text: &str) -> bool {
    text.trim_start().starts_with(|c: char| c.is_ascii_digit()) && text.contains(':')
}

/// The words of `body`, a line's text after its times, with `<time>` word times; the time after the last word is
/// the line's end. `None` when a word time cannot be read.
fn words(body: &str, start: f64) -> Option<(Vec<Word>, Option<f64>)> {
    let mut words = Vec::new();
    let mut at = start;
    let mut rest = body;
    let mut pending = String::new();
    // Each `>` closes the `<` nearest before it, so that a lone `<` in the words does not swallow a word time.
    while let Some(close) = rest.find('>') {
        let open = rest[..close].rfind('<');
        let Some(open) = open.filter(|&open| is_time_like(&rest[open + 1..close])) else {
            // Text in angle brackets, or a lone `>`, stays as it is.
            pending.push_str(&rest[..=close]);
            rest = &rest[close + 1..];
            continue;
        };
        let stamp = time(&rest[open + 1..close])?;
        pending.push_str(&rest[..open]);
        if !pending.is_empty() {
            words.push(Word {
                start: at,
                text: std::mem::take(&mut pending),
            });
        }
        at = stamp;
        rest = &rest[close + 1..];
    }
    pending.push_str(rest);
    let trimmed_end = pending.trim_end_matches(['\r', '\n']);
    if trimmed_end.is_empty() {
        let end = (!words.is_empty()).then_some(at);
        return Some((words, end));
    }
    words.push(Word {
        start: at,
        text: trimmed_end.to_owned(),
    });
    Some((words, None))
}

/// Reads LRC lyrics, with what was left out. Never fails: lines it cannot read are listed as problems.
pub fn parse_lrc(text: &str) -> (Lyrics, Vec<Problem>) {
    let mut lyrics = Lyrics::default();
    let mut problems = Vec::new();
    let mut offset = 0.0;
    let mut timed: Vec<(usize, Line)> = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let number = index + 1;
        let mut rest = raw.trim_start_matches('\u{feff}').trim();
        if rest.is_empty() {
            continue;
        }
        let mut starts = Vec::new();
        let mut is_bad = false;
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(close) = stripped.find(']') else {
                break;
            };
            let tag = &stripped[..close];
            if let Some(start) = time(tag) {
                starts.push(start);
            } else if starts.is_empty() {
                if let Some((key, value)) = tag.split_once(':') {
                    let value = value.trim().to_owned();
                    match key.trim().to_ascii_lowercase().as_str() {
                        "ti" => lyrics.title = value,
                        "ar" => lyrics.artist = value,
                        "al" => lyrics.album = value,
                        "by" => lyrics.by = value,
                        "offset" => match value.parse::<f64>() {
                            Ok(milliseconds) if milliseconds.is_finite() => offset = milliseconds / 1000.0,
                            _ => problems.push(Problem::Time { number }),
                        },
                        _ if key.trim().chars().all(|c| c.is_ascii_digit()) => {
                            problems.push(Problem::Time { number });
                            is_bad = true;
                        }
                        _ => {}
                    }
                } else {
                    problems.push(Problem::Line { number });
                    is_bad = true;
                }
                rest = "";
                break;
            } else {
                break;
            }
            rest = &stripped[close + 1..];
        }
        if is_bad || (starts.is_empty() && !rest.is_empty()) {
            if !is_bad {
                problems.push(Problem::Line { number });
            }
            continue;
        }
        for start in starts {
            match words(rest, start) {
                Some((words, end)) => {
                    // The line's end is the time after its last word, so it is in order only after that word (D349).
                    if words.windows(2).any(|pair| pair[1].start < pair[0].start)
                        || words.first().is_some_and(|word| word.start < start)
                        || end.zip(words.last()).is_some_and(|(end, last)| end < last.start)
                    {
                        problems.push(Problem::Order { number });
                        continue;
                    }
                    timed.push((number, Line { start, end, words }));
                }
                None => {
                    problems.push(Problem::Time { number });
                    break;
                }
            }
        }
    }
    if timed.len() > MAX_LINES {
        timed.truncate(MAX_LINES);
        problems.push(Problem::TooMany);
    }
    timed.sort_by(|a, b| a.1.start.total_cmp(&b.1.start).then(a.0.cmp(&b.0)));
    lyrics.lines = timed
        .into_iter()
        .map(|(_, mut line)| {
            line.start -= offset;
            line.end = line.end.map(|end| end - offset);
            for word in &mut line.words {
                word.start -= offset;
            }
            line
        })
        .collect();
    (lyrics, problems)
}

impl Lyrics {
    /// The line sung at `seconds` and how much of it is lit: the last line that has started, until its end, or the
    /// next line's start, or [`LAST_LINE_SECONDS`] after it for the last line. `None` before the first line, after
    /// the last and in the gap after a line that says when it ends. Of lines that start at the same time, the first
    /// in the file is sung and the others are shown with it ([`Now::shown`]).
    pub fn at(&self, seconds: f64) -> Option<Now> {
        let last = self
            .lines
            .partition_point(|line| line.start <= seconds)
            .checked_sub(1)?;
        // Lines that start together are shown together, led by the first in the file (D360).
        let start = self.lines[last].start;
        let index = self.lines.partition_point(|line| line.start < start);
        let line = &self.lines[index];
        let next = self.lines.get(last + 1).map(|next| next.start);
        let end = line
            .end
            .or(next)
            .unwrap_or_else(|| line.words.last().map_or(line.start, |word| word.start) + LAST_LINE_SECONDS);
        if seconds >= end && line.end.is_some() {
            return None;
        }
        if next.is_none() && line.end.is_none() && seconds >= end {
            return None;
        }
        let mut lit = 0.0;
        for (position, word) in line.words.iter().enumerate() {
            let characters = word.text.chars().count() as f64;
            let word_end = line.words.get(position + 1).map_or(end, |next| next.start);
            if seconds >= word_end {
                lit += characters;
            } else if seconds > word.start && word_end > word.start {
                lit += characters * (seconds - word.start) / (word_end - word.start);
                break;
            } else {
                break;
            }
        }
        Some(Now {
            line: index,
            lit,
            shown: last + 1 - index,
        })
    }
}

#[cfg(test)]
mod tests;
