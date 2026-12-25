//! A compact text editor for search, UTC bounds and report fields. Keep UTF-8 byte
//! offsets on character boundaries even when an IME commits several code points at once.

use time::Date;
use urg_client::diagnostics::{Draft, Filter, MAX_TEXT};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Search,
    From,
    Until,
    Description,
    Steps,
}

impl Field {
    pub fn limit(self) -> usize {
        match self {
            Self::Search => 256,
            Self::From | Self::Until => 20,
            Self::Description | Self::Steps => MAX_TEXT,
        }
    }

    pub fn multiline(self) -> bool {
        matches!(self, Self::Description | Self::Steps)
    }
}

#[derive(Default)]
pub struct Editor {
    pub field: Option<Field>,
    pub composing: String,
    pub selected: bool,
    cursor: usize,
}

#[derive(Default)]
pub struct Fields {
    search: String,
    from: String,
    until: String,
    pub draft: Draft,
    pub editor: Editor,
}

impl Fields {
    fn buffer(&mut self, field: Field) -> &mut String {
        match field {
            Field::Search => &mut self.search,
            Field::From => &mut self.from,
            Field::Until => &mut self.until,
            Field::Description => &mut self.draft.description,
            Field::Steps => &mut self.draft.steps,
        }
    }

    pub fn value(&self, field: Field) -> &str {
        match field {
            Field::Search => &self.search,
            Field::From => &self.from,
            Field::Until => &self.until,
            Field::Description => &self.draft.description,
            Field::Steps => &self.draft.steps,
        }
    }

    pub fn begin(&mut self, field: Field) {
        self.editor = Editor {
            field: Some(field),
            cursor: self.value(field).len(),
            ..Editor::default()
        };
    }

    pub fn blur(&mut self) {
        self.editor = Editor::default();
    }

    /// Keep the caret visible without rendering the entire report in the input box.
    pub fn display(&self, field: Field, budget: usize) -> String {
        let text = self.value(field);
        let mut visible = String::new();
        if self.editor.field == Some(field) {
            let (left, right) = text.split_at(self.editor.cursor);
            let start = left.char_indices().rev().nth(budget / 2).map_or(0, |(i, _)| i);
            if start > 0 {
                visible.push('…');
            }
            visible.push_str(&left[start..]);
            visible.push_str(&self.editor.composing);
            visible.push('│');
            visible.push_str(right);
        } else {
            visible.push_str(text);
        }
        let mut chars = visible.chars();
        let mut clipped: String = chars.by_ref().take(budget).collect();
        if chars.next().is_some() {
            clipped.push('…');
        }
        clipped.replace('\n', "⏎")
    }

    /// Reject a paste that does not fit as a whole. Do not silently truncate an error description.
    pub fn insert(&mut self, input: &str) -> bool {
        let Some(field) = self.editor.field else { return false };
        let remaining = field.limit().saturating_sub(if self.editor.selected {
            0
        } else {
            self.value(field).chars().count()
        });
        let text: String = input
            .chars()
            .filter(|&c| !c.is_control() || (c == '\n' && field.multiline()))
            .take(remaining + 1)
            .collect();
        if text.chars().count() > remaining {
            return false;
        }
        if text.is_empty() {
            return true;
        }
        let cursor = if self.editor.selected {
            self.buffer(field).clear();
            0
        } else {
            self.editor.cursor
        };
        self.buffer(field).insert_str(cursor, &text);
        self.editor.cursor = cursor + text.len();
        self.editor.selected = false;
        self.editor.composing.clear();
        true
    }

    pub fn shift(&mut self, right: bool, end: bool, delete: bool) {
        let Some(field) = self.editor.field else { return };
        let at = self.editor.cursor;
        let text = self.value(field);
        let all = self.editor.selected;
        let next = match (right, all || end) {
            (true, true) => text.len(),
            (false, true) => 0,
            (true, false) => text[at..].chars().next().map_or(at, |c| at + c.len_utf8()),
            (false, false) => text[..at].char_indices().next_back().map_or(0, |(pos, _)| pos),
        };
        self.editor.selected = false;
        self.editor.cursor = if delete && all {
            self.buffer(field).clear();
            0
        } else if delete {
            self.buffer(field).replace_range(at.min(next)..at.max(next), "");
            at.min(next)
        } else {
            next
        };
    }

    pub fn reset(&mut self) {
        self.blur();
        self.search.clear();
        self.from.clear();
        self.until.clear();
    }

    pub fn filter(&self) -> Option<Filter> {
        let mut filter = Filter {
            text: (!self.search.is_empty()).then(|| self.search.clone()),
            ..Filter::default()
        };
        if !self.from.is_empty() {
            filter.from = Some(parse(&self.from)?);
        }
        if !self.until.is_empty() {
            filter.to = Some(parse(&self.until)?);
        }
        if let (Some(start), Some(end)) = (filter.from, filter.to)
            && start >= end
        {
            return None;
        }
        Some(filter)
    }
}

fn parse(input: &str) -> Option<i64> {
    let input = input.trim().strip_suffix('Z').unwrap_or(input.trim());
    if !input.is_ascii() || !matches!(input.len(), 10 | 16 | 19) {
        return None;
    }
    let digits = |a, b| input.get(a..b).filter(|s| s.bytes().all(|b| b.is_ascii_digit()));
    let number = |a, b| digits(a, b)?.parse::<u8>().ok();
    if &input[4..5] != "-" || &input[7..8] != "-" {
        return None;
    }
    let date = Date::from_calendar_date(
        digits(0, 4)?.parse().ok()?,
        number(5, 7)?.try_into().ok()?,
        number(8, 10)?,
    )
    .ok()?;
    let time = if input.len() == 10 {
        date.midnight()
    } else {
        if !matches!(&input[10..11], " " | "T") || &input[13..14] != ":" {
            return None;
        }
        let sec = if input.len() == 19 {
            if &input[16..17] != ":" {
                return None;
            }
            number(17, 19)?
        } else {
            0
        };
        date.with_hms(number(11, 13)?, number(14, 16)?, sec).ok()?
    };
    Some(time.assume_utc().unix_timestamp() * 1000)
}
