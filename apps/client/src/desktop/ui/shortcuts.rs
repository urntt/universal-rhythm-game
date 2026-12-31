//! The list of keyboard shortcuts over the player (D823), as the web player's Shortcuts panel shows it.

use super::*;

const EDGE: f32 = 16.0;
const HEAD: f32 = 52.0;
const COLUMN: f32 = 320.0;

/// The player's shortcuts, as `keys.rs` binds them, each with what it does in both languages.
fn entries() -> Vec<(&'static str, &'static str, String)> {
    let command = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" };
    let mut list: Vec<(&'static str, &'static str, String)> = [
        ("播放或暂停", "Play or pause", "Space"),
        ("回到开头", "Start", "Home"),
        ("跳到结尾", "Go to end", "End"),
        ("按所选单位步进", "Selected step size", "← →"),
        ("按帧步进", "Step frames", ", ."),
        ("缩放时间轴", "Zoom timeline", "Z"),
        ("切换视图", "Switch layout", "V"),
        ("设置或清除循环", "Loop A / B / Off", "L"),
        ("切换书签", "Toggle bookmark", "B"),
        ("跳到下一个书签", "Next bookmark", "Shift + B"),
        ("下一档播放倍速", "Next playback speed", "R"),
        ("调快当前视图的流速", "Faster notes in this view", "S"),
        ("下一个难度", "Next difficulty", "D"),
        ("下一个步进单位", "Next step size", "U"),
        ("按住 Shift 反向", "Hold Shift to go back", "Shift"),
        ("全屏", "Fullscreen", "F / F11"),
        ("音量和同步", "Mixer & sync", "M"),
        ("转换", "Convert", "C"),
    ]
    .into_iter()
    .map(|(zh, en, key)| (zh, en, key.to_owned()))
    .collect();
    list.extend([
        ("打开文件", "Open file", format!("{command} + O")),
        ("打开文件夹", "Open folder", format!("{command} + Shift + O")),
        ("收藏", "Favorite", format!("{command} + D")),
        ("关闭这个列表", "Close this list", "Esc".to_owned()),
    ]);
    list
}

/// `rgb` under the shade around the card: black at 45%.
pub(super) fn dim(rgb: u32) -> u32 {
    let channel = |shift: u32| (((rgb >> shift) & 0xff) as f32 * 0.55).round() as u32;
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

impl Ui {
    /// Draw the list over the page while it is open. A click outside the card, on its close button or Esc hides it.
    pub(super) fn shortcuts(&mut self, model: &Model, size: [f32; 2]) {
        if !model.shortcuts || model.page != Page::Player {
            return;
        }
        let c = self.colors;
        let list = entries();
        let columns = if size[0] >= 2.0 * COLUMN + 3.0 * EDGE + 40.0 {
            2
        } else {
            1
        };
        let per_column = list.len().div_ceil(columns);
        let room = size[1] - 2.0 * EDGE - HEAD - 12.0;
        let row = (room / per_column as f32).clamp(20.0, 36.0);
        let width = (columns as f32 * COLUMN + (columns + 1) as f32 * EDGE).min(size[0] - 2.0 * EDGE);
        let height = HEAD + per_column as f32 * row + 12.0;
        let card = Rect::new(
            (size[0] - width) * 0.5,
            ((size[1] - height) * 0.5).max(EDGE),
            width,
            height,
        );
        self.hits.push(Hit {
            area: Rect::new(0.0, 0.0, size[0], size[1]),
            action: Action::Shortcuts,
        });
        // A click on the card itself does nothing.
        self.hits.push(Hit {
            area: card,
            action: Action::CloseMenu,
        });
        self.scene.words.retain(|label| {
            let overlap = label.bounds.intersection(card);
            overlap.w == 0.0 || overlap.h == 0.0
        });
        // Glyphs are drawn after every panel, so the words around the card are dimmed as the shade dims the rest.
        for label in &mut self.scene.words {
            label.color = dim(label.color);
        }
        self.scene.panel(
            Rect::new(0.0, 0.0, size[0], size[1]),
            0.0,
            Paint::hex(0x000000).fade(0.45),
        );
        self.scene.panel(card, 16.0, Paint::hex(c.raised));
        self.scene.panel(card, 16.0, Paint::hex(c.muted).fade(0.3).stroke(1.0));
        let heading = Rect::new(card.x + 22.0, card.y, card.w - 80.0, HEAD);
        self.scene
            .label(heading, model.t("快捷键", "Shortcuts"), 17.0, c.text, 800, Align::Left);
        let close = Rect::new(card.right() - 48.0, card.y + 8.0, 36.0, 36.0);
        self.symbol(close, Icon::Clear, c.text, Action::Shortcuts);
        let line = Rect::new(card.x, card.y + HEAD, card.w, 1.0);
        self.scene.panel(line, 0.0, Paint::hex(c.muted).fade(0.25));
        let inner = (card.w - (columns + 1) as f32 * EDGE) / columns as f32;
        let size_text = if row < 28.0 { 12.0 } else { 13.0 };
        for (index, (zh, en, key)) in list.into_iter().enumerate() {
            let (column, place) = (index / per_column, index % per_column);
            let x = card.x + EDGE + column as f32 * (inner + EDGE);
            let r = Rect::new(x, card.y + HEAD + 6.0 + place as f32 * row, inner, row);
            let chip_w = key.chars().map(wrap_units).sum::<usize>() as f32 * WRAP_UNIT + 16.0;
            let chip = Rect::new(r.right() - chip_w, r.cy() - 11.0, chip_w, 22.0);
            self.scene.panel(chip, 6.0, Paint::hex(c.surface));
            self.scene.label(chip, key, 12.0, c.text, 700, Align::Center);
            let label = Rect::new(r.x, r.y, r.w - chip_w - 8.0, r.h);
            self.scene
                .label(label, model.t(zh, en), size_text, c.text, 500, Align::Left);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shortcut_in_the_list_is_bound() {
        // Each listed key, pressed on the player, does something, so the list never names a dead key.
        use winit::keyboard::{KeyCode, ModifiersState};
        let bound = |code, modifiers| crate::keys::shortcut(code, modifiers, Page::Player, None, true, false).is_some();
        let none = ModifiersState::empty();
        for code in [
            KeyCode::Space,
            KeyCode::Home,
            KeyCode::End,
            KeyCode::ArrowLeft,
            KeyCode::Comma,
            KeyCode::KeyZ,
            KeyCode::KeyV,
            KeyCode::KeyL,
            KeyCode::KeyB,
            KeyCode::KeyR,
            KeyCode::KeyS,
            KeyCode::KeyD,
            KeyCode::KeyU,
            KeyCode::KeyF,
            KeyCode::F11,
            KeyCode::KeyM,
            KeyCode::KeyC,
        ] {
            assert!(bound(code, none), "{code:?}");
        }
        assert!(bound(KeyCode::KeyB, ModifiersState::SHIFT));
        for code in [KeyCode::KeyO, KeyCode::KeyD] {
            assert!(bound(code, ModifiersState::CONTROL), "{code:?}");
        }
        assert!(bound(KeyCode::KeyO, ModifiersState::CONTROL | ModifiersState::SHIFT));
        assert_eq!(entries().len(), 22);
    }
}
