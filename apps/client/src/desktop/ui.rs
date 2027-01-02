//! Responsive window layout. All dimensions below are logical pixels.

mod backups;
mod calibration;
mod controls;
mod convert;
pub(crate) mod diagnostics;
mod feedback;
mod library;
mod menu;
mod outputs;
mod pages;
mod player;
mod popup;
mod shortcuts;
mod sync;
mod text;
mod tuning;

use anyhow::Result;
use taffy::prelude::{AvailableSpace, FlexDirection, Size, Style, TaffyTree, length};
use urg_renderer::batch::Paint;

use crate::icon::Icon;
use crate::model::{Action, Model, Page, Popup, Setting};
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

/// A part of the HUD held by the pointer in the layout editor (D819).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudDrag {
    pub part: urg_client::hud::Part,
    /// Where the pointer took hold, from the part's top left corner.
    pub grab: [f32; 2],
    pub pointer: [f32; 2],
    /// Where the part was last drawn, snapped, and the panel it is on.
    pub placed: Option<(urg_client::hud::Box, urg_client::hud::Box)>,
    /// The finger that holds it, or none for the mouse.
    pub finger: Option<u64>,
    /// The side of the stage it would dock to if let go now.
    pub side: Option<urg_client::hud::Side>,
}

impl Hit {
    pub fn fraction(self, x: f32) -> Option<f64> {
        use crate::outputs::Control;
        let slider = matches!(
            self.action,
            Action::Seek
                | Action::Tune(Control::Audio | Control::Hits | Control::Voices | Control::Pair(_))
                | Action::Adjust(
                    Setting::Music
                        | Setting::ChartMusic
                        | Setting::Hits
                        | Setting::HitLevel(_)
                        | Setting::Guide
                        | Setting::Offset
                        | Setting::ChartOffset
                        | Setting::Brightness
                        | Setting::OuterDistance
                        | Setting::InnerDistance
                        | Setting::NoteSpeed
                        | Setting::RingSpeed
                        | Setting::TouchSpeed
                        | Setting::AppearRate
                        | Setting::SlideFadeMs
                )
                | Action::SlideSpeed(_)
        ) || matches!(self.action, Action::Adjust(Setting::Feedback { key, .. })
            if !key.is_switch());
        slider.then(|| f64::from(((x - self.area.x) / self.area.w).clamp(0.0, 1.0)))
    }
}

pub struct Ui {
    pub scene: Scene,
    pub mouse: Option<[f32; 2]>,
    /// None identifies the primary mouse button. Touch identifiers use the full u64 range.
    pub input_markers: std::collections::BTreeMap<Option<u64>, [f32; 2]>,
    pub focus: Option<Action>,
    pub hits: Vec<Hit>,
    pub inputs: Vec<text::Input>,
    // Keep a briefly disabled keyboard selection visible without making it a pointer target.
    disabled_focus: Option<Hit>,
    pub scroll_limit: f32,
    pub chart_drag: Option<(Setting, f64)>,
    // The waveform must keep the bounds used by the pointer until release.
    pub seeking: bool,
    pub feedback: feedback::Feedback,
    resume_label: Option<f64>,
    // Two of the last section links can land on the same scroll limit. Remember which one was chosen until
    // the next scroll and follow its first row when a resize changes the number of columns.
    settings_anchor: Option<(crate::model::SettingsSection, f32)>,
    /// The player's controls are hidden in this frame, a moment into playback (D831).
    pub quiet: bool,
    /// The part of the HUD that the layout editor drags (D819).
    pub hud_drag: Option<HudDrag>,
    // Where each part of the HUD was drawn in the last frame and in this one, and the lines a dragged part snapped to.
    hud_boxes: [Option<Rect>; urg_client::hud::Part::ALL.len()],
    hud_next: [Option<Rect>; urg_client::hud::Part::ALL.len()],
    hud_guides: Vec<urg_client::hud::Guide>,
    // Action and the vertical movement needed to reveal it. Only visible targets belong in hits.
    stops: Vec<(Action, f32)>,
    library_rows: Option<library::Rows>,
    colors: Colors,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            scene: Scene::default(),
            mouse: None,
            input_markers: Default::default(),
            focus: None,
            hits: Vec::new(),
            inputs: Vec::new(),
            disabled_focus: None,
            scroll_limit: 0.0,
            chart_drag: None,
            seeking: false,
            feedback: feedback::Feedback::default(),
            resume_label: None,
            settings_anchor: None,
            quiet: false,
            hud_drag: None,
            hud_boxes: [None; urg_client::hud::Part::ALL.len()],
            hud_next: [None; urg_client::hud::Part::ALL.len()],
            hud_guides: Vec::new(),
            stops: Vec::new(),
            library_rows: None,
            colors: DARK,
        }
    }
}

