//! How the library lays out its cards and where the player returns to (D173), as VISION's library views and
//! browsing describe them.
//!
//! The library has four [`View`]s: a list of song cards, a grid of illustrations, a compact list and a table with
//! the [`Column`]s the player picks. Cards come either in pages or in one continuous scroll ([`Paging`]). The
//! continuous scroll is a virtual list: [`window`] says which cards are near enough to the visible part to draw,
//! so a library of tens of thousands of songs draws only a few dozen at a time.
//!
//! When the player opens a chart and comes back, the library puts back the search, the selected card and the
//! place they were browsing at. The host saves a [`Place`] when leaving, and [`restore`] gives the page and the
//! scroll offset to come back to: the saved place when the selected card is still there and visible, otherwise
//! the nearest place that shows it, and a place within range when the results got shorter.
//!
//! Sizes are in the host's layout units, such as CSS pixels; [`Metrics::for_view`] gives defaults.
//!
//! ```
//! use urg_library::browse::{Metrics, Place, Settings, View, Viewport, restore, window};
//!
//! let settings = Settings { view: View::Grid, ..Settings::default() };
//! let metrics = Metrics::for_view(View::Grid);
//! let viewport = Viewport { width: 800.0, height: 600.0, scroll: 0.0 };
//! // 4 illustrations fit in a row, so 1000 cards make 250 rows, and only the first five rows are drawn.
//! let shown = window(1000, &settings, &metrics, &viewport);
//! assert_eq!((shown.per_row, shown.first, shown.end), (4, 0, 20));
//!
//! // The player selected card 200 at the top, opened it and came back.
//! let place = Place { scroll: 50.0 * 256.0, ..Place::default() };
//! let back = restore(&place, Some(200), 1000, &settings, &metrics, &viewport);
//! assert_eq!((back.page, back.scroll), (0, 12_800.0));
//! ```

use std::ops::Range;

use serde::{Deserialize, Serialize};

/// How the cards are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    /// One song card a row, with the song details and its levels.
    #[default]
    List,
    /// Illustrations in a grid.
    Grid,
    /// Smaller pictures and spacing, to fit more cards on the screen.
    Compact,
    /// A table with the columns the player picks.
    Table,
}

/// Whether cards come in pages or in one continuous scroll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Paging {
    /// One continuous scroll, drawing only the cards near the visible part.
    #[default]
    Scroll,
    /// Pages of [`Settings::page_size`] cards.
    Pages,
}

/// A column of the table view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Column {
    /// The song title.
    Title,
    /// The song artist.
    Artist,
    /// The chart designers.
    Designer,
    /// The levels and their constants.
    Levels,
    /// The BPM range.
    Bpm,
    /// The length.
    Length,
    /// Where the package came from.
    Source,
    /// The format the package was read from.
    Format,
    /// When the card was added.
    Added,
    /// The last run.
    LastPlayed,
    /// The number of runs.
    Plays,
    /// The personal best.
    Best,
}

/// The table's columns until the player picks others.
pub const DEFAULT_COLUMNS: [Column; 6] = [
    Column::Title,
    Column::Artist,
    Column::Levels,
    Column::Bpm,
    Column::Length,
    Column::Best,
];

/// The page size until the player picks another.
pub const DEFAULT_PAGE_SIZE: usize = 50;
/// The smallest page size.
pub const MIN_PAGE_SIZE: usize = 10;
/// The largest page size.
pub const MAX_PAGE_SIZE: usize = 500;
/// How many rows beyond the visible part the virtual list draws on each side, so a quick scroll shows no gaps.
pub const OVERSCAN_ROWS: usize = 2;

/// The player's library view settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The view.
    pub view: View,
    /// Pages or a continuous scroll.
    pub paging: Paging,
    /// Cards a page, from [`MIN_PAGE_SIZE`] to [`MAX_PAGE_SIZE`].
    pub page_size: usize,
    /// The table's columns, in order.
    pub columns: Vec<Column>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            view: View::default(),
            paging: Paging::default(),
            page_size: DEFAULT_PAGE_SIZE,
            columns: DEFAULT_COLUMNS.to_vec(),
        }
    }
}

/// Something wrong with the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "problem")]
pub enum Problem {
    /// The page size is out of range.
    PageSize,
    /// The table has no columns.
    NoColumns,
    /// A column is in the table twice.
    DuplicateColumn {
        /// The column.
        column: Column,
    },
}

