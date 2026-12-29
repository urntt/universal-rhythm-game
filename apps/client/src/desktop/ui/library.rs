//! A package is one card. Its difficulty buttons, including those outside the viewport, are tab stops.

use std::sync::Arc;

use urg_gameplay::history::Playfield;
use urg_library::Hit as SearchHit;

use super::*;
use crate::library::{Command, Filter, Order};
use crate::preedit::Line;

const INSET: f32 = 4.0;
const GAP: f32 = 18.0;
const COLUMN_GAP: f32 = 8.0;

#[derive(Clone, Copy, PartialEq)]
struct Grid {
    pad: f32,
    cover: f32,
    columns: usize,
    step: f32,
}

impl Grid {
    fn new(width: f32, height: f32) -> Self {
        let large = width >= 464.0 && height >= 380.0;
        let short = height < 306.0;
        let pad = if short {
            8.0
        } else if large {
            22.0
        } else {
            14.0
        };
        let cover = if short {
            60.0
        } else if large {
            148.0
        } else if width >= 370.0 {
            106.0
        } else {
            80.0
        };
        let columns = (((width - pad * 2.0 + COLUMN_GAP) / 92.0) as usize).clamp(2, 6);
        Self {
            pad,
            cover,
            columns,
            step: if large { 67.0 } else { 57.0 },
        }
    }

    fn height(&self, hits: &[SearchHit]) -> f32 {
        let levels = hits.iter().map(|hit| hit.levels.len()).max().unwrap_or_default();
        self.cover + self.pad * 3.0 + levels.div_ceil(self.columns) as f32 * self.step - COLUMN_GAP
    }

    fn level_y(&self, index: usize) -> f32 {
        self.pad * 2.0 + self.cover + (index / self.columns) as f32 * self.step
    }

    fn button(&self, r: Rect, count: usize, index: usize) -> Rect {
        let columns = self.columns.min(count);
        let w = (r.w - 2.0 * self.pad + COLUMN_GAP) / columns as f32;
        let x = r.x + self.pad + (index % columns) as f32 * w;
        let y = r.y + self.level_y(index);
        Rect::new(x, y, w - COLUMN_GAP, self.step - COLUMN_GAP)
    }
}

// The search result outlives a frame. Cache row offsets and the inverse of
// its display order so scrolling and a distant keyboard return need no scan.
pub(super) struct Rows {
    hits: Arc<[SearchHit]>,
    positions: Vec<usize>,
    starts: Vec<f32>,
    columns: usize,
    grid: Grid,
}

impl Rows {
    fn new(hits: &Arc<[SearchHit]>, count: usize, columns: usize, grid: Grid) -> Self {
        let mut positions = vec![usize::MAX; count];
        for (index, hit) in hits.iter().enumerate() {
            positions[hit.card] = index;
        }
        let mut rows = Self {
            hits: Arc::clone(hits),
            positions,
            starts: Vec::new(),
            columns,
            grid,
        };
        rows.measure();
        rows
    }

    fn measure(&mut self) {
        let mut top = 0.0;
        self.starts.clear();
        for row in self.hits.chunks(self.columns) {
            self.starts.push(top);
            top += self.grid.height(row) + GAP;
        }
        self.starts.push(top);
    }

    fn at(&self, scroll: f32) -> usize {
        let count = self.starts.len() - 1;
        self.starts[..count].partition_point(|&y| y <= scroll).saturating_sub(1)
    }

    fn resize(&mut self, columns: usize, grid: Grid, scroll: &mut f32) {
        if self.columns == columns && self.grid == grid {
            return;
        }
        // Keep the first visible package in view across a change of columns or row heights.
        let mut row = self.at(*scroll);
        if row + 2 < self.starts.len() && self.starts[row + 1] + INSET - GAP <= *scroll {
            row += 1;
        }
        // Preserve space above the next card inside a gap. Scale an offset
        // inside a card with its content height, excluding the fixed gap.
        let index = row * self.columns;
        let offset = *scroll - self.starts[row] - INSET;
        let fraction = offset.max(0.0) / (self.starts[row + 1] - self.starts[row] - GAP);
        self.columns = columns;
        self.grid = grid;
        self.measure();
        let row = index / columns;
        let height = self.starts[row + 1] - self.starts[row] - GAP;
        *scroll = self.starts[row] + INSET + offset.min(0.0) + fraction * height;
    }

