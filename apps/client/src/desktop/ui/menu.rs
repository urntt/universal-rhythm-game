//! The open drop-down list (D794).

use super::*;

const ROW: f32 = 32.0;
const SMALLEST_ROW: f32 = 22.0;
const PAD: f32 = 6.0;
const EDGE: f32 = 8.0;
const TITLE: f32 = 26.0;

impl Ui {
    /// Draw the open list over the page, under the button that opened it, or above when it fits only there.
    /// Everything else is covered by a layer that closes it, so a click outside does nothing else.
    pub(super) fn menu(&mut self, model: &mut Model, size: [f32; 2]) {
        let Some(menu) = model.menu else { return };
        let (Some(anchor), Some((names, current))) = (self.action_area(menu.owner), model.menu_choices(menu.owner))
        else {
            // The button left the page, such as after a resize. Its list goes with it.
            model.menu = None;
            return;
        };
        let text_width = |name: &String| name.chars().map(wrap_units).sum::<usize>() as f32 * WRAP_UNIT;
        let width = names
            .iter()
            .map(|name| text_width(name) + 48.0)
            .fold(anchor.w.max(120.0), f32::max)
            .min(size[0] - 2.0 * EDGE);
        let below = size[1] - anchor.bottom() - EDGE - 4.0;
        let above = anchor.y - EDGE - 4.0;
        let title = model.menu_title(menu.owner);
        let top = if title.is_empty() { 0.0 } else { TITLE };
        // Keep long lists reachable by pointer, touch and keyboard, even on the minimum window.
        let capacity = ((above.max(below) - 2.0 * PAD - top) / SMALLEST_ROW).floor().max(3.0) as usize;
        let paged = names.len() > capacity;
        let slots = names.len().min(capacity);
        let visible = if paged { slots - 2 } else { slots };
        let cursor = if menu.selected < names.len() { menu.selected } else { 0 };
        let first = cursor.saturating_sub(visible / 2).min(names.len() - visible);
        let count = slots as f32;
        let wanted = count * ROW + 2.0 * PAD + top;
        let (row, y) = if wanted <= below {
            (ROW, anchor.bottom() + 4.0)
        } else if wanted <= above {
            (ROW, anchor.y - 4.0 - wanted)
        } else {
            let room = below.max(above);
            let row = ((room - 2.0 * PAD - top) / count).max(SMALLEST_ROW);
            let height = count * row + 2.0 * PAD + top;
            let y = if below >= above {
                anchor.bottom() + 4.0
            } else {
                anchor.y - 4.0 - height
            };
            (row, y.max(EDGE))
        };
        let card = Rect::new(
            anchor.x.min(size[0] - EDGE - width).max(EDGE),
            y,
            width,
            count * row + 2.0 * PAD + top,
        );
        self.hits.push(Hit {
            area: Rect::new(0.0, 0.0, size[0], size[1]),
            action: Action::CloseMenu,
        });
        // Glyphs are drawn after every panel. Leave out those the list covers.
        self.scene.words.retain(|label| {
            let overlap = label.bounds.intersection(card);
            overlap.w == 0.0 || overlap.h == 0.0
        });
        let c = self.colors;
        self.scene
            .panel(card.inset(-1.0, -1.0), 11.0, Paint::hex(0x000000).fade(0.35));
        self.scene.panel(card, 10.0, Paint::hex(c.raised));
        self.scene.panel(card, 10.0, Paint::hex(c.muted).fade(0.3).stroke(1.0));
        let font = if row < 28.0 { 12.0 } else { 13.0 };
        if top > 0.0 {
            let heading = Rect::new(card.x + 14.0, card.y + PAD, card.w - 28.0, TITLE);
            self.scene.label(heading, title, 11.0, c.muted, 600, Align::Left);
        }
        if paged {
            let step = visible as isize;
            for (offset, amount, enabled, icon) in [
                (0, -step, first > 0, Icon::Left),
                (slots - 1, step, first + visible < names.len(), Icon::Right),
            ] {
                let area = Rect::new(
                    card.x + PAD,
                    card.y + PAD + top + row * offset as f32,
                    card.w - 2.0 * PAD,
                    row,
                );
                let color = if enabled { c.accent } else { c.muted };
                let label = if amount < 0 {
                    model.t("上一页", "Previous")
                } else {
                    model.t("下一页", "Next")
                };
                self.scene.icon(icon, area.x + 12.0, area.cy(), 12.0, color);
                self.scene
                    .label(area.inset(24.0, 0.0), label, 11.0, color, 600, Align::Left);
                if enabled {
                    self.hits.push(Hit {
                        area,
                        action: Action::MenuPage(amount),
                    });
                }
            }
        }
        for (i, name) in names.into_iter().enumerate().skip(first).take(visible) {
            let row_index = i - first + usize::from(paged);
            let r = Rect::new(
                card.x + PAD,
                card.y + PAD + top + row * row_index as f32,
                card.w - 2.0 * PAD,
                row,
            );
            if i == menu.selected {
                self.scene.panel(r, 7.0, Paint::hex(c.accent).fade(0.24));
            } else if self.mouse.is_some_and(|point| r.contains(point)) {
                self.scene.panel(r, 7.0, Paint::hex(c.text).fade(0.08));
            }
            let chosen = Some(i) == current;
            if chosen {
                self.scene.disc(r.x + 13.0, r.cy(), 3.5, Paint::hex(c.accent));
            }
            let text = Rect::new(r.x + 26.0, r.y, r.w - 32.0, r.h);
            let color = if chosen { c.text } else { c.muted };
            self.scene
                .name(text, name, font, color, if chosen { 700 } else { 500 }, Align::Left);
            self.hits.push(Hit {
                area: r,
                action: Action::Pick(i),
            });
        }
    }
}