impl Ui {
    pub fn render(&mut self, model: &mut Model, size: [f32; 2]) -> Result<()> {
        let size = [size[0].max(320.0), size[1].max(280.0)];
        self.layout(model, size)?;
        if let Some(focus) = self.focus
            && self.action_area(focus).is_none()
        {
            // The converter temporarily disables its entire form. Retain the
            // selection until the worker returns, unless the user moves on.
            if model.page == Page::Convert && matches!(focus, Action::Convert(_)) && model.studio.task().is_some() {
                return Ok(());
            }
            if let Some(&(_, shift)) = self.stops.iter().find(|&&(action, _)| action == focus)
                && shift != 0.0
                && model.scroll_by(shift, self.scroll_limit)
            {
                self.layout(model, size)?;
            }
            // A conversion may finish between key presses and replace the controls.
            if self.action_area(focus).is_none() {
                self.focus = None;
            }
        }
        Ok(())
    }

    // Navigation can be followed by more input in the same event batch. The previous page's
    // hit regions, tab order and scroll bounds are already obsolete, even before the next draw.
    pub fn retire_controls(&mut self) {
        self.hits.clear();
        self.inputs.clear();
        self.disabled_focus = None;
        self.stops.clear();
        self.scroll_limit = 0.0;
    }

    pub fn tab_on_page(&mut self, model: &mut Model, reverse: bool) -> Result<()> {
        if self.stops.is_empty() {
            // Rebuild only for an early Tab. Subsequent keys use this order, but an unseen button
            // must not be clickable just because a keyboard user has requested focus.
            self.render(model, self.scene.size)?;
            self.hits.clear();
            self.inputs.clear();
        }
        self.tab(reverse);
        Ok(())
    }