    fn position(&self, action: Action) -> Option<(usize, usize)> {
        let Action::Browse(Command::Pick(card, level)) = action else {
            return None;
        };
        let index = *self.positions.get(card)?;
        let hit = self.hits.get(index)?;
        Some((index, hit.levels.iter().position(|&candidate| candidate == level)?))
    }

    fn pick(&self, index: usize, level: usize) -> Action {
        let hit = &self.hits[index];
        Action::Browse(Command::Pick(hit.card, hit.levels[level]))
    }

    // Only the two ends join the ordinary tab order. Repeated key presses
    // may traverse any number of intermediate levels without a redraw.
    pub(super) fn next(&self, focus: Action, reverse: bool) -> Option<Action> {
        let (index, level) = self.position(focus)?;
        if reverse {
            if level > 0 {
                return Some(self.pick(index, level - 1));
            }
            let prev = index.checked_sub(1)?;
            return Some(self.pick(prev, self.hits[prev].levels.len() - 1));
        }
        if level + 1 < self.hits[index].levels.len() {
            return Some(self.pick(index, level + 1));
        }
        (index + 1 < self.hits.len()).then(|| self.pick(index + 1, 0))
    }

    fn reveal(&self, focus: Action, scroll: &mut f32, viewport: Rect) {
        let Some((index, level)) = self.position(focus) else {
            return;
        };
        let top = self.starts[index / self.columns] - *scroll + INSET + self.grid.level_y(level);
        let bottom = top + self.grid.step - COLUMN_GAP;
        if top < 0.0 {
            *scroll += top - 3.0;
        } else if bottom > viewport.h {
            *scroll += bottom - viewport.h + 3.0;
        }
    }
}

impl Ui {
    // A worker can update the catalog between two input events, even when the old
    // page had no matches and therefore no cached rows.
    pub fn library_results_changed(&self, model: &Model) -> bool {
        if model.page != Page::Library || self.stops.is_empty() {
            return false;
        }
        let hits = &model.library.browser.hits;
        match &self.library_rows {
            Some(rows) => !Arc::ptr_eq(&rows.hits, hits),
            None => !hits.is_empty(),
        }
    }

