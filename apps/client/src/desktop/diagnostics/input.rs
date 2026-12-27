//! A compact text editor for search, UTC bounds and report fields. Keep UTF-8 byte
//! offsets on grapheme boundaries even when an IME commits several code points at once.

use time::Date;
use unicode_segmentation::UnicodeSegmentation;
use urg_client::diagnostics::{Draft, Filter, MAX_TEXT};

use crate::editor::{Change, Edit, Editor};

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
pub struct Fields {
    search: String,
    from: String,
    until: String,
    pub draft: Draft,
    pub active: Option<Field>,
    pub editor: Editor,
}

impl Fields {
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
        self.active = Some(field);
        self.editor = Editor::at_end(self.value(field));
    }

    pub fn blur(&mut self) {
        self.active = None;
        self.editor = Editor::default();
    }

    /// Keep the caret visible without rendering the entire report in the input box.
    pub fn display(&self, field: Field, budget: usize) -> String {
        let text = self.value(field);
        if self.active == Some(field) {
            return self.editor.display(text, budget).replace('\n', "⏎");
        }
        let mut chars = text.graphemes(true);
        let mut clipped: String = chars.by_ref().take(budget).collect();
        if chars.next().is_some() {
            clipped.push('…');
        }
        clipped.replace('\n', "⏎")
    }

    pub fn edit(&mut self, edit: Edit<'_>) -> Change {
        let Some(field) = self.active else {
            return Change::Unchanged;
        };
        let buffer = match field {
            Field::Search => &mut self.search,
            Field::From => &mut self.from,
            Field::Until => &mut self.until,
            Field::Description => &mut self.draft.description,
            Field::Steps => &mut self.draft.steps,
        };
        self.editor.edit(buffer, edit, field.limit(), field.multiline())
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