    fn layout(&mut self, model: &mut Model, size: [f32; 2]) -> Result<()> {
        self.feedback.begin(model, size);
        self.colors = if model.settings.light { LIGHT } else { DARK };
        self.retire_controls();
        if model.page != Page::Library {
            self.library_rows = None;
        }
        self.scene.begin(size, self.colors.bg);
        let playing = model.page == Page::Player && model.song.is_some();
        // A control that has the keyboard's focus or a part being dragged keeps the controls shown (D831).
        let busy = self.focus.is_some() || self.hud_drag.is_some() || self.chart_drag.is_some();
        if busy {
            model.reveal_controls();
        }
        self.quiet = playing && model.quiet_controls();
        // The stage takes the room of the hidden control bar, as on the web player.
        let [header, mut body, footer] = panels(size, playing && !self.quiet)?;
        if self.quiet {
            // The stage keeps the margin it has at its sides, as the web player keeps one under it.
            body.h -= if size[0] < 720.0 { 6.0 } else { 18.0 };
        }
        self.navigation(model, header);
        let mut settings_title = None;
        let mut readings = None;
        match model.page {
            Page::Library => self.library(model, body),
            Page::Player => self.player(model, body, footer),
            Page::Settings => settings_title = Some(self.settings(model, body)),
            Page::Outputs => self.outputs(model, body),
            Page::Device(key) => readings = self.device_tuning(model, body, key),
            Page::Backups => self.backups(model, body),
            Page::Calibration => self.calibration(model, body),
            Page::Sync => self.sync_review(model, body),
            Page::Diagnostics => self.diagnostics(model, body),
            Page::Convert => self.convert(model, body),
        }
        self.draw_input_markers(model);
        let popup = self.popup(model, size);
        self.focus_outline();
        self.menu(model, size);
        self.shortcuts(model, size);
        if let Some((message, _)) = &model.notice
            && self.action_area(Action::DismissNotice).is_none()
        {
            let units = message.chars().map(wrap_units).sum::<usize>();
            let width = (units as f32 * WRAP_UNIT + 42.0).clamp(160.0, size[0] - 24.0);
            let lines = wrap(message, width - 24.0);
            let height = 18.0 + 20.0 * lines.len() as f32;
            let gap = if !playing {
                17.0
            } else if height + 100.0 < body.h {
                46.0
            } else {
                7.0
            };
            let mut card = Rect::new((size[0] - width) * 0.5, body.bottom() - height - gap, width, height);
            // Pointer and touch changes have no keyboard focus to protect.
            // Prefer the settings heading to covering the rows the user just adjusted.
            if let Some(title) = settings_title {
                card.x = card.x.min(title.right() - width).max(12.0);
                card.y = (title.cy() - height * 0.5).max(body.y);
            }
            let pending = model
                .library
                .pending_difficulty()
                .map(|_| Action::Difficulty)
                .or_else(|| model.requested_layout().map(Action::Switch));
            // Keep output feedback visible while the notice explains what caused a fallback, and never cover an open
            // panel's controls.
            let reserved = popup
                .or(readings)
                .or_else(|| pending.and_then(|action| self.action_area(action)));
            let card = self.avoid_controls(card, body.y, size[1], reserved);
            // Hit testing runs front to back. The temporary overlay absorbs a
            // tap without adding an extra stop to keyboard navigation.
            self.hits.push(Hit {
                area: card,
                action: Action::DismissNotice,
            });
            // UI glyphs are batched after all panels. Omit labels behind this opaque overlay.
            self.scene.words.retain(|label| {
                let overlap = label.bounds.intersection(card);
                overlap.w == 0.0 || overlap.h == 0.0
            });
            self.scene.panel(card, 12.0, Paint::hex(0x171724));
            self.scene.panel(card, 12.0, Paint::hex(WHITE).fade(0.2).stroke(1.0));
            for (i, line) in lines.into_iter().enumerate() {
                let area = Rect::new(card.x + 12.0, card.y + 9.0 + 20.0 * i as f32, card.w - 24.0, 20.0);
                self.scene.label(area, line, 13.0, WHITE, 500, Align::Center);
            }
        }
        self.control_feedback(model, body.y);
        self.scene.flush();
        Ok(())
    }

    fn action_area(&self, action: Action) -> Option<Rect> {
        self.hits
            .iter()
            .chain(&self.disabled_focus)
            .find(|hit| hit.action == action)
            .map(|hit| hit.area)
    }

    fn avoid_controls(&self, mut card: Rect, top: f32, height: f32, reserved: Option<Rect>) -> Rect {
        const GAP: f32 = 6.0;
        let protected = |area: Rect| {
            let area = area.inset(-GAP, -GAP);
            (area.x < card.right() && area.right() > card.x).then_some(area)
        };
        let focus = self
            .focus
            .and_then(|action| self.action_area(action))
            .and_then(protected);
        let reserved = reserved.and_then(protected);
        let clears = |y: f32, area: Option<Rect>| area.is_none_or(|r| y + card.h <= r.y || y >= r.bottom());
        if clears(card.y, focus) && clears(card.y, reserved) {
            return card;
        }
        // A panel on the right leaves the notice room beside it, where the chart is drawn (D829), before the notice
        // has to move up or down past a panel that fills the window's height.
        if let Some(area) = reserved
            && clears(card.y, focus)
            && area.x - card.w >= 2.0 * GAP
        {
            let x = ((area.x - card.w) * 0.5).max(GAP);
            let beside = Rect { x, ..card };
            let still = |r: Rect| r.x < beside.right() && r.right() > beside.x && !clears(beside.y, Some(r));
            if !focus.is_some_and(still) {
                return beside;
            }
        }
        // Preserve keyboard focus first if the window is too short to avoid both.
        let choices = [
            Some(top + GAP),
            focus.map(|r| r.bottom()),
            reserved.map(|r| r.bottom()),
            Some(GAP),
            Some(height - card.h - GAP),
        ];
        let mut allowed = choices
            .into_iter()
            .flatten()
            .filter(|&y| y >= 0.0 && y + card.h <= height && clears(y, focus));
        if let Some(y) = allowed
            .clone()
            .find(|&y| clears(y, reserved))
            .or_else(|| allowed.next())
        {
            card.y = y;
        }
        card
    }