    pub(super) fn library(&mut self, model: &mut Model, area: Rect) {
        let c = self.colors;
        let wide = area.w >= 820.0;
        let compact = area.h < 398.0;
        let margin = if wide { 40.0 } else { 14.0 };
        let width = (area.w - margin * 2.0).min(if wide { 1160.0 } else { 640.0 });
        let x = area.cx() - width * 0.5;
        let mut y = area.y
            + if compact {
                4.0
            } else {
                (area.h * 0.059).clamp(16.0, 54.0)
            };
        let browser = &model.library.browser;
        if !compact {
            let heading = Rect::new(x, y, width, 40.0);
            let title = model.t("本地曲库", "Local library");
            self.scene
                .label(heading, title, if wide { 30.0 } else { 24.0 }, c.text, 800, Align::Left);
            let count = format!("{} / {}", browser.hits.len(), model.library.entries.len());
            self.scene.label(heading, count, 15.0, c.muted, 650, Align::Right);
            y += 42.0;
            if wide || area.h > 500.0 {
                let prompt = if model.library.opening() {
                    model.t(
                        "正在打开谱面，可改选或按 Esc 取消",
                        "Opening chart. Choose another or press Esc to cancel.",
                    )
                } else if model.library.writing() {
                    model.t("正在保存原始文件…", "Saving original files…")
                } else {
                    model.t(
                        "拖入谱包，或选择难度开始预览",
                        "Drop a chart or select a difficulty to preview.",
                    )
                };
                self.scene
                    .label(Rect::new(x, y, width, 24.0), prompt, 14.0, c.muted, 500, Align::Left);
                y += 26.0;
            }
            y += if wide { 18.0 } else { 10.0 };
        }
        let h = if compact { 34.0 } else { 42.0 };
        let bar = Rect::new(x, y, width, h);
        let bottom = self.library_tools(model, bar);
        let y = bottom + if compact { 8.0 } else { GAP };
        let viewport = Rect::new(x - 4.0, y, width + 8.0, area.bottom() - y - 12.0);
        let columns = if wide { 2 } else { 1 };
        let card_width = (width + GAP) / columns as f32 - GAP;
        let grid = Grid::new(card_width, area.h);
        let browser = &mut model.library.browser;
        if browser.hits.is_empty() {
            self.library_rows = None;
            let empty = model.t("没有匹配项，尝试重置筛选", "No results. Try resetting the filters.");
            self.scene.label(viewport, empty, 15.0, c.muted, 550, Align::Center);
            return;
        }
        if self
            .library_rows
            .as_ref()
            .is_some_and(|rows| !Arc::ptr_eq(&rows.hits, &browser.hits))
        {
            self.library_rows = None;
        }
        let rows = self
            .library_rows
            .get_or_insert_with(|| Rows::new(&browser.hits, model.library.entries.len(), columns, grid));
        rows.resize(columns, grid, &mut browser.scroll);
        let height = rows.starts[rows.starts.len() - 1] - GAP + INSET * 2.0;
        self.scroll_limit = (height - viewport.h).max(0.0);
        if let Some(focus) = self.focus {
            rows.reveal(focus, &mut browser.scroll, viewport);
        }
        browser.scroll = browser.scroll.clamp(0.0, self.scroll_limit);
        let scroll = browser.scroll;
        let first = rows.at(scroll);
        let mut top = y + (rows.starts[first] - scroll) + INSET;
        let last = rows.hits.len() - 1;
        let edges = [rows.pick(0, 0), rows.pick(last, rows.hits[last].levels.len() - 1)];
        for action in edges {
            self.tab_stop(action, 0.0);
        }
        self.scene.clip(Some(viewport));
        for row in model.library.browser.hits[first * columns..].chunks(columns) {
            if top >= viewport.bottom() {
                break;
            }
            let h = grid.height(row);
            for (column, hit) in row.iter().enumerate() {
                let left = x + column as f32 * (card_width + GAP);
                let r = Rect::new(left, top, card_width, h);
                if r.bottom() > y {
                    self.library_card(model, hit, r, &grid);
                }
                for (index, &level) in hit.levels.iter().enumerate() {
                    let cell = grid.button(r, hit.levels.len(), index);
                    if cell.y >= y && cell.bottom() <= viewport.bottom() {
                        self.pointer_target(cell, Action::Browse(Command::Pick(hit.card, level)));
                    }
                }
            }
            top += h + GAP;
        }
        self.scene.clip(None);
        if self.scroll_limit > 0.0 {
            let thumb = (viewport.h * viewport.h / height).max(16.0);
            let top = y + scroll / self.scroll_limit * (viewport.h - thumb);
            self.scene.panel(
                Rect::new(viewport.right() + 2.0, top, 4.0, thumb),
                2.0,
                Paint::hex(c.muted).fade(0.58),
            );
        }
    }

