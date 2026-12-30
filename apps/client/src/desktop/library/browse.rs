//! Search results are rebuilt on input or catalog changes, never in the drawing loop.

use std::sync::Arc;

use urg_gameplay::history::{History, Playfield};
use urg_library::local::Entry;
use urg_library::{Hit, Query, Sort, TextIndex, search_iter};

use crate::editor::{Change, Edit, Editor};
use crate::model::cycle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Search,
    Reset,
    Filter,
    Order,
    Pick(usize, usize),
    Clear,
    Cancel,
    Confirm,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Favorites,
    Recent,
    Official,
    Ring,
    Lines,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Latest,
    Title,
    Artist,
    Level,
    Length,
    Bpm,
}

pub const FILTERS: &[Filter] = &[
    Filter::All,
    Filter::Favorites,
    Filter::Recent,
    Filter::Official,
    Filter::Ring,
    Filter::Lines,
];
pub const ORDERS: &[Order] = &[
    Order::Latest,
    Order::Title,
    Order::Artist,
    Order::Level,
    Order::Length,
    Order::Bpm,
];
const MAX_QUERY: usize = 128;

#[derive(Default)]
pub struct Browser {
    // The UI shares this immutable result until the next search or library edit.
    pub hits: Arc<[Hit]>,
    // Apply non-text filters and ordering once, then narrow this snapshot on each edit.
    ordered: Arc<[Hit]>,
    text_index: Option<TextIndex>,
    pub scroll: f32,
    pub filter: Filter,
    pub order: Order,
    pub text: String,
    pub editor: Editor,
    pub editing: bool,
    pub confirming: bool,
}

impl Browser {
    pub fn refresh(&mut self, entries: &[Entry]) {
        self.text_index = None;
        self.reorder(entries);
    }

    fn reorder(&mut self, entries: &[Entry]) {
        let query = Query {
            favorites_only: self.filter == Filter::Favorites,
            playfields: match self.filter {
                Filter::Ring => vec![Playfield::Ring],
                Filter::Lines => vec![Playfield::Lines],
                _ => vec![],
            },
            sort: match self.order {
                Order::Title | Order::Latest => Sort::Title,
                Order::Artist => Sort::Artist,
                Order::Level => Sort::Level,
                Order::Length => Sort::Length,
                Order::Bpm => Sort::Bpm,
            },
            ..Query::default()
        };
        let mut hits = search_iter(entries.iter().map(|entry| &entry.card), &History::new(), &query);
        hits.retain(|hit| match self.filter {
            Filter::Recent => entries[hit.card].last_opened.is_some(),
            Filter::Official => entries[hit.card].card.source == "official",
            _ => true,
        });
        if self.order == Order::Latest {
            hits.sort_by_key(|hit| std::cmp::Reverse(entries[hit.card].last_opened));
        }
        self.ordered = hits.into();
        self.narrow(entries);
    }

    fn narrow(&mut self, entries: &[Entry]) {
        self.hits = if self.ordered.is_empty() || self.text.trim().is_empty() {
            Arc::clone(&self.ordered)
        } else {
            let index = self
                .text_index
                .get_or_insert_with(|| TextIndex::new(entries.iter().map(|entry| &entry.card)));
            index.filter(&self.ordered, &self.text).into()
        };
    }

    pub fn blur(&mut self) {
        self.editing = false;
        self.editor = Editor::default();
        self.confirming = false;
    }

    /// Apply `command`. `picked` is the choice a drop-down list picked for the filter or the order, which
    /// otherwise steps to the next one (D794).
    pub fn control(&mut self, command: Command, reverse: bool, picked: Option<usize>, entries: &[Entry]) {
        self.blur();
        match command {
            Command::Filter => {
                let index = picked
                    .filter(|&index| index < FILTERS.len())
                    .unwrap_or_else(|| cycle(self.filter as usize, FILTERS.len(), reverse));
                self.filter = FILTERS[index];
            }
            Command::Order => {
                let index = picked
                    .filter(|&index| index < ORDERS.len())
                    .unwrap_or_else(|| cycle(self.order as usize, ORDERS.len(), reverse));
                self.order = ORDERS[index];
            }
            Command::Reset => {
                self.filter = Filter::default();
                self.order = Order::default();
                self.text.clear();
            }
            Command::Search => {
                self.editing = true;
                self.editor = Editor::at_end(&self.text);
                return;
            }
            Command::Clear => {
                self.confirming = true;
                return;
            }
            Command::Cancel | Command::Confirm | Command::Pick(..) => return,
        }
        self.scroll = 0.0;
        self.reorder(entries);
    }

    pub fn edit(&mut self, edit: Edit<'_>, entries: &[Entry]) -> Change {
        let change = self.editor.edit(&mut self.text, edit, MAX_QUERY, false);
        if change == Change::Modified {
            self.scroll = 0.0;
            self.narrow(entries);
        }
        change
    }
}