    /// Where the layout editor last drew `part`, to take hold of it.
    pub fn hud_box(&self, part: urg_client::hud::Part) -> Option<Rect> {
        self.hud_boxes[part as usize]
    }

    pub fn hit(&self, position: [f32; 2]) -> Option<Hit> {
        self.hits.iter().rev().find(|h| h.area.contains(position)).copied()
    }

    pub fn tab(&mut self, reverse: bool) {
        if let (Some(rows), Some(focus)) = (&self.library_rows, self.focus)
            && let Some(action) = rows.next(focus, reverse)
        {
            self.focus = Some(action);
            return;
        }
        let len = self.stops.len();
        if len == 0 {
            return;
        }
        let current = self.stops.iter().position(|&(action, _)| Some(action) == self.focus);
        let next = match (current, reverse) {
            (Some(i), true) => (i + len - 1) % len,
            (Some(i), false) => (i + 1) % len,
            (None, true) => len - 1,
            _ => 0,
        };
        self.focus = Some(self.stops[next].0);
    }

    fn tab_stop(&mut self, action: Action, shift: f32) {
        // The header and transport can lead to the same page. Only focus its first occurrence.
        if !self.stops.iter().any(|&(item, _)| item == action) {
            self.stops.push((action, shift));
        }
    }

    fn offscreen(&mut self, action: Action, row: Rect, top: f32, bottom: f32) {
        let shift = if row.y < top {
            row.y - top - 3.0
        } else {
            row.bottom() - bottom + 3.0
        };
        self.tab_stop(action, shift);
    }

    fn bind(&mut self, area: Rect, action: Action) {
        self.tab_stop(action, 0.0);
        self.pointer_target(area, action);
    }

    fn pointer_target(&mut self, area: Rect, action: Action) {
        self.hits.push(Hit { area, action });
    }

    fn focus_outline(&mut self) {
        let Some(action) = self.focus else { return };
        let Some(r) = self.action_area(action) else { return };
        // Draw above adjacent buttons. The inner stroke separates the accent
        // from a primary button or a selected level filled with the same color.
        let radius = if action == Action::Toggle { r.h * 0.5 } else { 9.0 };
        self.scene.panel(
            r.inset(-2.0, -2.0),
            radius + 2.0,
            Paint::hex(self.colors.accent).stroke(2.0),
        );
        self.scene.panel(r, radius, Paint::hex(self.colors.bg).stroke(2.0));
    }

    fn symbol(&mut self, r: Rect, icon: Icon, color: u32, action: Action) {
        self.scene.icon(icon, r.cx(), r.cy(), r.h.min(22.0), color);
        self.bind(r, action);
    }