    fn library_tools(&mut self, model: &Model, bar: Rect) -> f32 {
        let browser = &model.library.browser;
        let c = self.colors;
        let inline = bar.w >= 680.0;
        let w = if inline { 140.0 } else { (bar.w - 16.0) / 3.0 };
        let search = Rect::new(
            bar.x,
            bar.y,
            if inline { bar.w - 3.0 * (w + 8.0) } else { bar.w },
            bar.h,
        );
        let fill = if browser.editing && browser.editor.marked() {
            Paint::hex(c.accent).fade(0.24)
        } else {
            Paint::hex(c.surface)
        };
        self.scene.panel(search, 11.0, fill);
        self.scene
            .icon(Icon::Search, search.x + 21.0, search.cy(), 19.0, c.muted);
        let field = Rect::new(search.x + 42.0, search.y, search.w - 87.0, search.h);
        let budget = (field.w / 14.0) as usize;
        let line = if browser.editing {
            browser.editor.display(&browser.text, budget)
        } else {
            Line::inactive(&browser.text, budget, true)
        };
        let hint = model.t("曲名、艺术家或谱师", "Title, artist or designer");
        let weight = if line.text.is_empty() { 450 } else { 550 };
        self.input(Action::Browse(Command::Search), field, line, hint, 14.0, weight);
        let reset = Rect::new(search.right() - 38.0, search.y, 38.0, bar.h);
        self.bind(
            Rect::new(search.x, search.y, search.w - 39.0, bar.h),
            Action::Browse(Command::Search),
        );
        if browser.filter != Filter::All || browser.order != Order::Latest || !browser.text.is_empty() {
            self.symbol(reset, Icon::Clear, c.muted, Action::Browse(Command::Reset));
        }
        let filter = match browser.filter {
            Filter::All => model.t("全部", "All"),
            Filter::Favorites => model.t("收藏", "Favorites"),
            Filter::Recent => model.t("最近", "Recent"),
            Filter::Official => model.t("官方曲目", "Official"),
            Filter::Ring => model.t("圆环式", "Ring"),
            Filter::Lines => model.t("下落式", "Falling"),
        };
        let order = match browser.order {
            Order::Latest => model.t("最近打开", "Latest"),
            Order::Title => model.t("曲名", "Title"),
            Order::Artist => model.t("艺术家", "Artist"),
            Order::Level => model.t("定数", "Level"),
            Order::Length => model.t("时长", "Length"),
            Order::Bpm => "BPM",
        };
        let clear = model.t(
            if w < 108.0 {
                "清除最近"
            } else {
                "清除最近记录"
            },
            "Clear recent",
        );
        let x = if inline { search.right() + 8.0 } else { bar.x };
        let y = if inline { bar.y } else { bar.bottom() + 8.0 };
        // The entire former Clear button lies inside Cancel. A double click must never clear visits.
        let tools: &[_] = if browser.confirming {
            &[
                (Command::Confirm, model.t("确认清除最近记录", "Clear recent visits")),
                (Command::Cancel, model.t("取消", "Cancel")),
            ]
        } else {
            &[
                (Command::Filter, filter),
                (Command::Order, order),
                (Command::Clear, clear),
            ]
        };
        let w = 3.0 * (w + 8.0) / tools.len() as f32 - 8.0;
        for (i, &(command, label)) in tools.iter().enumerate() {
            let r = Rect::new(x + i as f32 * (w + 8.0), y, w, bar.h);
            let accent = command == Command::Confirm || command == Command::Filter && browser.filter != Filter::All;
            let ink = if accent { INK } else { c.text };
            self.scene
                .panel(r, 10.0, Paint::hex(if accent { PINK } else { c.raised }));
            let mut title = r;
            if matches!(command, Command::Filter | Command::Order) {
                self.scene.icon(Icon::Down, r.right() - 16.0, r.cy(), 14.0, ink);
                title.w -= 19.0;
            }
            self.scene.label(
                title,
                label,
                if w < 108.0 { 12.0 } else { 14.0 },
                ink,
                600,
                Align::Center,
            );
            self.bind(r, Action::Browse(command));
        }
        y + bar.h
    }
}

