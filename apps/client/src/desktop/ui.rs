//! Responsive window layout. All dimensions below are logical pixels.

mod controls;
mod convert;
mod pages;
mod player;

use anyhow::Result;
use taffy::prelude::{AvailableSpace, FlexDirection, Size, Style, TaffyTree, length};
use urg_renderer::batch::Paint;

use crate::icon::Icon;
use crate::model::{Action, Model, Page, Setting};
use crate::scene::{Align, Rect, Scene};

const WHITE: u32 = 0xf6f6fb;
const INK: u32 = 0x191421;
const MUTED: u32 = 0xb8bace;
const PINK: u32 = 0xff609c;
const MINT: u32 = 0x62efcc;
const COMPACT: f32 = 874.0;

#[derive(Clone, Copy)]
struct Colors {
    bg: u32,
    surface: u32,
    raised: u32,
    text: u32,
    muted: u32,
    accent: u32,
}

const DARK: Colors = Colors {
    bg: 0x0d0e16,
    surface: 0x171924,
    raised: 0x252735,
    text: WHITE,
    muted: 0xadafc3,
    accent: PINK,
};
const LIGHT: Colors = Colors {
    bg: 0xf3f3f8,
    surface: 0xffffff,
    raised: 0xe7e8f0,
    text: 0x161526,
    muted: 0x565b71,
    accent: 0xb61458,
};

#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub area: Rect,
    pub action: Action,
}

impl Hit {
    pub fn fraction(self, x: f32) -> Option<f64> {
        let slider = matches!(
            self.action,
            Action::Seek | Action::Adjust(Setting::Music | Setting::Hits | Setting::Guide | Setting::Offset)
        );
        slider.then(|| f64::from(((x - self.area.x) / self.area.w).clamp(0.0, 1.0)))
    }
}

pub struct Ui {
    pub scene: Scene,
    pub mouse: Option<[f32; 2]>,
    pub focus: Option<Action>,
    pub hits: Vec<Hit>,
    pub scroll_limit: f32,
    colors: Colors,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            scene: Scene::default(),
            mouse: None,
            focus: None,
            hits: Vec::new(),
            scroll_limit: 0.0,
            colors: DARK,
        }
    }
}

impl Ui {
    pub fn render(&mut self, model: &mut Model, size: [f32; 2]) -> Result<()> {
        let size = [size[0].max(320.0), size[1].max(280.0)];
        self.colors = if model.settings.light { LIGHT } else { DARK };
        self.hits.clear();
        self.scroll_limit = 0.0;
        self.scene.begin(size, self.colors.bg);
        let playing = model.page == Page::Player && model.song.is_some();
        let [header, body, footer] = panels(size, playing)?;
        self.navigation(model, header);
        match model.page {
            Page::Library => self.library(model, body),
            Page::Player => {
                self.player(model, body);
                self.controls(model, footer);
            }
            Page::Settings => self.settings(model, body),
            Page::Convert => self.convert(model, body),
        }
        if let Some((message, _)) = &model.notice {
            let width = (message.chars().count() as f32 * 12.0 + 42.0).clamp(160.0, size[0] - 24.0);
            let card = Rect::new((size[0] - width) * 0.5, body.bottom() - 55.0, width, 38.0);
            self.scene.panel(card, 12.0, Paint::hex(0x171724));
            self.scene.panel(card, 12.0, Paint::hex(WHITE).fade(0.2).stroke(1.0));
            self.scene
                .label(card.inset(12.0, 0.0), message, 13.0, WHITE, 500, Align::Center);
        }
        self.scene.flush();
        Ok(())
    }

    pub fn hit(&self, position: [f32; 2]) -> Option<Hit> {
        self.hits.iter().rev().find(|h| h.area.contains(position)).copied()
    }

    pub fn tab(&mut self, reverse: bool) {
        // The header and transport may lead to the same page. Focus is
        // action-based, so include only the first occurrence in tab order.
        let mut actions = Vec::with_capacity(self.hits.len());
        for hit in &self.hits {
            if !actions.contains(&hit.action) {
                actions.push(hit.action);
            }
        }
        let len = actions.len();
        if len == 0 {
            return;
        }
        let current = actions.iter().position(|&action| Some(action) == self.focus);
        let next = match (current, reverse) {
            (Some(i), true) => (i + len - 1) % len,
            (Some(i), false) => (i + 1) % len,
            (None, true) => len - 1,
            _ => 0,
        };
        self.focus = Some(actions[next]);
    }

