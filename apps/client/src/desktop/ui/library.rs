//! A package is one card. Its difficulty buttons, including those outside the viewport, are tab stops.

use unicode_segmentation::UnicodeSegmentation;
use urg_gameplay::history::Playfield;
use urg_library::Hit as SearchHit;

use super::*;
use crate::library::{Command, Filter, Order};

const GAP: f32 = 18.0;
const COLUMN_GAP: f32 = 8.0;

struct Grid {
    width: f32,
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
            width,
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

    fn button(&self, r: Rect, count: usize, index: usize) -> Rect {
        let columns = self.columns.min(count);
        let w = (r.w - 2.0 * self.pad + COLUMN_GAP) / columns as f32;
        let x = r.x + self.pad + (index % columns) as f32 * w;
        let y = r.y + self.pad * 2.0 + self.cover + (index / columns) as f32 * self.step;
        Rect::new(x, y, w - COLUMN_GAP, self.step - COLUMN_GAP)
    }
}

impl Ui {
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
        let grid = Grid::new((width + GAP) / columns as f32 - GAP, area.h);
        let total: f32 = browser.hits.chunks(columns).map(|row| grid.height(row) + GAP).sum();
        if browser.hits.is_empty() {
            let empty = model.t("没有匹配项，尝试重置筛选", "No results. Try resetting the filters.");
            self.scene.label(viewport, empty, 15.0, c.muted, 550, Align::Center);
            return;
        }
        let height = total - GAP + 8.0;
        self.scroll_limit = (height - viewport.h).max(0.0);
        model.library.browser.scroll = browser.scroll.clamp(0.0, self.scroll_limit);
        let scroll = model.library.browser.scroll;
        self.scene.clip(Some(viewport));
        let mut top = y - scroll + 4.0;
        for row in model.library.browser.hits.chunks(columns) {
            let h = grid.height(row);
            for (column, hit) in row.iter().enumerate() {
                let left = x + column as f32 * (grid.width + GAP);
                let r = Rect::new(left, top, grid.width, h);
                if r.bottom() > y && r.y < viewport.bottom() {
                    self.library_card(model, hit, r, &grid);
                }
                for (index, &level) in hit.levels.iter().enumerate() {
                    let cell = grid.button(r, hit.levels.len(), index);
                    let action = Action::Browse(Command::Pick(hit.card, level));
                    if cell.y >= y && cell.bottom() <= viewport.bottom() {
                        self.bind(cell, action);
                    } else {
                        self.offscreen(action, cell, y, viewport.bottom());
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
        if browser.editing {
            let text = browser.editor.display(&browser.text, budget);
            self.scene.label(field, text, 14.0, c.text, 550, Align::Left);
        } else if browser.text.is_empty() {
            let hint = model.t("曲名、艺术家或谱师", "Title, artist or designer");
            self.scene.label(field, hint, 14.0, c.muted, 450, Align::Left);
        } else {
            let clusters = browser.text.graphemes(true);
            let skip = clusters.clone().count().saturating_sub(budget);
            self.scene.label(
                field,
                clusters.skip(skip).collect::<String>(),
                14.0,
                c.text,
                550,
                Align::Left,
            );
        }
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
        let clear = if browser.confirming {
            (Command::Confirm, model.t("确认清除", "Confirm"))
        } else if w < 108.0 {
            (Command::Clear, model.t("清除最近", "Clear recent"))
        } else {
            (Command::Clear, model.t("清除最近记录", "Clear recent"))
        };
        let x = if inline { search.right() + 8.0 } else { bar.x };
        let y = if inline { bar.y } else { bar.bottom() + 8.0 };
        for (i, (command, label)) in [(Command::Filter, filter), (Command::Order, order), clear]
            .into_iter()
            .enumerate()
        {
            let r = Rect::new(x + i as f32 * (w + 8.0), y, w, bar.h);
            let accent = command == Command::Confirm || command == Command::Filter && browser.filter != Filter::All;
            let ink = if accent { INK } else { c.text };
            self.scene
                .panel(r, 10.0, Paint::hex(if accent { PINK } else { c.raised }));
            let mut title = r;
            if i != 2 {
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
