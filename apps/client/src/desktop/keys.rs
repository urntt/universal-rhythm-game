//! Physical key bindings shared by the desktop window and its input tests.

use winit::keyboard::{KeyCode, ModifiersState};

use crate::Field;
use crate::convert::Command;
use crate::library::Command as Browse;
use crate::model::{Action, Page, Popup};

pub fn shortcut(
    code: KeyCode,
    modifiers: ModifiersState,
    page: Page,
    focus: Option<Action>,
    ring: bool,
    repeat: bool,
) -> Option<(Action, bool)> {
    use KeyCode::*;

    let reverse = modifiers.shift_key();
    if modifiers.alt_key() {
        return None;
    }
    if modifiers.control_key() || modifiers.super_key() {
        return match (code, page, repeat) {
            // With Shift it opens a folder (D820).
            (KeyO, _, false) => Some((Action::Open, reverse)),
            (KeyF, Page::Library, false) => Some((Action::Browse(Browse::Search), false)),
            (KeyD, Page::Player, false) => Some((Action::Favorite, false)),
            (KeyF, Page::Diagnostics, false) => Some((
                Action::Log(crate::diagnostics::Command::Edit(crate::diagnostics::Field::Search)),
                false,
            )),
            _ => None,
        };
    }
    if matches!(code, ArrowLeft | ArrowRight)
        && matches!(
            focus,
            Some(
                Action::Adjust(_)
                    | Action::Tune(_)
                    | Action::Convert(Command::Change(_) | Command::Browse(_) | Command::Back(_))
                    | Action::Browse(Browse::Filter | Browse::Order)
            )
        )
    {
        return Some((focus?, code == ArrowLeft));
    }
    if repeat && !matches!(code, ArrowLeft | ArrowRight | Comma | Period) {
        return None;
    }
    let action = match code {
        F11 => Action::Fullscreen,
        Enter | NumpadEnter => focus?,
        Space if focus.is_some() && !matches!(focus, Some(Action::Seek)) => focus?,
        // On the player M opens the mixer, as on the web (D826); elsewhere it opens the settings.
        KeyM if page == Page::Player => Action::Popup(Popup::Mixer),
        KeyM if page != Page::Settings => Action::Page(Page::Settings),
        KeyB if page == Page::Settings => Action::Page(Page::Backups),
        KeyK if page == Page::Settings => Action::Page(Page::Calibration),
        KeyL if page == Page::Settings => Action::Page(Page::Diagnostics),
        KeyC if page != Page::Convert => Action::Page(Page::Convert),
        _ if page != Page::Player => return None,
        Space => Action::Toggle,
        ArrowLeft => Action::Step(-1),
        ArrowRight => Action::Step(1),
        Comma => Action::Frame(-1),
        Period => Action::Frame(1),
        KeyL => Action::Loop,
        KeyB if reverse => Action::NextMark,
        KeyB => Action::Mark,
        KeyV => Action::Switch(if ring { Field::Lines } else { Field::Ring }),
        KeyD => Action::Difficulty,
        KeyU => Action::Unit,
        KeyR => Action::Speed,
        KeyS => Action::Scroll,
        KeyZ => Action::Zoom,
        KeyF => Action::Fullscreen,
        Home => Action::Start,
        End => Action::End,
        _ => return None,
    };
    Some((action, reverse))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Setting;

    #[test]
    fn keyboard_respects_page_focus_and_repeat() {
        let plain = ModifiersState::empty();
        let settings = Some(Action::Adjust(Setting::Offset));
        let player = Page::Player;
        let press = |code, page, focus, repeat| shortcut(code, plain, page, focus, true, repeat);
        assert_eq!(press(KeyCode::Space, Page::Library, None, false), None);
        assert_eq!(press(KeyCode::KeyL, player, None, true), None);
        assert_eq!(
            press(KeyCode::KeyV, player, None, false),
            Some((Action::Switch(Field::Lines), false))
        );
        assert_eq!(
            press(KeyCode::Period, player, None, true),
            Some((Action::Frame(1), false))
        );
        assert_eq!(
            press(KeyCode::ArrowLeft, Page::Settings, settings, true),
            settings.map(|s| (s, true))
        );
        assert_eq!(
            press(KeyCode::Space, player, Some(Action::Seek), false),
            Some((Action::Toggle, false))
        );
        let next = shortcut(KeyCode::KeyB, ModifiersState::SHIFT, player, None, false, false);
        assert_eq!(next, Some((Action::NextMark, true)));
        for modifier in [ModifiersState::CONTROL, ModifiersState::SUPER] {
            assert_eq!(
                shortcut(KeyCode::KeyO, modifier, player, None, false, false),
                Some((Action::Open, false))
            );
            assert_eq!(
                shortcut(
                    KeyCode::KeyO,
                    modifier | ModifiersState::SHIFT,
                    player,
                    None,
                    false,
                    false
                ),
                Some((Action::Open, true))
            );
            assert_eq!(shortcut(KeyCode::KeyS, modifier, player, None, false, false), None);
        }
    }
}