impl Settings {
    /// What is wrong with the settings, in order; empty when nothing is.
    pub fn check(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        if !(MIN_PAGE_SIZE..=MAX_PAGE_SIZE).contains(&self.page_size) {
            problems.push(Problem::PageSize);
        }
        if self.columns.is_empty() {
            problems.push(Problem::NoColumns);
        }
        for (index, column) in self.columns.iter().enumerate() {
            if self.columns[..index].contains(column) {
                problems.push(Problem::DuplicateColumn { column: *column });
            }
        }
        problems
    }

    /// The page size, brought into range.
    fn clamped_page_size(&self) -> usize {
        self.page_size.clamp(MIN_PAGE_SIZE, MAX_PAGE_SIZE)
    }
}

/// The size of a card in a view.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    /// The height of a row, including the gap below it.
    pub row_height: f64,
    /// In the grid, the width of a card, including the gap after it. Ignored by the other views, which have one
    /// card a row.
    pub cell_width: f64,
}

impl Metrics {
    /// The default sizes of `view`.
    pub fn for_view(view: View) -> Self {
        let (row_height, cell_width) = match view {
            View::List => (96.0, 0.0),
            View::Grid => (256.0, 200.0),
            View::Compact => (48.0, 0.0),
            View::Table => (36.0, 0.0),
        };
        Self { row_height, cell_width }
    }
}

/// The visible part of the library.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Viewport {
    /// Its width.
    pub width: f64,
    /// Its height.
    pub height: f64,
    /// How far it is scrolled from the top of the page or of the scroll.
    pub scroll: f64,
}

/// Which cards to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Shown {
    /// Cards a row.
    pub per_row: usize,
    /// The index of the first card to draw, among all the results.
    pub first: usize,
    /// The index after the last card to draw.
    pub end: usize,
}

/// What the host saves when the player leaves the library.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// The page, counted from 0, under [`Paging::Pages`].
    pub page: usize,
    /// The scroll offset, of the page under [`Paging::Pages`].
    pub scroll: f64,
}

/// Where to come back to.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Restored {
    /// The page, 0 under [`Paging::Scroll`].
    pub page: usize,
    /// The scroll offset.
    pub scroll: f64,
}

/// How many cards fit in a row of `width`: one in every view but the grid.
pub fn per_row(view: View, metrics: &Metrics, width: f64) -> usize {
    if view != View::Grid || metrics.cell_width <= 0.0 || !width.is_finite() {
        return 1;
    }
    // A width up to a whole number of cells fits that many; the cast saturates for very wide screens.
    ((width / metrics.cell_width).floor() as usize).max(1)
}

/// How many pages `count` cards make, at least one.
pub fn page_count(count: usize, settings: &Settings) -> usize {
    count.div_ceil(settings.clamped_page_size()).max(1)
}

/// The indices of the cards on `page`, empty past the last page.
pub fn page_cards(page: usize, count: usize, settings: &Settings) -> Range<usize> {
    let size = settings.clamped_page_size();
    let start = page.saturating_mul(size).min(count);
    start..start.saturating_add(size).min(count)
}

/// The cards to draw for `viewport` among `count` results: under [`Paging::Pages`], the scroll is within the
/// page that holds the viewport's first card, which the host passes as `count` cards of that page and adds the
/// page's start to.
pub fn window(count: usize, settings: &Settings, metrics: &Metrics, viewport: &Viewport) -> Shown {
    let per_row = per_row(settings.view, metrics, viewport.width);
    if count == 0 || metrics.row_height <= 0.0 {
        return Shown {
            per_row,
            first: 0,
            end: 0,
        };
    }
    let rows = count.div_ceil(per_row);
    let top = (viewport.scroll.max(0.0) / metrics.row_height).floor() as usize;
    let bottom = ((viewport.scroll.max(0.0) + viewport.height.max(0.0)) / metrics.row_height).ceil() as usize;
    let first_row = top.saturating_sub(OVERSCAN_ROWS).min(rows);
    let end_row = bottom.saturating_add(OVERSCAN_ROWS).min(rows);
    Shown {
        per_row,
        // A last row with fewer cards than fit ends at the last card, also when the scroll is past it (D354).
        first: (first_row * per_row).min(count),
        end: (end_row * per_row).min(count),
    }
}