    fn bind(&mut self, area: Rect, action: Action) {
        let focused = Some(action) == self.focus && !self.hits.iter().any(|hit| hit.action == action);
        self.hits.push(Hit { area, action });
        if focused {
            self.scene
                .panel(area.inset(-2.0, -2.0), 11.0, Paint::hex(self.colors.accent).stroke(2.0));
        } else if self.mouse.is_some_and(|p| area.contains(p)) {
            self.scene.panel(area, 9.0, Paint::hex(self.colors.text).fade(0.10));
        }
    }

    fn symbol(&mut self, r: Rect, icon: Icon, color: u32, action: Action) {
        self.scene.icon(icon, r.cx(), r.cy(), r.h.min(22.0), color);
        self.bind(r, action);
    }

    fn navigation(&mut self, model: &Model, area: Rect) {
        let c = self.colors;
        let tiny = area.w < 750.0;
        let pad = if tiny { 12.0 } else { 28.0 };
        let cy = area.cy();
        let s = if area.h < 50.0 { 28.0 } else { 34.0 };
        let logo = Rect::new(pad, cy - s * 0.5, s, s);
        self.scene.panel(logo, s * 0.28, Paint::hex(PINK));
        self.scene.icon(Icon::Pulse, logo.cx(), cy, s * 0.68, INK);
        let mut x = logo.right() + 14.0;
        if !tiny {
            self.scene.label(
                Rect::new(x - 3.0, cy - 19.0, 64.0, 38.0),
                "URG",
                22.0,
                c.text,
                900,
                Align::Left,
            );
            x += 80.0;
        }
        let tabs = [
            (Page::Player, Icon::Ring, model.t("播放器", "Player")),
            (Page::Library, Icon::Library, model.t("曲库", "Library")),
            (Page::Convert, Icon::Convert, model.t("转换", "Convert")),
        ];
        for (page, icon, title) in tabs {
            let active = model.page == page;
            let w = if tiny { 42.0 } else { 110.0 };
            let r = Rect::new(x, cy - 18.0, w, 36.0);
            let color = if active { c.text } else { c.muted };
            if active {
                self.scene.panel(r, 10.0, Paint::hex(c.raised));
            }
            self.scene
                .icon(icon, x + if tiny { 21.0 } else { 23.0 }, cy, 18.0, color);
            if !tiny {
                self.scene.label(
                    Rect::new(x + 40.0, r.y, w - 42.0, r.h),
                    title,
                    14.0,
                    color,
                    600,
                    Align::Left,
                );
            }
            self.bind(r, Action::Page(page));
            x += w + 4.0;
        }
        let width = if tiny { 42.0 } else { 132.0 };
        let open = Rect::new(area.right() - pad - width, cy - 18.0, width, 36.0);
        let preferences = Rect::new(open.x - 52.0, cy - 19.0, 38.0, 38.0);
        self.symbol(preferences, Icon::Settings, c.text, Action::Page(Page::Settings));
        self.scene.panel(open, 10.0, Paint::hex(PINK));
        self.scene.icon(Icon::Folder, open.x + 22.0, cy, 19.0, INK);
        if !tiny {
            self.scene.label(
                Rect::new(open.x + 38.0, open.y, 84.0, open.h),
                model.t("打开文件", "Open file"),
                14.0,
                INK,
                700,
                Align::Center,
            );
        }
        self.bind(open, Action::Open);
    }
}

fn panels([width, height]: [f32; 2], player: bool) -> Result<[Rect; 3]> {
    let short = height < 460.0;
    let compact = width < COMPACT;
    let header = if short {
        46.0
    } else if compact {
        58.0
    } else {
        68.0
    };
    let footer = if !player {
        0.0
    } else if short {
        86.0
    } else if compact {
        166.0
    } else {
        126.0
    };
    let mut tree = TaffyTree::<()>::new();
    let mut leaf = |height, flex_grow| {
        tree.new_leaf(Style {
            size: Size {
                width: length(width),
                height: length(height),
            },
            flex_grow,
            ..Default::default()
        })
    };
    let nodes = [leaf(header, 0.0)?, leaf(0.0, 1.0)?, leaf(footer, 0.0)?];
    let root = tree.new_with_children(
        Style {
            size: Size {
                width: length(width),
                height: length(height),
            },
            flex_direction: FlexDirection::Column,
            ..Default::default()
        },
        &nodes,
    )?;
    tree.compute_layout(
        root,
        Size {
            width: AvailableSpace::Definite(width),
            height: AvailableSpace::Definite(height),
        },
    )?;
    let mut rects = [Rect::default(); 3];
    for (item, node) in rects.iter_mut().zip(nodes) {
        let layout = tree.layout(node)?;
        *item = Rect::new(
            layout.location.x,
            layout.location.y,
            layout.size.width,
            layout.size.height,
        );
    }
    Ok(rects)
}