impl Ui {
    fn library_card(&mut self, model: &Model, hit: &SearchHit, r: Rect, grid: &Grid) {
        let c = self.colors;
        let library = &model.library;
        let entry = &library.entries[hit.card];
        let card = &entry.card;
        let preferred = library.preferred_level(hit);
        let main = &card.levels[preferred];
        let ring = main.playfields.contains(&Playfield::Ring);
        let color = if ring { PINK } else { MINT };
        let icon = if ring { Icon::Ring } else { Icon::Lines };
        self.scene.panel(r, 18.0, Paint::hex(c.surface));
        self.scene.panel(r, 18.0, Paint::hex(c.muted).fade(0.15).stroke(1.0));
        let art = Rect::new(r.x + grid.pad, r.y + grid.pad, grid.cover, grid.cover);
        let official = library.sample(&card.id).is_some();
        if official && let Some(cover) = &model.artwork.sample {
            self.scene.picture(cover, art, 12.0, 1.0);
        } else if !official
            && library.active().is_some_and(|active| active.card.id == card.id)
            && let Some(cover) = model.song.as_ref().and_then(|song| song.cover.as_ref())
        {
            self.scene.picture(cover, art, 12.0, 1.0);
        } else {
            self.scene.panel(art, 12.0, Paint::hex(INK));
            self.scene
                .disc(art.cx(), art.cy(), art.w * 0.38, Paint::hex(color).fade(0.18));
            self.scene.icon(icon, art.cx(), art.cy(), art.w * 0.39, color);
        }
        let small = art.h < 120.0;
        let x = art.right() + grid.pad;
        let w = r.right() - x - grid.pad;
        let tag = if official {
            model.t("官方曲目", "Official")
        } else if entry.managed {
            model.t("本地", "Local")
        } else if library.needs_files(hit.card) {
            model.t("需重选文件", "Reselect")
        } else {
            model.t("临时预览", "Preview")
        };
        let format = card.format.to_ascii_uppercase();
        let badge = format!("{format}  ·  {tag}");
        let meta = Rect::new(x, art.y, w - if card.favorite { 21.0 } else { 0.0 }, 18.0);
        let accent = if model.settings.light && !ring {
            0x087968
        } else if model.settings.light {
            c.accent
        } else {
            color
        };
        self.scene
            .label(meta, badge, if small { 11.0 } else { 13.0 }, accent, 700, Align::Left);
        if card.favorite {
            self.scene
                .icon(Icon::Heart, r.right() - grid.pad - 10.0, meta.cy(), 17.0, c.accent);
        }
        let title = Rect::new(
            x,
            meta.bottom() + if small { 0.0 } else { 7.0 },
            w,
            if small { 24.0 } else { 37.0 },
        );
        self.scene.label(
            title,
            &card.title,
            if small { 18.0 } else { 27.0 },
            c.text,
            800,
            Align::Left,
        );
        let artist = Rect::new(x, title.bottom(), w, if small { 18.0 } else { 23.0 });
        let designer = format!("{}  {}", model.t("谱师", "Chart"), main.designer);
        if art.h < 80.0 {
            let credit = format!("{}  ·  {designer}", card.artist);
            self.scene.label(artist, credit, 12.0, c.muted, 550, Align::Left);
        } else {
            self.scene.label(
                artist,
                &card.artist,
                if small { 12.0 } else { 16.0 },
                c.muted,
                550,
                Align::Left,
            );
            let credit = Rect::new(x, artist.bottom(), w, artist.h);
            self.scene.label(
                credit,
                designer,
                if small { 11.0 } else { 13.0 },
                c.muted,
                500,
                Align::Left,
            );
        }
        if !small {
            let detail = Rect::new(x + 23.0, art.bottom() - 22.0, w - 23.0, 22.0);
            let style = if ring {
                model.t("圆环式", "Ring")
            } else {
                model.t("下落式", "Falling")
            };
            let stats = format!("{style}   ·   {:.0} BPM", main.bpm_max);
            self.scene.icon(icon, x + 8.0, detail.cy(), 16.0, accent);
            self.scene.label(detail, stats, 13.0, c.text, 600, Align::Left);
        }
        for (index, &level) in hit.levels.iter().enumerate() {
            let selected = preferred == level;
            let cell = grid.button(r, hit.levels.len(), index);
            let difficulty = &card.levels[level];
            let ink = if selected { INK } else { c.text };
            let muted = if selected { INK } else { c.muted };
            self.scene
                .panel(cell, 10.0, Paint::hex(if selected { color } else { c.raised }));
            let name = &difficulty.name;
            let value = if difficulty.level.is_empty() {
                &entry.ids[level]
            } else {
                &difficulty.level
            };
            if name.is_empty() || name == value {
                self.scene.label(cell, value, 16.0, ink, 750, Align::Center);
            } else {
                let sub = Rect::new(cell.x + 2.0, cell.cy() - 20.0, cell.w - 4.0, 18.0);
                self.scene.label(sub, name, 12.0, muted, 550, Align::Center);
                let number = Rect::new(cell.x, cell.cy() - 2.0, cell.w, 22.0);
                self.scene.label(number, value, 16.0, ink, 750, Align::Center);
            }
        }
    }
}

#[cfg(test)]
mod tests;