/// Where to come back to after leaving at `place`, as the module describes. `selected` is the index of the selected
/// card among the `count` results now, as [`crate::position`] finds it, or `None` when there is none or the search
/// no longer finds it.
pub fn restore(
    place: &Place,
    selected: Option<usize>,
    count: usize,
    settings: &Settings,
    metrics: &Metrics,
    viewport: &Viewport,
) -> Restored {
    let width = viewport.width;
    let (page, cards) = match settings.paging {
        Paging::Scroll => (0, count),
        Paging::Pages => {
            let page = match selected {
                Some(index) => index / settings.clamped_page_size(),
                None => place.page.min(page_count(count, settings) - 1),
            };
            (page, page_cards(page, count, settings).len())
        }
    };
    let per_row = per_row(settings.view, metrics, width);
    let content = cards.div_ceil(per_row) as f64 * metrics.row_height;
    let max_scroll = (content - viewport.height).max(0.0);
    // Coming back to another page than the one left starts at its top, unless the selected card is further down.
    let saved = if settings.paging == Paging::Pages && page != place.page {
        0.0
    } else {
        place.scroll
    };
    let mut scroll = saved.clamp(0.0, max_scroll);
    if let Some(index) = selected {
        // Under a continuous scroll, the page is 0 and starts at the first card.
        let start = if settings.paging == Paging::Pages {
            page_cards(page, count, settings).start
        } else {
            0
        };
        let row = index.saturating_sub(start) / per_row;
        let top = row as f64 * metrics.row_height;
        let bottom = top + metrics.row_height;
        if top < scroll {
            scroll = top;
        } else if bottom > scroll + viewport.height {
            scroll = (bottom - viewport.height).max(0.0);
        }
        scroll = scroll.clamp(0.0, max_scroll);
    }
    Restored { page, scroll }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn viewport(scroll: f64) -> Viewport {
        Viewport {
            width: 800.0,
            height: 600.0,
            scroll,
        }
    }

    #[test]
    fn the_virtual_list_draws_rows_near_the_viewport() {
        let settings = Settings::default();
        let metrics = Metrics::for_view(View::List);
        let shown = window(10_000, &settings, &metrics, &viewport(96.0 * 100.0));
        // Rows 100 to 106 are visible: 600 / 96 is 6.25, and two rows more on each side.
        assert_eq!((shown.first, shown.end), (98, 109));
        let end = window(10, &settings, &metrics, &viewport(10_000.0));
        assert_eq!((end.first, end.end), (10, 10));
        assert_eq!(window(0, &settings, &metrics, &viewport(0.0)).end, 0);
    }

    #[test]
    fn a_grid_scrolled_past_a_short_last_row_draws_nothing() {
        let settings = Settings {
            view: View::Grid,
            ..Settings::default()
        };
        let metrics = Metrics::for_view(View::Grid);
        // Four cards fit a row, and the one row holds only three.
        let shown = window(3, &settings, &metrics, &viewport(10_000.0));
        assert_eq!((shown.per_row, shown.first, shown.end), (4, 3, 3));
    }

    #[test]
    fn grids_fill_rows() {
        let metrics = Metrics::for_view(View::Grid);
        assert_eq!(per_row(View::Grid, &metrics, 799.0), 3);
        assert_eq!(per_row(View::Grid, &metrics, 100.0), 1);
        assert_eq!(per_row(View::Table, &metrics, 2000.0), 1);
        let settings = Settings {
            view: View::Grid,
            ..Settings::default()
        };
        let shown = window(10, &settings, &metrics, &viewport(0.0));
        assert_eq!((shown.per_row, shown.first, shown.end), (4, 0, 10));
    }

    #[test]
    fn pages_split_the_results() {
        let settings = Settings::default();
        assert_eq!(page_count(0, &settings), 1);
        assert_eq!(page_count(101, &settings), 3);
        assert_eq!(page_cards(2, 101, &settings), 100..101);
        assert_eq!(page_cards(9, 101, &settings), 101..101);
    }

    #[test]
    fn coming_back_shows_the_selected_card() {
        let settings = Settings::default();
        let metrics = Metrics::for_view(View::List);
        let place = Place { page: 0, scroll: 960.0 };
        // Still on screen: the scroll stays.
        assert_eq!(
            restore(&place, Some(12), 100, &settings, &metrics, &viewport(0.0)).scroll,
            960.0
        );
        // Moved up by a new sort: scroll up to it.
        assert_eq!(
            restore(&place, Some(3), 100, &settings, &metrics, &viewport(0.0)).scroll,
            288.0
        );
        // Moved down: scroll until its bottom shows.
        assert_eq!(
            restore(&place, Some(30), 100, &settings, &metrics, &viewport(0.0)).scroll,
            2376.0
        );
        // Gone, and the results are shorter: stay within range.
        assert_eq!(
            restore(&place, None, 8, &settings, &metrics, &viewport(0.0)).scroll,
            168.0
        );
    }

    #[test]
    fn coming_back_to_pages() {
        let settings = Settings {
            paging: Paging::Pages,
            ..Settings::default()
        };
        let metrics = Metrics::for_view(View::Table);
        let place = Place { page: 1, scroll: 72.0 };
        let same = restore(&place, Some(53), 200, &settings, &metrics, &viewport(0.0));
        assert_eq!((same.page, same.scroll), (1, 72.0));
        let moved = restore(&place, Some(170), 200, &settings, &metrics, &viewport(0.0));
        assert_eq!((moved.page, moved.scroll), (3, 156.0));
        let gone = restore(
            &Place { page: 7, scroll: 0.0 },
            None,
            120,
            &settings,
            &metrics,
            &viewport(0.0),
        );
        assert_eq!(gone.page, 2);
    }

    #[test]
    fn settings_are_checked() {
        assert!(Settings::default().check().is_empty());
        let settings = Settings {
            page_size: 5,
            columns: vec![Column::Title, Column::Title],
            ..Settings::default()
        };
        assert_eq!(
            settings.check(),
            [Problem::PageSize, Problem::DuplicateColumn { column: Column::Title }]
        );
        let json: Settings = serde_json::from_str(r#"{"view": "table", "columns": []}"#).unwrap();
        assert_eq!(json.check(), [Problem::NoColumns]);
        assert_eq!(json.paging, Paging::Scroll);
    }

    fn views() -> impl Strategy<Value = View> {
        prop_oneof![
            Just(View::List),
            Just(View::Grid),
            Just(View::Compact),
            Just(View::Table)
        ]
    }

    fn pagings() -> impl Strategy<Value = Paging> {
        prop_oneof![Just(Paging::Scroll), Just(Paging::Pages)]
    }

    proptest! {
        #[test]
        fn the_window_covers_the_visible_rows_in_whole_rows(view in views(), count in 0_usize..5_000,
                width in 0.0..4_000.0_f64, height in 0.0..2_000.0_f64, scroll in -100.0..1_000_000.0_f64) {
            let settings = Settings { view, ..Settings::default() };
            let metrics = Metrics::for_view(view);
            let viewport = Viewport { width, height, scroll };
            let shown = window(count, &settings, &metrics, &viewport);
            prop_assert!(shown.per_row >= 1);
            prop_assert!(shown.first <= shown.end && shown.end <= count);
            prop_assert!(shown.first == count || shown.first.is_multiple_of(shown.per_row));
            prop_assert!(shown.end == count || shown.end.is_multiple_of(shown.per_row));
            // Every card whose row is in view is drawn.
            let top = (scroll.max(0.0) / metrics.row_height).floor() as usize;
            let bottom = ((scroll.max(0.0) + height) / metrics.row_height).ceil() as usize;
            let visible = (top * shown.per_row).min(count)..(bottom * shown.per_row).min(count);
            prop_assert!(visible.is_empty() || (shown.first <= visible.start && visible.end <= shown.end));
        }

        #[test]
        fn coming_back_shows_the_selected_card_within_the_content(view in views(), paging in pagings(),
                count in 0_usize..3_000, page_size in 0_usize..1_000, page in 0_usize..400,
                scroll in 0.0..1_000_000.0_f64, height in 300.0..2_000.0_f64, pick in 0.0..1.0_f64,
                has_selection: bool) {
            let settings = Settings { view, paging, page_size, ..Settings::default() };
            let metrics = Metrics::for_view(view);
            let viewport = Viewport { width: 1_000.0, height, scroll: 0.0 };
            let selected = (has_selection && count > 0).then(|| ((count as f64 * pick) as usize).min(count - 1));
            let restored = restore(&Place { page, scroll }, selected, count, &settings, &metrics, &viewport);
            prop_assert!(restored.page < page_count(count, &settings));
            prop_assert!(paging == Paging::Pages || restored.page == 0);
            let (start, cards) = match paging {
                Paging::Scroll => (0, count),
                Paging::Pages => {
                    let cards = page_cards(restored.page, count, &settings);
                    (cards.start, cards.len())
                }
            };
            let per_row = per_row(view, &metrics, viewport.width);
            let content = cards.div_ceil(per_row) as f64 * metrics.row_height;
            prop_assert!(restored.scroll >= 0.0 && restored.scroll <= (content - height).max(0.0));
            if let Some(index) = selected {
                prop_assert!(index >= start && index - start < cards.max(1));
                let top = ((index - start) / per_row) as f64 * metrics.row_height;
                prop_assert!(top >= restored.scroll && top + metrics.row_height <= restored.scroll + height);
            }
        }
    }
}
