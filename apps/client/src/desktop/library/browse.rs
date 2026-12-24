//! Search results are rebuilt on input or catalog changes, never in the drawing loop.

use urg_gameplay::history::{History, Playfield};
use urg_library::local::Entry;
use urg_library::{Hit, Query, Sort, search};

use crate::model::cycle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Search,
    Reset,
    Filter,
    Order,
    Pick(usize, usize),
    Clear,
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

const FILTERS: &[Filter] = &[
    Filter::All,
    Filter::Favorites,
    Filter::Recent,
    Filter::Official,
    Filter::Ring,
    Filter::Lines,
];
const ORDERS: &[Order] = &[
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
    pub hits: Vec<Hit>,
    pub scroll: f32,
    pub filter: Filter,
    pub order: Order,
    pub text: String,
    pub composing: String,
    pub editing: bool,
    pub confirming: bool,
}

impl Browser {
    pub fn refresh(&mut self, entries: &[Entry]) {
        let query = Query {
            text: self.text.clone(),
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
        let cards: Vec<_> = entries.iter().map(|entry| entry.card.clone()).collect();
        self.hits = search(&cards, &History::new(), &query);
        self.hits.retain(|hit| match self.filter {
            Filter::Recent => entries[hit.card].last_opened.is_some(),
            Filter::Official => entries[hit.card].card.source == "official",
            _ => true,
        });
        if self.order == Order::Latest {
            self.hits
                .sort_by_key(|hit| std::cmp::Reverse(entries[hit.card].last_opened));
        }
    }

    pub fn blur(&mut self) {
        self.editing = false;
        self.composing.clear();
        self.confirming = false;
    }

    pub fn control(&mut self, command: Command, reverse: bool, entries: &[Entry]) {
        self.blur();
        match command {
            Command::Filter => {
                self.filter = FILTERS[cycle(self.filter as usize, FILTERS.len(), reverse)];
            }
            Command::Order => {
                self.order = ORDERS[cycle(self.order as usize, ORDERS.len(), reverse)];
            }
            Command::Reset => *self = Self::default(),
            Command::Search => {
                self.editing = true;
                return;
            }
            Command::Clear => {
                self.confirming = true;
                return;
            }
            Command::Confirm | Command::Pick(..) => return,
        }
        self.scroll = 0.0;
        self.refresh(entries);
    }

    pub fn preedit(&mut self, text: &str) {
        self.composing = text.chars().filter(|c| !c.is_control()).take(MAX_QUERY).collect();
    }

    pub fn type_text(&mut self, text: Option<&str>, entries: &[Entry]) {
        self.composing.clear();
        if let Some(text) = text {
            let room = MAX_QUERY.saturating_sub(self.text.chars().count());
            self.text.extend(text.chars().filter(|c| !c.is_control()).take(room));
        } else {
            self.text.pop();
        }
        self.scroll = 0.0;
        self.refresh(entries);
    }
}