    fn navigation(&mut self, model: &Model, area: Rect) {
        let c = self.colors;
        let tiny = area.w < 800.0;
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
            // As on the web player, each tab is as wide as its icon and name, and the open one is underlined in
            // the accent color, with its icon in that color too (D823).
            let text = title.chars().map(wrap_units).sum::<usize>() as f32 * WRAP_UNIT;
            let w = if tiny { 36.0 } else { 38.0 + text };
            let r = Rect::new(x, cy - 18.0, w, 36.0);
            let color = if active { c.text } else { c.muted };
            if active {
                let bar = if tiny { 6.0 } else { 5.0 };
                let under = Rect::new(r.x + bar, area.bottom() - 12.0, r.w - 2.0 * bar, 3.0);
                self.scene.panel(under, 1.5, Paint::hex(PINK));
            }
            let tint = if active { PINK } else { color };
            self.scene
                .icon(icon, x + if tiny { 18.0 } else { 14.0 }, cy, 18.0, tint);
            if !tiny {
                self.scene.label(
                    Rect::new(x + 30.0, r.y, w - 30.0, r.h),
                    title,
                    14.0,
                    color,
                    if active { 700 } else { 600 },
                    Align::Left,
                );
            }
            // Back still returns to the library when there is no preview. Only activating the tab opens a picker.
            let action = if page == Page::Player && model.song.is_none() {
                Action::OpenPreview
            } else {
                Action::Page(page)
            };
            self.bind(r, action);
            x += w + if tiny { 4.0 } else { 22.0 };
        }
        let opening = model.library.opening();
        let caption = if opening {
            model.t("正在打开…", "Opening…")
        } else {
            model.t("打开文件", "Open file")
        };
        // The icon and the words sit together, as on the web player (D823).
        let words = caption.chars().map(wrap_units).sum::<usize>() as f32 * WRAP_UNIT;
        let width = if tiny { 42.0 } else { 58.0 + words };
        let open = Rect::new(area.right() - pad - width, cy - 18.0, width, 36.0);
        let gap = if tiny { 43.0 } else { 52.0 };
        let preferences = Rect::new(open.x - gap, cy - 19.0, 38.0, 38.0);
        // The heart sits beside the song's title on the stage, since it acts on that song (D823).
        self.symbol(preferences, Icon::Settings, c.text, Action::Page(Page::Settings));
        self.scene
            .panel(open, 10.0, Paint::hex(if opening { MINT } else { PINK }));
        let icon = if opening { Icon::Loop } else { Icon::Folder };
        let icon_x = if tiny { open.cx() } else { open.x + 24.0 };
        self.scene.icon(icon, icon_x, cy, 19.0, INK);
        if !tiny {
            self.scene.label(
                Rect::new(open.x + 42.0, open.y, words + 8.0, open.h),
                caption,
                14.0,
                INK,
                700,
                Align::Left,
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

const WRAP_UNIT: f32 = 7.9;

fn wrap_units(ch: char) -> usize {
    if ch.is_ascii() { 1 } else { 2 }
}

fn wrap(value: &str, width: f32) -> Vec<String> {
    let limit = (width / WRAP_UNIT).max(4.0) as usize;
    // Prefer whitespace and Chinese clause boundaries. Do not introduce a space
    // where two clauses still fit on one line. Long paths wrap by character.
    let mut line = String::new();
    let mut used = 0;
    let mut out = Vec::new();
    let parts = value
        .split_whitespace()
        .flat_map(|word| word.split_inclusive(['。', '？', '，', '、']).enumerate());
    for (index, word) in parts {
        let space = index == 0 && used != 0;
        let length: usize = word.chars().map(wrap_units).take(limit + 1).sum();
        if used != 0 && used + usize::from(space) + length > limit && length <= limit {
            if out.len() == 3 {
                line.push('…');
                break;
            }
            out.push(std::mem::take(&mut line));
            used = 0;
        }
        if space && used != 0 && used < limit {
            line.push(' ');
            used += 1;
        }
        let mut chars = word.chars().filter(|ch| !ch.is_control()).peekable();
        while let Some(ch) = chars.next() {
            // Keep closing punctuation in Chinese prompts with the preceding character.
            let closing = chars.peek().is_some_and(|&next| "。？，、》）”".contains(next));
            let needed = wrap_units(ch) + if closing { 2 } else { 0 };
            if used + needed > limit {
                if out.len() == 3 {
                    line.push('…');
                    out.push(line);
                    return out;
                }
                out.push(std::mem::take(&mut line));
                used = 0;
            }
            line.push(ch);
            used += wrap_units(ch);
        }
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}
