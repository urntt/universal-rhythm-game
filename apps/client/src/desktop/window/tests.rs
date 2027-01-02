//! Exercise actual app routing without creating a window or opening an OS dialog.

#[cfg(target_os = "linux")]
mod clipboard;
mod convert;
mod difficulty;
mod editing;
mod hud;
mod layout;
mod menu;
#[cfg(any(target_os = "linux", windows))]
mod native;
mod navigation;
mod opening;
mod output;
#[cfg(target_os = "linux")]
mod playback;
mod popup;
mod queued;
mod quiet;
mod samples;
mod selection;
mod shortcuts;
mod sync;

use anyhow::Context;
use clap::Parser;
use winit::event::TouchPhase::{Cancelled, Ended, Moved, Started};

use super::*;
use crate::Options;
use urg_client::audio::UnderrunCounts;

const SMALL: [f32; 2] = [320.0, 280.0];

fn settings() -> Result<App> {
    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--language", "en"])?)?;
    model.apply(Action::Page(Page::Settings), false, None)?;
    let mut app = App::new(model, [320, 280]);
    app.ui.render(&mut app.model, SMALL)?;
    Ok(app)
}

fn control(app: &App, action: Action) -> Result<Hit> {
    app.ui
        .hits
        .iter()
        .find(|h| h.action == action)
        .copied()
        .context("visible control")
}

fn center(app: &App, key: Setting) -> Result<[f32; 2]> {
    let rect = control(app, Action::Adjust(key))?.area;
    Ok([rect.cx(), rect.cy()])
}

/// Where the chart was drawn in the last frame.
fn stage(app: &App) -> Result<crate::scene::Rect> {
    app.ui.scene.stage_area().context("stage")
}

/// Types `text` one character at a time, as a keyboard sends it.
fn type_in(app: &mut App, text: &str) {
    for c in text.chars() {
        let value = c.to_string();
        app.keyboard(KeyCode::KeyA, Some(&value), false);
    }
}

#[test]
fn a_combined_media_notice_fits_above_the_smallest_transport() -> Result<()> {
    let model = Model::new(&Options::try_parse_from(["urg-player", "--demo", "adx"])?)?;
    let mut app = App::new(model, [320, 280]);
    for message in [
        concat!(
            "Music unavailable. Chart preview still works. Artwork unavailable. ",
            "Unknown video container. Using a static background.",
        ),
        "音乐不可用，仍可看谱。曲绘不可用。视频容器无法识别，改用静态背景",
    ] {
        app.model.tell(message);
        app.ui.render(&mut app.model, SMALL)?;
        let words = &app.ui.scene.words;
        let first = words
            .iter()
            .position(|w| message.starts_with(&w.value))
            .context("first line")?;
        let lines = &words[first..];
        assert!((2..=4).contains(&lines.len()));
        let joined = lines.iter().map(|s| s.value.as_str()).collect::<String>();
        assert_eq!(joined.replace(' ', ""), message.replace(' ', ""));
        assert!(lines.iter().all(|s| s.area.y >= 0.0 && s.area.bottom() < 194.0));
        assert!(lines.windows(2).all(|pair| pair[0].area.bottom() <= pair[1].area.y));
        for word in &words[..first] {
            for line in lines {
                let overlap = word.bounds.intersection(line.area);
                assert_eq!(overlap.w * overlap.h, 0.0, "obscured label: {}", word.value);
            }
        }
    }
    Ok(())
}

#[test]
fn dragging_up_from_a_button_scrolls_without_activating_it() -> Result<()> {
    let mut app = settings()?;
    let [x, y] = center(&app, Setting::Theme)?;
    app.touch(1, Started, [x, y]);
    app.touch(1, Moved, [x, y - 50.0]);
    app.touch(1, Ended, [x, y - 72.0]);
    assert_eq!(app.model.settings_scroll, 72.0);
    assert!(!app.model.settings.light);
    Ok(())
}

#[test]
fn tap_commits_only_on_release_and_only_for_the_first_finger() -> Result<()> {
    let mut app = settings()?;
    let pos = center(&app, Setting::Theme)?;
    app.touch(1, Started, pos);
    app.touch(2, Started, pos);
    app.touch(2, Ended, pos);
    assert!(app.model.menu.is_none());
    app.touch(1, Ended, [pos[0] + 2.0, pos[1] - 3.0]);
    assert!(app.model.menu.is_some());
    assert!(app.ui.mouse.is_none());
    Ok(())
}

#[test]
fn cancelled_or_interrupted_contact_never_activates_a_button() -> Result<()> {
    let mut app = settings()?;
    let pos = center(&app, Setting::Theme)?;
    app.touch(5, Started, pos);
    app.touch(5, Cancelled, pos);
    assert!(!app.model.settings.light);
    app.touch(6, Started, pos);
    app.interrupted();
    app.touch(6, Ended, pos);
    assert!(!app.model.settings.light);
    Ok(())
}

#[test]
fn tab_reveals_offscreen_settings_in_both_directions() -> Result<()> {
    let mut app = settings()?;
    for reverse in [false, true] {
        app.modifiers = if reverse {
            ModifiersState::SHIFT
        } else {
            ModifiersState::empty()
        };
        let mut visited = Vec::new();
        app.ui.focus = None;
        // Walk the actual cycle. The available settings depend on the player and the open chart.
        loop {
            app.key(KeyCode::Tab, false);
            app.ui.render(&mut app.model, SMALL)?;
            let focus = app.ui.focus.context("focus")?;
            control(&app, focus)?;
            if visited.contains(&focus) {
                break;
            }
            visited.push(focus);
        }
        assert!(visited.contains(&Action::Adjust(Setting::Density)));
        assert!(visited.contains(&Action::Adjust(Setting::RingGrade)));
        assert!(visited.contains(&Action::Adjust(Setting::LineGrade)));
        assert!(visited.contains(&Action::Adjust(Setting::Language)));
    }
    Ok(())
}

fn settings_at_music_volume() -> Result<App> {
    let mut app = settings()?;
    app.ui.focus = Some(Action::Adjust(Setting::Music));
    app.ui.render(&mut app.model, SMALL)?;
    app.ui.focus = None;
    Ok(app)
}

#[test]
fn vertical_motion_over_a_slider_does_not_change_the_volume() -> Result<()> {
    let mut app = settings_at_music_volume()?;
    let scroll = app.model.settings_scroll;
    let [x, y] = center(&app, Setting::Music)?;
    let volume = app.model.settings.controls.music;
    app.touch(1, Started, [x, y]);
    app.touch(1, Moved, [x - 2.0, y - 20.0]);
    app.touch(1, Ended, [x + 8.0, y - 35.0]);
    assert_eq!(app.model.settings_scroll, scroll + 35.0);
    assert_eq!(app.model.settings.controls.music, volume);
    Ok(())
}

#[test]
fn a_horizontal_drag_captures_the_slider_until_release() -> Result<()> {
    let mut app = settings_at_music_volume()?;
    let scroll = app.model.settings_scroll;
    let hit = control(&app, Action::Adjust(Setting::Music))?;
    let [x, y] = center(&app, Setting::Music)?;
    app.touch(1, Started, [x, y]);
    app.touch(1, Moved, [hit.area.x - 10.0, y]);
    assert_eq!(app.model.settings.controls.music, 0.0);
    app.touch(1, Ended, [hit.area.right() + 20.0, y + 90.0]);
    assert_eq!(app.model.settings.controls.music, 1.0);
    assert_eq!(app.model.settings_scroll, scroll);
    app.touch(2, Started, [x, y]);
    app.touch(2, Ended, [x, y]);
    assert_eq!(app.model.settings.controls.music, 0.5);
    Ok(())
}

#[test]
fn a_swipe_that_returns_to_its_start_is_not_a_tap() -> Result<()> {
    let mut app = settings()?;
    let [x, y] = center(&app, Setting::Theme)?;
    app.touch(1, Started, [x, y]);
    app.touch(1, Moved, [x, y - 22.0]);
    app.touch(1, Ended, [x, y]);
    assert_eq!(app.model.settings_scroll, 0.0);
    app.touch(2, Started, [x, y]);
    app.touch(2, Moved, [x + 50.0, y]);
    app.touch(2, Ended, [x, y]);
    assert!(!app.model.settings.light);
    Ok(())
}

#[test]
fn a_tap_cannot_activate_a_replacement_button() -> Result<()> {
    let mut app = settings()?;
    let pos = center(&app, Setting::Theme)?;
    app.touch(1, Started, pos);
    app.model.settings_scroll = 48.0;
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(
        app.ui.hit(pos).map(|h| h.action),
        Some(Action::Adjust(Setting::ReduceMotion))
    );
    let motion = app.model.settings.reduce_motion;
    app.touch(1, Ended, pos);
    assert_eq!(app.model.settings.reduce_motion, motion);
    assert!(!app.model.settings.light);
    Ok(())
}

#[test]
fn the_keyboard_can_reach_both_scroll_extremes() -> Result<()> {
    let mut app = settings()?;
    app.key(KeyCode::End, false);
    assert_eq!(app.model.settings_scroll, app.ui.scroll_limit);
    app.key(KeyCode::Home, false);
    assert_eq!(app.model.settings_scroll, 0.0);
    Ok(())
}

#[test]
fn resuming_and_dragging_use_separate_stable_targets_on_a_narrow_screen() -> Result<()> {
    let model = Model::new(&Options::try_parse_from(["urg-player", "--demo", "adx"])?)?;
    let mut app = App::new(model, [320, 480]);
    app.model.library.checkpoint(Some(42.0))?;
    let render = |app: &mut App| -> Result<_> {
        app.ui.seeking = app.finger.as_ref().is_some_and(Finger::seeking);
        app.ui.render(&mut app.model, [320.0, 480.0])?;
        Ok(control(app, Action::Seek)?.area)
    };
    let timeline = render(&mut app)?;
    let resume = control(&app, Action::Resume)?.area;
    assert!(resume.right() <= timeline.x && timeline.w > 40.0);
    app.touch(1, Started, [timeline.cx(), timeline.cy()]);
    assert_eq!(app.model.resume_position(), None);
    let dragging = render(&mut app)?;
    assert_eq!((dragging.x, dragging.w), (timeline.x, timeline.w));
    app.touch(1, Ended, [timeline.cx(), timeline.cy()]);
    assert!(render(&mut app)?.w > timeline.w);
    assert!(control(&app, Action::Resume).is_err());
    Ok(())
}

#[test]
fn a_scrub_is_live_from_first_contact_and_never_switches_controls() -> Result<()> {
    let model = Model::new(&Options::try_parse_from(["urg-player", "--demo", "adx"])?)?;
    let mut app = App::new(model, [800, 500]);
    app.ui.render(&mut app.model, [800.0, 500.0])?;
    let timeline = control(&app, Action::Seek)?.area;
    let at = |app: &App| -> Result<f64> {
        Ok(app
            .model
            .song
            .as_ref()
            .context("song")?
            .player
            .transport()
            .position(app.model.audible())
            .position)
    };
    let [start, end] = app.model.timeline;
    app.touch(1, Started, [timeline.cx(), timeline.cy()]);
    assert!((at(&app)? - (start + end) / 2.0).abs() < 0.001);
    app.touch(1, Moved, [timeline.x - 25.0, timeline.cy() - 80.0]);
    assert_eq!(at(&app)?, start);
    app.touch(1, Ended, [timeline.right() + 25.0, 0.0]);
    assert_eq!(at(&app)?, end);
    assert_eq!(app.model.page, Page::Player);
    assert!(!app.model.is_playing());
    Ok(())
}

#[test]
fn a_vertical_swipe_can_start_in_the_converter() -> Result<()> {
    let model = Model::new(&Options::try_parse_from(["urg-player", "--convert"])?)?;
    let mut app = App::new(model, [320, 280]);
    app.ui.render(&mut app.model, SMALL)?;
    let pos = [120.0, 230.0];
    app.touch(7, Started, pos);
    app.touch(7, Ended, [pos[0], pos[1] - 65.0]);
    assert_eq!(app.model.studio.scroll, 65.0);
    assert!(app.model.studio.task().is_none());
    assert!(app.model.studio.input.is_none());
    Ok(())
}

fn library() -> Result<App> {
    let model = Model::new(&Options::try_parse_from(["urg-player", "--language", "en"])?)?;
    let mut app = App::new(model, [320, 280]);
    app.ui.render(&mut app.model, SMALL)?;
    Ok(app)
}

#[test]
fn notices_leave_the_keyboard_selection_readable() -> Result<()> {
    let mut app = library()?;
    app.model.tell("Music unavailable. Chart preview still works.");
    let mut checked = 0;
    for _ in 0..24 {
        app.key(KeyCode::Tab, false);
        app.ui.render(&mut app.model, SMALL)?;
        let Some(action @ Action::Browse(Browse::Pick(card, level))) = app.ui.focus else {
            continue;
        };
        let cell = control(&app, action)?.area;
        let entry = &app.model.library.entries[card];
        let difficulty = &entry.card.levels[level];
        let name = [&difficulty.name, &difficulty.level, &entry.ids[level]]
            .into_iter()
            .find(|s| !s.is_empty())
            .context("difficulty label")?;
        assert!(
            app.ui
                .scene
                .words
                .iter()
                .any(|word| word.value == *name && cell.contains([word.area.cx(), word.area.cy()])),
            "hidden difficulty {name}"
        );
        checked += 1;
    }
    assert!(checked >= 6);
    Ok(())
}

#[test]
fn a_notice_does_not_jump_over_a_tapped_keyboard_selection_before_release() -> Result<()> {
    let mut app = library()?;
    let at = [SMALL[0] * 0.5, SMALL[1] - 36.0];
    let action = app.ui.hit(at).context("difficulty")?.action;
    assert!(matches!(action, Action::Browse(Browse::Pick(..))));
    app.ui.focus = Some(action);
    app.model.tell("Music unavailable. Chart preview still works.");
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.hit(at).map(|hit| hit.action), Some(action));
    app.touch(4, Started, at);
    app.ui.render(&mut app.model, SMALL)?;
    app.touch(4, Ended, at);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.ui.focus, None);
    Ok(())
}

#[test]
fn pressing_a_notice_never_opens_the_chart_underneath() -> Result<()> {
    for touch in [false, true] {
        let mut app = library()?;
        app.model.tell("Music unavailable. Chart preview still works.");
        app.ui.render(&mut app.model, SMALL)?;
        let card = control(&app, Action::DismissNotice)?.area;
        let at = [card.cx(), card.cy()];
        if touch {
            app.touch(3, Started, at);
            app.ui.render(&mut app.model, SMALL)?;
            app.touch(3, Ended, at);
        } else {
            app.ui.mouse = Some(at);
            app.press(false);
        }
        assert_eq!(app.model.page, Page::Library);
        assert!(app.model.notice.is_none());
        app.ui.render(&mut app.model, SMALL)?;
        assert!(matches!(
            app.ui.hit(at).map(|hit| hit.action),
            Some(Action::Browse(Browse::Pick(..)))
        ));
    }
    Ok(())
}

#[test]
fn a_small_library_reveals_all_difficulties_by_keyboard() -> Result<()> {
    let mut app = library()?;
    let mut levels = Vec::new();
    assert!(
        app.ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, Action::Browse(Browse::Pick(..))))
    );
    for _ in 0..26 {
        app.keyboard(KeyCode::Tab, None, false);
        app.ui.render(&mut app.model, SMALL)?;
        let Some(action @ Action::Browse(Browse::Pick(card, i))) = app.ui.focus else {
            continue;
        };
        if levels.contains(&(card, i)) {
            break;
        }
        let hit = app
            .ui
            .hits
            .iter()
            .find(|hit| hit.action == action)
            .context("missing focused level")?;
        assert!(hit.area.y >= 130.0);
        assert!(hit.area.bottom() <= SMALL[1]);
        levels.push((card, i));
    }
    assert_eq!(levels.len(), 6);
    assert!(app.model.library.browser.scroll > 0.0);
    Ok(())
}

#[test]
fn returning_to_the_library_follows_the_keyboard_pick_across_reordering() -> Result<()> {
    let mut app = library()?;
    let card = app
        .model
        .library
        .entries
        .iter()
        .position(|e| e.ids.len() > 1)
        .context("ADX")?;
    let level = app.model.library.entries[card].ids.len() - 1;
    let pick = Action::Browse(Browse::Pick(card, level));
    for _ in 0..26 {
        app.key(KeyCode::Tab, false);
        app.ui.render(&mut app.model, SMALL)?;
        if app.ui.focus == Some(pick) {
            break;
        }
    }
    assert_eq!(app.ui.focus, Some(pick));
    app.key(KeyCode::Enter, false);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    assert_eq!(app.ui.focus, None);
    app.key(KeyCode::KeyD, false);
    drain(&mut app);
    let library = &mut app.model.library;
    assert_ne!(
        library.active().context("active")?.selected,
        library.entries[card].ids[level]
    );
    let package = library.entries[card].card.id.clone();
    let mut entries = library.entries.clone();
    entries.reverse();
    library.restored(entries, None)?;
    library.browser.scroll = 0.0;
    app.key(KeyCode::Escape, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.model.page, Page::Library);
    let moved = app
        .model
        .library
        .entries
        .iter()
        .position(|entry| entry.card.id == package)
        .context("restored ADX")?;
    assert_ne!(card, moved);
    let returned = Action::Browse(Browse::Pick(moved, level));
    assert_eq!(app.ui.focus, Some(returned));
    let hit = control(&app, returned)?;
    assert!(hit.area.y >= 130.0 && hit.area.bottom() <= SMALL[1]);
    let point = [hit.area.cx(), hit.area.cy()];
    app.touch(1, Started, point);
    app.touch(1, Ended, point);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Library);
    assert_eq!(app.ui.focus, None);
    Ok(())
}

fn drain(app: &mut App) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.model.library.busy() {
        app.poll_model();
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}

#[test]
fn a_background_keyboard_pick_returns_to_search_if_the_favorite_disappears() -> Result<()> {
    let root = tempfile::tempdir()?;
    let chart = root.path().join("maidata.txt");
    std::fs::write(&chart, b"&title=Orbit\n&artist=Local\n&inote_5=(120){4}1,2,E\n")?;
    let mut options = Options::try_parse_from(["urg-player", "--language", "en"])?;
    options.data_dir = Some(root.path().join("profile"));
    {
        let mut source = App::new(Model::load(&options)?, [320, 280]);
        source.selected(&[chart]);
        drain(&mut source);
        source.dispatch(Action::Favorite, false, None);
        drain(&mut source);
        assert!(source.model.library.favorite());
    }
    let mut app = App::new(Model::load(&options)?, [320, 280]);
    app.dispatch(Action::Browse(Browse::Filter), false, None);
    assert_eq!(app.model.library.browser.hits.len(), 1);
    app.ui.render(&mut app.model, SMALL)?;
    app.modifiers = ModifiersState::SHIFT;
    app.key(KeyCode::Tab, false);
    app.modifiers = ModifiersState::empty();
    app.ui.render(&mut app.model, SMALL)?;
    let picked = app.ui.focus.context("focused difficulty")?;
    assert!(matches!(picked, Action::Browse(Browse::Pick(..))));
    app.key(KeyCode::Enter, false);
    assert!(app.model.library.busy());
    assert_eq!(app.model.page, Page::Library);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    assert_eq!(app.ui.focus, None);
    app.key(KeyCode::Escape, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.focus, Some(picked));
    control(&app, picked)?;
    app.key(KeyCode::Enter, false);
    drain(&mut app);
    app.modifiers = ModifiersState::CONTROL;
    app.key(KeyCode::KeyD, false);
    app.modifiers = ModifiersState::empty();
    assert!(!app.model.library.favorite());
    app.key(KeyCode::Escape, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.model.library.browser.hits.is_empty());
    assert_eq!(app.ui.focus, Some(Action::Browse(Browse::Search)));
    assert!(!app.model.library.browser.editing);
    Ok(())
}

#[test]
fn library_text_entry_handles_ime_before_shortcuts_and_searches_the_selected_package() -> Result<()> {
    let mut app = library()?;
    app.modifiers = ModifiersState::CONTROL;
    app.keyboard(KeyCode::KeyF, Some("f"), false);
    app.modifiers = ModifiersState::empty();
    assert!(app.model.library.browser.editing);
    app.keyboard(KeyCode::KeyC, Some("c"), false);
    app.keyboard(KeyCode::KeyM, Some("m"), false);
    app.keyboard(KeyCode::Space, Some(" "), false);
    assert_eq!(app.model.library.browser.text, "cm ");
    assert_eq!(app.model.page, Page::Library);
    app.ime(Ime::Preedit("谱面".into(), Some((0, 6))));
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.ui.scene.words.iter().any(|word| word.value == "cm [谱面]"));
    app.ime(Ime::Preedit("谱面".into(), Some((3, 3))));
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.ui.scene.words.iter().any(|word| word.value == "cm 谱│面"));
    app.keyboard(KeyCode::Enter, Some("\r"), false);
    app.keyboard(KeyCode::Backspace, None, false);
    assert_eq!(app.model.library.browser.text, "cm ");
    app.ime(Ime::Commit("谱🌙".into()));
    app.keyboard(KeyCode::Backspace, None, true);
    assert_eq!(app.model.library.browser.text, "cm 谱");
    app.modifiers = ModifiersState::SUPER;
    app.keyboard(KeyCode::Backspace, None, false);
    app.modifiers = ModifiersState::empty();
    app.ime(Ime::Commit("ＵＮＡＲＹ master".into()));
    assert_eq!(app.model.library.browser.hits.len(), 1);
    app.keyboard(KeyCode::Enter, Some("\r"), false);
    assert!(!app.model.library.browser.editing);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    assert_eq!(app.model.song.as_ref().context("song")?.player.id(), "remaster");
    app.key(KeyCode::Escape, false);
    app.ui.render(&mut app.model, SMALL)?;
    let Some(Action::Browse(Browse::Pick(card, level))) = app.ui.focus else {
        anyhow::bail!("the matching level should be focused");
    };
    assert_eq!(app.model.library.pick(card, level)?.1, "remaster");
    assert!(!app.model.library.browser.editing);
    Ok(())
}

#[test]
fn library_selection_edits_a_whole_grapheme_and_waits_for_commit() -> Result<()> {
    let mut app = library()?;
    app.dispatch(Action::Browse(Browse::Search), false, None);
    app.ime(Ime::Commit("A👩‍💻e\u{301}Z".into()));
    app.keyboard(KeyCode::Home, None, false);
    app.keyboard(KeyCode::ArrowRight, None, false);
    app.modifiers = ModifiersState::SHIFT;
    app.keyboard(KeyCode::ArrowRight, None, false);
    app.modifiers = ModifiersState::empty();
    app.ime(Ime::Preedit("谱".into(), None));
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.ui.scene.words.iter().any(|word| word.value == "A谱e\u{301}Z"));
    assert_eq!(app.model.library.browser.text, "A👩‍💻e\u{301}Z");
    app.ime(Ime::Commit("曲".into()));
    assert_eq!(app.model.library.browser.text, "A曲e\u{301}Z");
    app.keyboard(KeyCode::Delete, None, false);
    assert_eq!(app.model.library.browser.text, "A曲Z");
    app.modifiers = ModifiersState::SUPER;
    app.keyboard(KeyCode::KeyA, Some("a"), false);
    app.modifiers = ModifiersState::empty();
    app.ime(Ime::Commit("字".repeat(129)));
    assert_eq!(app.model.library.browser.text, "A曲Z");
    app.ime(Ime::Commit("unary".into()));
    assert_eq!(app.model.library.browser.text, "unary");
    assert!(!app.model.library.browser.hits.is_empty());
    Ok(())
}

#[test]
fn a_report_selection_survives_cancelled_composition() -> Result<()> {
    use crate::diagnostics::Field;

    let mut app = settings()?;
    app.key(KeyCode::KeyL, false);
    app.dispatch(Action::Log(Log::Show(LogMode::Draft)), false, None);
    app.dispatch(Action::Log(Log::Edit(Field::Steps)), false, None);
    app.ime(Ime::Commit("界面 按下e\u{301}".into()));
    app.modifiers = ModifiersState::SHIFT;
    app.keyboard(KeyCode::ArrowLeft, None, false);
    app.modifiers = ModifiersState::empty();
    app.ime(Ime::Preedit("候选".into(), Some((3, 3))));
    app.ime(Ime::Preedit(String::new(), None));
    assert_eq!(app.model.logs.fields.value(Field::Steps), "界面 按下e\u{301}");
    app.keyboard(KeyCode::KeyM, Some("M"), false);
    assert_eq!(app.model.logs.fields.value(Field::Steps), "界面 按下M");
    Ok(())
}

#[test]
fn leaving_search_and_history_confirmation_restores_normal_navigation() -> Result<()> {
    let mut app = library()?;
    app.dispatch(Action::Browse(Browse::Search), false, None);
    app.keyboard(KeyCode::Tab, None, false);
    assert!(!app.model.library.browser.editing);
    assert_eq!(app.ui.focus, Some(Action::Browse(Browse::Filter)));
    app.keyboard(KeyCode::ArrowLeft, None, false);
    assert_eq!(app.model.library.browser.hits.len(), 1);
    app.dispatch(Action::Browse(Browse::Clear), false, None);
    assert!(app.model.library.browser.confirming);
    app.keyboard(KeyCode::Escape, None, false);
    assert!(!app.model.library.browser.confirming);
    app.dispatch(Action::Browse(Browse::Reset), false, None);
    assert_eq!(app.model.library.browser.hits.len(), 2);
    app.keyboard(KeyCode::KeyC, Some("c"), false);
    assert_eq!(app.model.page, Page::Convert);
    Ok(())
}

#[test]
fn backup_shortcut_and_focus_loss_do_not_leave_restore_armed() -> Result<()> {
    let mut app = settings()?;
    app.key(KeyCode::KeyB, false);
    assert_eq!(app.model.page, Page::Backups);
    app.model.backups.confirming = true;
    app.key(KeyCode::Escape, false);
    assert!(!app.model.backups.confirming);
    assert_eq!(app.model.page, Page::Backups);
    app.model.backups.confirming = true;
    app.interrupted();
    assert!(!app.model.backups.confirming);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Settings);
    Ok(())
}

#[test]
fn output_tuning_works_without_pinning_and_disconnected_records_can_only_be_cleared() -> Result<()> {
    use crate::outputs::Control;
    use crate::profile::devices::Tuning;
    use urg_client::audio::{Endpoint, OutputKey};

    let mut app = settings()?;
    let key = OutputKey::from_identifier("unselected");
    app.model.page = Page::Outputs;
    app.model.outputs.scanned = true;
    app.model.outputs.devices.push(Endpoint {
        key: Some(key),
        name: "Personal output".repeat(12),
        is_default: true,
    });
    let edit = Action::Page(Page::Device(key));
    let test = Action::TestOutput(key);
    let sound = Action::Tune(Control::Audio);
    let hits = Action::Tune(Control::Hits);
    let voices = Action::Tune(Control::Voices);
    app.ui.render(&mut app.model, SMALL)?;
    let row = control(&app, Action::SelectOutput(Some(key)))?;
    let gear = control(&app, edit)?;
    assert!(gear.area.x > row.area.right());
    app.ui.focus = Some(edit);
    app.key(KeyCode::Enter, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.model.page, Page::Device(key));
    assert!(control(&app, Action::ResetTuning).is_err());
    let music = app.model.settings.controls.music;
    app.model.settings.controls.music = 0.0;
    app.ui.focus = Some(test);
    app.key(KeyCode::Enter, false);
    assert!(!app.model.testing_output());
    assert!(
        app.model
            .notice
            .as_ref()
            .is_some_and(|(s, _)| s.contains("Raise the music volume"))
    );
    app.model.notice = None;
    app.model.settings.controls.music = music;
    app.ui.focus = Some(sound);
    app.key(KeyCode::ArrowRight, false);
    app.ui.render(&mut app.model, SMALL)?;
    app.key(KeyCode::Tab, false);
    assert_eq!(app.ui.focus, Some(hits));
    app.key(KeyCode::ArrowLeft, false);
    app.ui.render(&mut app.model, SMALL)?;
    app.key(KeyCode::Tab, false);
    assert_eq!(app.ui.focus, Some(voices));
    app.key(KeyCode::ArrowLeft, false);
    let profile = &app.model.profile;
    let value = profile.tuning(Some(key));
    assert_eq!((value.audio_ms, value.hitsound_ms, value.voices), (1, -1, 63));
    assert_eq!(app.model.settings.preferred_output, None);
    assert_eq!(profile.tuning(None), Tuning::default());
    for size in [SMALL, [390.0, 844.0], [1090.0, 700.0]] {
        app.ui.render(&mut app.model, size)?;
        let check = control(&app, test)?.area;
        assert!(check.w >= 64.0 && check.h >= 40.0);
        assert!(check.right() < control(&app, Action::ResetTuning)?.area.x);
        assert_eq!(app.ui.hit([check.cx(), check.cy()]).map(|hit| hit.action), Some(test));
        let a = control(&app, sound)?.area;
        let h = control(&app, hits)?.area;
        let v = control(&app, voices)?.area;
        assert!(a.w > 64.0 && a.bottom() < h.y && h.bottom() < v.y && v.bottom() < size[1]);
        assert_eq!(control(&app, hits)?.fraction(h.cx()), Some(0.5));
    }
    app.ui.render(&mut app.model, SMALL)?;
    let slider = control(&app, sound)?.area;
    let pos = [slider.x + slider.w * 0.625, slider.cy()];
    app.touch(1, Started, pos);
    app.touch(1, Ended, pos);
    assert_eq!(app.model.profile.tuning(Some(key)).audio_ms, 125);
    app.ui.focus = None;
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Outputs);
    assert!(!app.model.outputs.busy());
    app.model.outputs.devices.clear();
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, edit)?;
    assert!(control(&app, Action::SelectOutput(Some(key))).is_err());
    app.ui.focus = Some(edit);
    app.key(KeyCode::Enter, false);
    app.ui.render(&mut app.model, SMALL)?;
    for action in [sound, hits, voices, test] {
        assert!(control(&app, action).is_err());
        assert!(app.model.apply(action, false, None).is_err());
    }
    control(&app, Action::ResetTuning)?;
    app.ui.focus = Some(Action::ResetTuning);
    app.key(KeyCode::Enter, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.model.page, Page::Outputs);
    assert_eq!(app.ui.focus, Some(Action::Page(Page::Settings)));
    assert_eq!(app.model.profile.device_keys().count(), 0);
    assert!(control(&app, edit).is_err());
    assert!(app.model.apply(edit, false, None).is_err());
    Ok(())
}

#[test]
fn compact_output_list_scrolls_to_pinned_devices_and_rejects_stale_choices() -> Result<()> {
    use urg_client::audio::{Endpoint, OutputKey};

    let mut app = settings()?;
    app.ui.focus = Some(Action::Adjust(Setting::OutputDevice));
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, Action::Adjust(Setting::OutputDevice))?;
    app.model.page = Page::Outputs;
    app.model.outputs.scanned = true;
    let choices = (0..18).map(|index| Endpoint {
        key: Some(OutputKey::from_identifier(&format!("test-device-{index}"))),
        name: format!("Long device name {index}").repeat(6),
        is_default: index == 0,
    });
    app.model.outputs.devices.extend(choices);
    let key = app.model.outputs.devices[17].key;
    let pin = Action::SelectOutput(key);
    app.ui.focus = Some(Action::SelectOutput(None));
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, Action::SelectOutput(None))?;
    control(&app, Action::SelectOutput(app.model.outputs.devices[1].key))?;
    assert!(control(&app, pin).is_err());
    for index in 0..18 {
        let device = app.model.outputs.devices[index].key.context("key")?;
        for action in [Action::SelectOutput(Some(device)), Action::Page(Page::Device(device))] {
            app.key(KeyCode::Tab, false);
            app.ui.render(&mut app.model, SMALL)?;
            assert_eq!(app.ui.focus, Some(action));
            control(&app, action)?;
        }
    }
    app.modifiers = ModifiersState::SHIFT;
    app.key(KeyCode::Tab, false);
    app.modifiers = ModifiersState::empty();
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.focus, Some(pin));
    control(&app, pin)?;
    assert!(app.model.outputs.scroll > 0.0);
    app.key(KeyCode::Enter, false);
    assert_eq!(app.model.settings.preferred_output, key);
    assert_eq!(app.model.page, Page::Settings);
    app.ui.render(&mut app.model, SMALL)?;
    let output = Action::Adjust(Setting::OutputDevice);
    assert_eq!(app.ui.focus, Some(output));
    control(&app, output)?;
    app.model.page = Page::Outputs;
    app.model.outputs.devices.clear();
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.model.apply(pin, false, None).is_err());
    assert_eq!(app.model.settings.preferred_output, key);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Settings);
    Ok(())
}

#[test]
fn keyboard_returns_to_the_device_gear_and_the_adjacent_output_choice() -> Result<()> {
    use urg_client::audio::{Endpoint, OutputKey};

    let mut app = settings()?;
    app.model.page = Page::Outputs;
    app.model.outputs.scanned = true;
    app.model.outputs.devices.extend((0..7).map(|index| Endpoint {
        key: Some(OutputKey::from_identifier(&format!("test-output-{index}"))),
        name: "Studio".into(),
        is_default: index == 0,
    }));
    let key = app.model.outputs.devices[5].key.context("key")?;
    let gear = Action::Page(Page::Device(key));
    let pin = Action::SelectOutput(Some(key));
    app.ui.focus = Some(gear);
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, gear)?;
    app.key(KeyCode::Enter, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.model.page, Page::Device(key));
    app.model.outputs.scroll = 0.0;
    app.key(KeyCode::Escape, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.focus, Some(gear));
    control(&app, gear)?;
    app.modifiers = ModifiersState::SHIFT;
    app.key(KeyCode::Tab, false);
    app.modifiers = ModifiersState::empty();
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.focus, Some(pin));
    control(&app, pin)?;
    app.key(KeyCode::Enter, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.model.settings.preferred_output, Some(key));
    assert_eq!(app.model.page, Page::Settings);
    assert_eq!(app.ui.focus, Some(Action::Adjust(Setting::OutputDevice)));
    app.key(KeyCode::Tab, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.focus, Some(Action::Adjust(Setting::CalibrationTarget)));
    Ok(())
}

#[test]
fn keyboard_returns_to_each_settings_tool_without_moving_focus_on_pointer_navigation() -> Result<()> {
    let mut app = settings()?;
    for (open, page) in [
        (KeyCode::KeyK, Page::Calibration),
        (KeyCode::KeyB, Page::Backups),
        (KeyCode::KeyL, Page::Diagnostics),
    ] {
        app.key(open, false);
        app.ui.render(&mut app.model, SMALL)?;
        assert_eq!(app.model.page, page);
        app.key(KeyCode::Escape, false);
        app.ui.render(&mut app.model, SMALL)?;
        assert_eq!(app.model.page, Page::Settings);
        assert_eq!(app.ui.focus, Some(Action::Page(page)));
        control(&app, Action::Page(page))?;
        app.key(KeyCode::Enter, false);
        assert_eq!(app.model.page, page);
        app.pointer_action(Action::Page(Page::Settings), false, None);
        app.ui.render(&mut app.model, SMALL)?;
        assert_eq!(app.ui.focus, None);
    }
    Ok(())
}

#[test]
fn keyboard_switches_calibration_targets_and_reveals_device_reset_on_small_windows() -> Result<()> {
    let mut app = settings()?;
    app.ui.focus = Some(Action::Adjust(Setting::CalibrationTarget));
    app.ui.render(&mut app.model, SMALL)?;
    let reset = Action::ResetOutputOffset;
    control(&app, Action::Adjust(Setting::CalibrationTarget))?;
    app.key(KeyCode::ArrowLeft, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.model.output_group_name(), "Interface");
    app.key(KeyCode::Tab, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.focus, Some(Action::Adjust(Setting::Offset)));
    assert!(control(&app, reset).is_err());
    app.key(KeyCode::ArrowRight, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.model.settings.outputs.current(), Some(5));
    assert_eq!(app.model.settings.offset_ms, 0);
    app.key(KeyCode::Tab, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.focus, Some(reset));
    let hit = control(&app, reset)?;
    assert!(hit.area.x > control(&app, Action::Adjust(Setting::Offset))?.area.right());
    app.key(KeyCode::Enter, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.model.settings.outputs.current(), None);
    assert_eq!(app.model.visual_offset_ms(), 0);
    assert!(control(&app, reset).is_err());
    Ok(())
}

#[test]
fn after_changing_playback_memory_the_notice_leaves_both_values_visible_without_keyboard_focus() -> Result<()> {
    let mut app = settings()?;
    for size in [SMALL, [430.0, 600.0], [1100.0, 790.0], [1240.0, 490.0], SMALL] {
        app.ui.focus = Some(Action::Adjust(Setting::MusicCache));
        app.ui.render(&mut app.model, size)?;
        app.ui.focus = None;
        app.model.tell("Paused. Press Play to resume.");
        app.ui.render(&mut app.model, size)?;
        let card = control(&app, Action::DismissNotice)
            .with_context(|| format!("notice at {size:?}"))?
            .area;
        for key in [Setting::MusicLoading, Setting::MusicCache] {
            let value = control(&app, Action::Adjust(key))
                .with_context(|| format!("{key:?} at {size:?}, scroll {}", app.model.settings_scroll))?
                .area;
            let overlap = card.intersection(value);
            assert!(overlap.w == 0.0 || overlap.h == 0.0, "{size:?}: {key:?} {overlap:?}");
        }
    }
    Ok(())
}

#[test]
fn settings_links_follow_the_selected_group_through_resizes_until_the_next_scroll() -> Result<()> {
    use crate::model::SettingsSection;
    use urg_client::choices::ViewSection;

    let mut app = settings()?;
    let wide = [1200.0, 720.0];
    let before = app.model.settings;
    let jump = Action::JumpTo(SettingsSection::View(ViewSection::Falling));
    let field = Action::Adjust(Setting::LineFade);
    app.ui.render(&mut app.model, wide)?;
    let link = control(&app, jump)?.area;
    app.touch(1, Started, [link.cx(), link.cy()]);
    app.touch(1, Ended, [link.cx(), link.cy()]);
    for size in [wide, SMALL, [917.0, 388.0], wide] {
        app.ui.render(&mut app.model, size)?;
        control(&app, field)?;
        assert_eq!(control(&app, Action::Sections).is_ok(), size != wide);
        assert_eq!(control(&app, jump).is_ok(), size == wide);
    }
    app.scroll(-app.ui.scroll_limit);
    app.ui.render(&mut app.model, wide)?;
    control(&app, Action::Adjust(Setting::Language))?;
    assert!(control(&app, field).is_err());
    app.ui.render(&mut app.model, SMALL)?;
    app.ui.focus = Some(Action::Sections);
    for key in [KeyCode::Enter, KeyCode::End, KeyCode::Enter] {
        app.key(key, false);
    }
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.focus, Some(field));
    control(&app, field)?;
    assert_eq!(app.model.settings, before);
    Ok(())
}

#[test]
fn settings_notices_leave_the_shortcuts_visible_at_intermediate_widths() -> Result<()> {
    let mut app = settings()?;
    for width in [320.0, 404.0, 418.0, 532.0, 610.0, 620.0, 760.0, 1100.0] {
        for message in [
            "Safe mode · Changes are temporary",
            "Paused. Press Play to resume.",
            "音乐加载方式已更新，按播放继续",
        ] {
            app.model.tell(message);
            app.ui.render(&mut app.model, [width, 320.0])?;
            let card = control(&app, Action::DismissNotice)?.area;
            for action in [
                Action::Sections,
                Action::Page(Page::Diagnostics),
                Action::Page(Page::Calibration),
                Action::Page(Page::Backups),
            ] {
                let target = control(&app, action)?.area;
                let overlap = target.intersection(card);
                assert!(
                    overlap.w == 0.0 || overlap.h == 0.0,
                    "{width} {message} {action:?} {overlap:?}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn loading_controls_show_the_current_fallback_and_work_by_keyboard_and_touch() -> Result<()> {
    use urg_audio::loading::Strategy;
    use urg_client::audio::LoadStatus;

    let model = Model::new(&Options::try_parse_from([
        "urg-player",
        "--language",
        "en",
        "--demo",
        "adx",
        "--settings",
    ])?)?;
    let mut app = App::new(model, [320, 280]);
    let strategy = Action::Adjust(Setting::MusicLoading);
    let budget = Action::Adjust(Setting::MusicCache);
    app.ui.focus = Some(strategy);
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, strategy)?;
    assert!(app.ui.scene.words.iter().any(|w| w.value == "Streaming"));
    app.key(KeyCode::ArrowLeft, false);
    app.key(KeyCode::Tab, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.focus, Some(budget));
    app.key(KeyCode::ArrowLeft, false);
    app.ui.render(&mut app.model, SMALL)?;
    let state = |app: &App| {
        app.model
            .song
            .as_ref()
            .and_then(|song| song.audio.as_ref())
            .map(|m| m.status())
    };
    assert_eq!(state(&app), Some(LoadStatus::TooLarge));
    assert_eq!(app.model.settings.music_loading.strategy, Some(Strategy::Decode));
    let words = &app.ui.scene.words;
    for label in ["Preload", "Over limit → stream", "32 MiB"] {
        assert!(words.iter().any(|w| w.value == label), "missing {label}");
    }
    assert!(words.iter().any(|w| w.value.starts_with("Full ≈59.")));
    let point = center(&app, Setting::MusicCache)?;
    app.touch(1, Started, point);
    app.touch(1, Cancelled, point);
    assert_eq!(app.model.settings.music_loading.cache_mib, 32);
    // A tap opens the list of limits (D794), and a second tap picks one.
    app.touch(2, Started, point);
    app.touch(2, Ended, point);
    assert_eq!(app.model.settings.music_loading.cache_mib, 32);
    app.ui.render(&mut app.model, SMALL)?;
    let item = control(&app, Action::Pick(3))?.area;
    app.touch(3, Started, [item.cx(), item.cy()]);
    app.touch(3, Ended, [item.cx(), item.cy()]);
    assert_eq!(app.model.settings.music_loading.cache_mib, 64);
    assert!(matches!(state(&app), Some(LoadStatus::Preparing | LoadStatus::Ready)));
    app.ui.focus = Some(strategy);
    app.key(KeyCode::ArrowLeft, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(state(&app), Some(LoadStatus::Cached));
    assert_eq!(app.model.settings.music_loading.strategy, Some(Strategy::Chunks));
    Ok(())
}

#[test]
fn dragged_chart_music_commits_only_on_release_and_never_changes_visual_offset() -> Result<()> {
    let action = Action::Adjust(Setting::ChartMusic);
    let mut model = Model::new(&Options::try_parse_from([
        "urg-player",
        "--demo",
        "adx",
        "--temporary",
    ])?)?;
    model.apply(Action::Page(Page::Settings), false, None)?;
    let mut app = App::new(model, [1280, 800]);
    app.ui.render(&mut app.model, [1280.0, 800.0])?;
    let rect = control(&app, action)?.area;
    let origin = [rect.cx(), rect.cy()];
    let left = [rect.x + rect.w * 0.25, rect.cy()];
    for phase in [Cancelled, Ended] {
        app.touch(1, Started, origin);
        app.touch(1, Moved, left);
        app.ui.render(&mut app.model, [1280.0, 800.0])?;
        assert_eq!(app.model.chart_music(), 0);
        assert_eq!(app.ui.chart_drag.map(|(key, _)| key), Some(Setting::ChartMusic));
        app.touch(1, phase, left);
        assert_eq!(app.model.chart_music(), if phase == Ended { -50 } else { 0 });
        assert_eq!(app.model.library.chart_offset(), 0);
        assert!(app.ui.chart_drag.is_none());
    }
    let clear = control(&app, Action::ResetChartMusic)?.area;
    app.ui.mouse = Some([clear.cx(), clear.cy()]);
    app.press(false);
    assert_eq!(app.model.chart_music(), 0);
    Ok(())
}

#[test]
fn chart_slider_defers_the_edit_until_release_and_drops_cancelled_input() -> Result<()> {
    let action = Action::Adjust(Setting::ChartOffset);
    let mut blank = settings()?;
    blank.ui.render(&mut blank.model, [1280.0, 800.0])?;
    assert!(control(&blank, action).is_err());

    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--demo", "adx"])?)?;
    model.apply(Action::Page(Page::Settings), false, None)?;
    let mut app = App::new(model, [1280, 800]);
    // Follow the control as new mix options move it beyond the first screen.
    app.ui.focus = Some(action);
    app.ui.render(&mut app.model, [1280.0, 800.0])?;
    app.ui.focus = None;
    let rect = control(&app, action)?.area;
    let origin = [rect.cx(), rect.cy()];
    let right = [rect.x + rect.w * 0.75, rect.cy()];
    for phase in [Cancelled, Ended] {
        app.touch(1, Started, origin);
        app.touch(1, Moved, right);
        assert_eq!(app.model.library.chart_offset(), 0);
        assert_eq!(
            app.ui.chart_drag.map(|(key, f)| (key, crate::model::offset_at(f))),
            Some((Setting::ChartOffset, 250))
        );
        app.touch(1, phase, right);
        assert_eq!(app.model.library.chart_offset(), if phase == Ended { 250 } else { 0 });
        assert!(app.ui.chart_drag.is_none());
    }
    app.ui.mouse = Some(origin);
    app.press(false);
    assert_eq!(app.model.library.chart_offset(), 250);
    app.cancel_input();
    app.end_drag();
    assert_eq!(app.model.library.chart_offset(), 250);
    app.ui.mouse = Some([rect.x + rect.w * 0.25, rect.cy()]);
    app.press(false);
    app.end_drag();
    assert_eq!(app.model.library.chart_offset(), -250);
    let clear = control(&app, Action::ResetChartOffset)?.area;
    app.ui.mouse = Some([clear.cx(), clear.cy()]);
    app.press(false);
    assert_eq!(app.model.library.chart_offset(), 0);
    app.dispatch(action, true, None);
    assert_eq!(app.model.library.chart_offset(), -5);
    assert_eq!(app.model.settings.offset_ms, 0);

    app.ui.render(&mut app.model, SMALL)?;
    assert!(control(&app, action).is_err());
    let mut visited = Vec::new();
    loop {
        app.key(KeyCode::Tab, false);
        app.ui.render(&mut app.model, SMALL)?;
        if app.ui.focus == Some(Action::ResetChartOffset) {
            break;
        }
        assert!(!visited.contains(&app.ui.focus), "Tab skipped Reset chart offset");
        visited.push(app.ui.focus);
    }
    assert!(visited.contains(&Some(Action::Scope(Setting::NoteSpeed))));
    assert_eq!(app.ui.focus, Some(Action::ResetChartOffset));
    control(&app, Action::ResetChartOffset)?;
    app.key(KeyCode::Enter, false);
    assert_eq!(app.model.library.chart_offset(), 0);
    Ok(())
}

#[cfg(any(target_os = "linux", windows))]
#[test]
#[ignore = "needs a native display, software adapter and fonts"]
fn present_after_each_sync_change_in_an_unmapped_window() -> Result<()> {
    use crate::Field;
    use urg_platform::graphics::VSync;
    #[cfg(windows)]
    use winit::platform::windows::EventLoopBuilderExtWindows;
    #[cfg(target_os = "linux")]
    use winit::platform::x11::EventLoopBuilderExtX11;

    #[derive(Default)]
    struct Trial(Option<Result<()>>);

    impl ApplicationHandler for Trial {
        fn resumed(&mut self, events: &ActiveEventLoop) {
            self.0 = Some(check(events));
            events.exit();
        }

        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }

    fn check(events: &ActiveEventLoop) -> Result<()> {
        let folder = tempfile::tempdir()?;
        let mut options = Options::try_parse_from([
            "urg-player",
            "--demo",
            "adx",
            "--settings",
            "--software",
            "--renderer",
            "metal",
            "--safe-mode",
        ])?;
        options.data_dir = Some(folder.path().to_owned());
        let profile = crate::profile::Profile::load(&options);
        let session = crate::startup::Session::prepare(&profile, &mut options).context("cancelled")?;
        let mut model = Model::with_profile(&options, profile)?;
        model.session = session;
        let ready = || -> Result<bool> {
            let data = std::fs::read(folder.path().join("launches.json"))?;
            let record: serde_json::Value = serde_json::from_slice(&data)?;
            record["history"]["runs"][0]["is_ready"]
                .as_bool()
                .context("launch record")
        };
        let mut app = App::new(model, [800, 500]);
        let attrs = Window::default_attributes()
            .with_visible(false)
            .with_inner_size(LogicalSize::new(800, 500));
        app.attach(Arc::new(events.create_window(attrs)?))?;
        assert!(!ready()?);
        app.hidden = true;
        assert!(!app.paint()?);
        assert!(!ready()?);
        app.hidden = false;
        for mode in [VSync::On, VSync::Off, VSync::Adaptive, VSync::Fast] {
            assert_eq!(app.model.settings.vsync.0, mode);
            let active = app.model.active_sync.context("missing sync mode")?;
            println!("{} · {mode:?} -> {active:?}", app.model.backend);
            assert!(app.paint()?);
            assert!(ready()?);
            app.dispatch(Action::Adjust(Setting::Vsync), false, None);
        }
        assert_eq!(app.model.active_sync, Some(VSync::On));
        let window = &app.screen.as_ref().context("window")?.window;
        let id = window.id();
        let next = LogicalSize::new(980.0, 620.0).to_physical(window.scale_factor());
        assert!(!app.ui.hits.is_empty());
        app.window_event(events, id, WindowEvent::Resized(next));
        assert!(app.ui.hits.is_empty());
        app.key(KeyCode::Tab, false);
        assert!(app.ui.hits.is_empty());
        assert!(app.ui.focus.is_some());
        assert!(app.paint()?);
        assert!(!app.ui.hits.is_empty());
        native::check_inputs(&mut app, events)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.model.logs.busy() {
            app.model.poll_logs();
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        app.model.log_action(Log::Show(LogMode::Runtime), false);
        let report = app.model.logs.export(crate::diagnostics::Export::Runtime)?;
        assert!(report.contains("rejected Metal"));
        assert!(report.contains("device class: Cpu"));
        assert!(report.contains("active sync: On"));
        assert!(report.contains("supported presentation modes:"));
        println!("{report}");
        app.dispatch(Action::Page(Page::Player), false, None);
        assert!(app.paint()?);
        // Use the host clock without opening the system audio device.
        let at = app.model.audible();
        app.model.song.as_mut().context("demo")?.player.play(at);
        assert!(app.paint()?);
        assert!(app.model.monitor.is_none());
        assert!(!app.screen.as_ref().context("window")?.timing_active());
        app.model.settings.monitor = true;
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut submitted = 0;
        while app.model.monitor.is_none() {
            submitted += usize::from(app.paint()?);
            assert!(Instant::now() < deadline, "missing frame report");
        }
        let frames = app.model.monitor.as_ref().context("frame timings")?;
        assert_eq!(frames.samples + 1, submitted);
        assert!(frames.fps.is_finite() && frames.fps > 0.0);
        assert!(frames.work_ms.is_some_and(|time| time > 0.0));
        println!(
            "{} intervals at {:.1} FPS, wall {:?} ms, thread CPU {:?} ms",
            frames.samples, frames.fps, frames.work_ms, frames.cpu_ms
        );
        if cfg!(target_os = "linux") {
            assert!(frames.cpu_ms.is_some_and(|ms| ms.is_finite() && ms > 0.0));
        }
        assert!(app.model.sample_draw);
        assert!(app.paint()?);
        let memory = app.model.memory_reading.context("missing graphics measurement")?;
        println!("graphics {:?}, resident bytes {:?}", memory.graphics, memory.resident);
        let bytes = match memory.graphics {
            crate::gpu::GraphicsMemory::Allocated(bytes) | crate::gpu::GraphicsMemory::Draw(bytes) => bytes,
        };
        assert!(bytes > 0);
        let stage = app.model.stage_draw.context("missing stage measurement")?;
        // Six concentric strokes share one strip draw between two runs of quads.
        assert_eq!(stage.calls, 3);
        assert_eq!(stage.vertices, (app.ui.scene.stage.batch.instances() - 6) * 4 + 6 * 34);
        assert_eq!(stage.notes, app.ui.scene.notes.count());
        assert!(stage.vertices > 0);
        println!(
            "{} visible notes, {} draws, {} vertices",
            stage.notes, stage.calls, stage.vertices
        );
        if app.screen.as_ref().context("window")?.timing_active() {
            let deadline = Instant::now() + Duration::from_secs(10);
            while app.model.gpu_ms.is_none() || !app.model.sample_draw {
                app.paint()?;
                assert!(Instant::now() < deadline, "missing timestamp readback");
            }
            let elapsed = app.model.gpu_ms.context("completed render pass")?;
            assert!(elapsed.is_finite() && elapsed > 0.0);
            println!("GPU pass {elapsed:.4} ms");
            // Start a second mapping, then retire the session before receiving its result.
            assert!(app.paint()?);
        } else {
            assert_eq!(app.model.gpu_ms, None);
        }
        app.hidden = true;
        assert!(!app.paint()?);
        assert!(!app.screen.as_ref().context("window")?.timing_active());
        assert_eq!(app.model.gpu_ms, None);
        assert!(app.model.monitor.is_none());
        assert!(app.model.stage_draw.is_none());
        assert!(app.model.memory_reading.is_none());
        app.hidden = false;
        assert!(app.paint()?);
        assert!(app.model.monitor.is_none());
        assert_eq!(app.model.gpu_ms, None);
        app.model.pause();
        app.dispatch(Action::Switch(Field::Lines), false, None);
        app.dispatch(Action::Seek, false, Some(0.375));
        assert!(app.paint()?);
        assert_eq!(app.model.requested_layout(), Some(Field::Lines));
        // This trial drives paint directly, without the event loop polling the layout worker.
        app.model.wait_for_layout();
        assert!(app.paint()?);
        let before = app
            .model
            .song
            .as_ref()
            .context("song")?
            .player
            .transport()
            .position(app.model.audible())
            .position;
        let screen = app.screen.as_ref().context("missing window")?;
        let id = screen.window.id();
        screen.disconnect_device()?;
        assert!(!app.paint()?);
        assert!(app.ui.hits.is_empty());
        assert!(app.paint()?);
        assert!(!app.ui.hits.is_empty());
        let song = app.model.song.as_ref().context("missing song after recovery")?;
        assert_eq!(song.player.view().field(), PlayfieldKind::Lines);
        assert_eq!(song.player.transport().position(app.model.audible()).position, before);
        assert!(!app.model.is_playing());
        assert_eq!(app.screen.as_ref().context("restored window")?.window.id(), id);
        assert!(
            app.model
                .logs
                .export(crate::diagnostics::Export::Runtime)?
                .contains("retry ")
        );

        app.dispatch(Action::Page(Page::Settings), false, None);
        app.dispatch(Action::Adjust(Setting::Renderer), false, None);
        assert!(app.paint()?);
        assert_eq!(app.model.graphics.preferred(), app.model.settings.renderer);
        assert!(app.model.graphics.software_only);
        assert_eq!(app.screen.as_ref().context("switched window")?.window.id(), id);
        editing::drawn_field(&mut app)?;
        app.model.session.finish();
        Ok(())
    }

    let mut builder = EventLoop::builder();
    #[cfg(target_os = "linux")]
    builder.with_x11();
    let event_loop = builder.with_any_thread(true).build()?;
    let mut trial = Trial::default();
    event_loop.run_app(&mut trial)?;
    trial.0.context("display was never ready")?
}

#[test]
fn journal_search_and_draft_editing_keep_ime_and_shortcuts_separate() -> Result<()> {
    use crate::diagnostics::Field;

    let mut app = settings()?;
    app.key(KeyCode::KeyL, false);
    assert_eq!(app.model.page, Page::Diagnostics);
    app.ui.render(&mut app.model, SMALL)?;
    app.modifiers = ModifiersState::SUPER;
    app.keyboard(KeyCode::KeyF, Some("f"), false);
    app.modifiers = ModifiersState::empty();
    app.ime(Ime::Preedit("组合".into(), None));
    app.keyboard(KeyCode::Enter, Some("\r"), false);
    app.keyboard(KeyCode::KeyC, Some("c"), false);
    assert_eq!(app.model.logs.fields.value(Field::Search), "");
    app.ime(Ime::Commit("声音🌙".into()));
    app.keyboard(KeyCode::Backspace, None, true);
    app.keyboard(KeyCode::ArrowLeft, None, false);
    app.keyboard(KeyCode::KeyM, Some("m"), false);
    assert_eq!(app.model.logs.fields.value(Field::Search), "声m音");
    app.modifiers = ModifiersState::CONTROL;
    app.keyboard(KeyCode::KeyA, Some("a"), false);
    app.modifiers = ModifiersState::empty();
    app.ime(Ime::Commit("app".into()));
    assert!(app.model.logs.dirty());
    app.keyboard(KeyCode::Enter, None, false);
    assert!(!app.model.logs.dirty());
    assert_eq!(app.model.logs.fields.value(Field::Search), "app");

    app.dispatch(Action::Log(Log::Show(LogMode::Draft)), false, None);
    app.dispatch(Action::Log(Log::Edit(Field::Description)), false, None);
    app.ime(Ime::Commit("第一行".into()));
    app.modifiers = ModifiersState::SHIFT;
    app.keyboard(KeyCode::Enter, None, false);
    app.modifiers = ModifiersState::empty();
    app.ime(Ime::Commit("第二行".into()));
    assert_eq!(app.model.logs.fields.draft.description, "第一行\n第二行");
    app.ui.render(&mut app.model, SMALL)?;
    app.keyboard(KeyCode::Tab, None, false);
    app.ui.render(&mut app.model, SMALL)?;
    let steps = Action::Log(Log::Edit(Field::Steps));
    assert_eq!(app.ui.focus, Some(steps));
    control(&app, steps)?;
    app.keyboard(KeyCode::Enter, None, false);
    assert_eq!(app.model.logs.fields.active, Some(Field::Steps));
    app.keyboard(KeyCode::Escape, None, false);
    app.keyboard(KeyCode::Escape, None, true);
    assert_eq!(app.model.logs.mode, LogMode::Draft);
    app.keyboard(KeyCode::Escape, None, false);
    assert_eq!(app.model.logs.mode, LogMode::Events);
    app.keyboard(KeyCode::Escape, None, false);
    assert_eq!(app.model.page, Page::Settings);
    assert!(app.model.logs.fields.draft.description.is_empty());
    Ok(())
}

#[test]
fn editing_a_scrolled_out_report_field_reveals_it_again() -> Result<()> {
    use crate::diagnostics::Field;

    let mut app = settings()?;
    app.key(KeyCode::KeyL, false);
    app.dispatch(Action::Log(Log::Show(LogMode::Draft)), false, None);
    let field = Field::Description;
    let edit = Action::Log(Log::Edit(field));
    app.dispatch(edit, false, None);
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, edit)?;

    let scroll_away = |app: &mut App| -> Result<()> {
        app.scroll(app.ui.scroll_limit);
        app.ui.render(&mut app.model, SMALL)?;
        assert!(control(app, edit).is_err());
        assert_eq!(app.model.logs.fields.active, Some(field));
        Ok(())
    };
    let check = |app: &mut App, expected| -> Result<()> {
        app.ui.render(&mut app.model, SMALL)?;
        assert_eq!(app.ui.focus, Some(edit));
        control(app, edit)?;
        assert!(app.ui.scene.words.iter().any(|word| word.value == expected));
        Ok(())
    };

    scroll_away(&mut app)?;
    app.keyboard(KeyCode::KeyA, Some("a"), false);
    check(&mut app, "a│")?;
    scroll_away(&mut app)?;
    app.ime(Ime::Preedit("拼".into(), None));
    check(&mut app, "a拼")?;
    scroll_away(&mut app)?;
    app.ime(Ime::Commit("音".into()));
    check(&mut app, "a音│")?;
    assert_eq!(app.model.logs.fields.value(field), "a音");
    Ok(())
}

#[test]
fn journal_tab_reaches_scrolled_filters_and_blur_disarms_clear() -> Result<()> {
    use crate::diagnostics::Field;

    let mut app = settings()?;
    app.key(KeyCode::KeyL, false);
    app.ui.render(&mut app.model, SMALL)?;
    let until = Action::Log(Log::Edit(Field::Until));
    for _ in 0..25 {
        app.key(KeyCode::Tab, false);
        app.ui.render(&mut app.model, SMALL)?;
        if app.ui.focus == Some(until) {
            break;
        }
    }
    assert_eq!(app.ui.focus, Some(until));
    assert!(app.model.logs.scroll > 0.0);
    control(&app, until)?;
    app.dispatch(Action::Log(Log::Show(LogMode::Settings)), false, None);
    app.dispatch(Action::Log(Log::Show(LogMode::Clear)), false, None);
    app.ui.focus = Some(Action::Log(Log::Clear));
    app.interrupted();
    assert_eq!(app.model.logs.mode, LogMode::Settings);
    assert_eq!(app.ui.focus, None);
    app.ui.render(&mut app.model, SMALL)?;
    assert!(control(&app, Action::Log(Log::Clear)).is_err());
    Ok(())
}

#[test]
fn calibration_uses_press_edges_and_cancels_on_focus_loss_or_escape() -> Result<()> {
    let mut app = settings()?;
    control(&app, Action::Page(Page::Calibration))?;
    app.key(KeyCode::KeyK, false);
    assert_eq!(app.model.page, Page::Calibration);
    app.ui.render(&mut app.model, SMALL)?;
    let start = control(&app, Action::Calibrate(Calibrate::Watch))?;
    app.dispatch(start.action, false, None);
    app.ui.render(&mut app.model, SMALL)?;
    let r = control(&app, Action::Calibrate(Calibrate::Tap))?.area;
    let point = [r.cx(), r.cy()];
    let count = |app: &mut App| {
        let clock = app.model.clock();
        app.model.calibration.frame(clock).map(|frame| frame.taps)
    };
    app.touch(1, Started, point);
    assert_eq!(count(&mut app), Some(1));
    app.touch(1, Ended, point);
    app.key(KeyCode::Space, false);
    app.key(KeyCode::Space, true);
    assert_eq!(count(&mut app), Some(2));
    app.ui.mouse = Some(point);
    app.press(false);
    assert_eq!(count(&mut app), Some(3));
    app.interrupted();
    assert!(!app.model.animating());
    assert_eq!(app.model.calibration.attempted, [false; 2]);
    app.dispatch(start.action, false, None);
    app.key(KeyCode::Escape, false);
    assert!(!app.model.animating());
    assert_eq!(app.model.page, Page::Calibration);
    app.key(KeyCode::Escape, false);
    assert_eq!(app.model.page, Page::Settings);
    Ok(())
}

#[test]
fn escape_or_focus_loss_cancels_pending_output_verification_without_discarding_the_trials() -> Result<()> {
    let mut app = settings()?;
    app.key(KeyCode::KeyK, false);
    let offset = app.model.settings.output_offset_ms();
    for interrupt in [false, true] {
        app.model.simulate_pending_calibration()?;
        app.ui.render(&mut app.model, SMALL)?;
        let apply = Action::Calibrate(Calibrate::Apply);
        assert!(control(&app, apply).is_err());
        if interrupt {
            app.interrupted();
        } else {
            app.key(KeyCode::Escape, false);
        }
        assert_eq!(app.model.page, Page::Calibration);
        assert!(!app.model.calibration.checking());
        app.poll_model();
        assert_eq!(app.model.settings.output_offset_ms(), offset);
        assert_eq!(app.model.calibration.result().suggested_ms, Some(40));
        app.ui.render(&mut app.model, SMALL)?;
        control(&app, apply)?;
    }
    Ok(())
}

#[test]
fn backup_close_disarms_review_hits_before_redraw() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = App::new(crate::backups::backup_review(root.path())?, [320, 280]);
    app.ui.render(&mut app.model, SMALL)?;
    let old = control(&app, Action::Backup(Backup::Increment))?.area;
    app.ui.focus = Some(Action::Backup(Backup::Close));
    app.key(KeyCode::Enter, false);
    assert_eq!(app.model.backups.depth(), 0);
    assert!(app.ui.hit([old.cx(), old.cy()]).is_none());
    assert_eq!(app.ui.focus, Some(Action::Backup(Backup::Inspect)));
    app.key(KeyCode::Tab, false);
    assert_eq!(app.ui.focus, Some(Action::Backup(Backup::Export)));
    assert!(app.ui.hit([old.cx(), old.cy()]).is_none());
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, Action::Backup(Backup::Export))?;
    Ok(())
}

#[test]
fn backup_commands_cannot_affect_another_page_or_confirmation() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = App::new(crate::backups::backup_review(root.path())?, [320, 280]);
    let selected = app.model.backups.selected;
    app.dispatch(Action::Page(Page::Settings), false, None);
    app.dispatch(Action::Backup(Backup::Settings), false, None);
    app.dispatch(Action::Backup(Backup::Arm), false, None);
    assert_eq!(app.model.backups.selected, selected);
    assert!(!app.model.backups.confirming);

    app.dispatch(Action::Page(Page::Backups), false, None);
    app.dispatch(Action::Backup(Backup::Arm), false, None);
    let focus = Some(Action::Backup(Backup::Cancel));
    assert_eq!(app.ui.focus, focus);
    app.dispatch(Action::Backup(Backup::Close), false, None);
    assert!(app.model.backups.confirming);
    assert_eq!(app.model.backups.depth(), 1);
    assert_eq!(app.ui.focus, focus);
    app.key(KeyCode::Escape, false);
    assert!(!app.model.backups.confirming);
    Ok(())
}

#[test]
fn deselecting_the_last_backup_category_retires_restore_before_redraw() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = App::new(crate::backups::backup_review(root.path())?, [320, 280]);
    app.dispatch(Action::Backup(Backup::Originals), false, None);
    app.ui.render(&mut app.model, SMALL)?;
    let arm = Action::Backup(Backup::Arm);
    let old = control(&app, arm)?.area;
    let success = String::from("unchanged");
    app.dispatch(Action::Backup(Backup::Library), false, None);
    assert!(!app.model.backups.selected.any());
    assert!(app.ui.hit([old.cx(), old.cy()]).is_none());
    app.model.backups.success = Some(success.clone());
    app.ui.focus = Some(arm);
    app.key(KeyCode::Enter, false);
    assert!(!app.model.backups.confirming);
    assert_eq!(app.model.backups.success, Some(success));
    app.ui.render(&mut app.model, SMALL)?;
    assert!(control(&app, arm).is_err());
    assert!(control(&app, Action::Backup(Backup::Increment)).is_err());
    Ok(())
}

#[test]
fn keyboard_restore_focus_starts_on_cancel_and_returns_to_review() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = App::new(crate::backups::backup_review(root.path())?, [320, 280]);
    let restore = Action::Backup(Backup::Arm);
    let cancel = Action::Backup(Backup::Cancel);
    let apply = Action::Backup(Backup::Apply);
    app.ui.render(&mut app.model, SMALL)?;
    app.modifiers = ModifiersState::SHIFT;
    app.key(KeyCode::Tab, false);
    app.modifiers = ModifiersState::empty();
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.focus, Some(restore));
    for escape in [true, false] {
        app.key(KeyCode::Enter, false);
        app.ui.render(&mut app.model, SMALL)?;
        assert!(app.model.backups.confirming);
        assert_eq!(app.ui.focus, Some(cancel));
        assert_eq!(app.model.backups.scroll, app.ui.scroll_limit);
        app.key(KeyCode::Enter, true);
        assert!(app.model.backups.confirming);
        if escape {
            app.modifiers = ModifiersState::SHIFT;
            app.key(KeyCode::Tab, false);
            app.modifiers = ModifiersState::empty();
            app.ui.render(&mut app.model, SMALL)?;
            assert_eq!(app.ui.focus, Some(apply));
            app.key(KeyCode::Escape, false);
        } else {
            app.key(KeyCode::Space, false);
        }
        app.ui.render(&mut app.model, SMALL)?;
        assert_eq!(app.ui.focus, Some(restore));
        assert!(!app.model.backups.confirming);
        assert!(app.model.backups.task().is_none());
    }
    app.key(KeyCode::Enter, false);
    app.interrupted();
    assert!(!app.model.backups.confirming);
    assert_eq!(app.ui.focus, None);
    app.key(KeyCode::Enter, false);
    assert!(app.model.backups.task().is_none());
    app.ui.render(&mut app.model, SMALL)?;
    for target in [restore, apply] {
        app.modifiers = ModifiersState::SHIFT;
        app.key(KeyCode::Tab, false);
        app.modifiers = ModifiersState::empty();
        app.ui.render(&mut app.model, SMALL)?;
        assert_eq!(app.ui.focus, Some(target));
        control(&app, target)?;
        app.key(KeyCode::Enter, false);
        app.ui.render(&mut app.model, SMALL)?;
    }
    assert_eq!(app.model.backups.task(), Some(BackupTask::Restore));
    assert_eq!(app.ui.focus, None);
    crate::backups::drain_backup(&mut app.model);
    assert!(app.model.backups.success.is_some());
    assert_eq!(app.model.backups.depth(), 0);
    assert_eq!(app.model.library.backend().context("store")?.load()?.len(), 1);
    Ok(())
}

#[test]
fn output_routing_follows_available_channels_and_resets_without_touching_another_device() -> Result<()> {
    use crate::outputs::Control;
    use crate::profile::devices::Tuning;
    use urg_audio::devices::ChannelMix;
    use urg_client::audio::{Endpoint, OutputKey};

    let mut app = settings()?;
    let key = OutputKey::from_identifier("studio");
    let other = OutputKey::from_identifier("earphones");
    app.model.page = Page::Outputs;
    app.model.outputs.scanned = true;
    for output in [key, other] {
        app.model.outputs.devices.push(Endpoint {
            key: Some(output),
            name: "Interface".to_owned(),
            is_default: output == other,
        });
    }
    let mono = Action::Tune(Control::Mono);
    let level = |index| Action::Tune(Control::Pair(index));
    let route = |app: &App| app.model.profile.tuning(Some(key)).profile().channels;
    app.model.apply(Action::Page(Page::Device(key)), false, None)?;
    assert!(app.model.apply(mono, false, None).is_err());
    assert!(app.model.apply(level(0), false, Some(0.6)).is_err());
    app.model.outputs.probe.simulate_channels(key, 8);
    app.ui.focus = Some(mono);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(control(&app, mono)?.fraction(0.0), None);
    app.key(KeyCode::Enter, false);
    assert!(route(&app).mono);
    assert!(app.model.apply(level(4), false, Some(1.0)).is_err());
    assert!(app.model.apply(level(usize::MAX), false, None).is_err());
    for pair in 0..4 {
        app.key(KeyCode::Tab, false);
        app.ui.render(&mut app.model, SMALL)?;
        assert_eq!(app.ui.focus, Some(level(pair)));
        let slider = control(&app, level(pair))?;
        assert_eq!(slider.fraction(slider.area.cx()), Some(0.5));
        app.key(KeyCode::ArrowRight, false);
    }
    assert_eq!(route(&app).pairs, [100, 5, 5, 5]);
    let rect = control(&app, level(3))?.area;
    app.ui.mouse = Some([rect.cx(), rect.cy()]);
    app.press(false);
    app.end_drag();
    assert_eq!(route(&app).pairs, [100, 5, 5, 50]);
    app.model.outputs.probe.simulate_channels(key, 3);
    app.ui.focus = Some(level(1));
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, level(1))?;
    assert!(app.model.apply(level(2), false, None).is_err());
    app.model.outputs.probe.simulate_channels(key, 1);
    app.ui.focus = Some(level(0));
    app.ui.render(&mut app.model, SMALL)?;
    control(&app, level(0))?;
    assert!(app.model.apply(mono, false, None).is_err());
    assert!(app.model.apply(level(1), false, None).is_err());
    assert_eq!(app.model.profile.tuning(Some(other)), Tuning::default());
    assert_eq!(route(&app).pairs, [100, 5, 5, 50]);
    app.model.apply(Action::ResetTuning, false, None)?;
    assert_eq!(route(&app), ChannelMix::default());
    Ok(())
}

#[test]
fn output_formats_follow_rate_and_survive_small_windows_and_stale_capabilities() -> Result<()> {
    use crate::outputs::{Control, RecentStream};
    use crate::profile::devices::Buffer;
    use urg_client::audio::{Endpoint, OutputKey, StreamFormat};

    let mut app = settings()?;
    let key = OutputKey::from_identifier("headphones");
    app.model.page = Page::Outputs;
    app.model.outputs.scanned = true;
    app.model.outputs.devices.push(Endpoint {
        key: Some(key),
        name: "Studio headphones".to_owned(),
        is_default: false,
    });
    app.model.apply(Action::Page(Page::Device(key)), false, None)?;
    let rate = Action::Tune(Control::Rate);
    let buffer = Action::Tune(Control::Buffer);
    assert!(app.model.outputs.busy());
    assert!(app.model.apply(rate, false, None).is_err());
    assert!(app.model.apply(buffer, false, None).is_err());
    app.model.outputs.probe.simulate(key);
    app.model.outputs.record(RecentStream {
        key,
        format: StreamFormat {
            sample_rate: 48000,
            buffer_frames: Some(256),
        },
        frames: Some(240),
        latency: Some(std::time::Duration::from_micros(15_625)),
        underruns: UnderrunCounts { mixer: 1, backend: 17 },
        mixer_padding_frames: 682,
        last_underrun_queue: Some(2560),
        last_underrun_callback_gap: None,
        recovered: true,
        is_test: false,
    });

    app.ui.focus = Some(Action::Tune(Control::Voices));
    app.ui.render(&mut app.model, SMALL)?;
    app.key(KeyCode::Tab, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.focus, Some(rate));
    assert!(app.model.settings_scroll > 0.0);
    assert_eq!(control(&app, rate)?.fraction(0.0), None);
    app.key(KeyCode::ArrowRight, false);
    assert_eq!(app.model.profile.tuning(Some(key)).sample_rate, Some(44100));
    app.key(KeyCode::Tab, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.ui.focus, Some(buffer));
    assert_eq!(app.model.settings_scroll, app.ui.scroll_limit);
    let rect = control(&app, buffer)?.area;
    let latency = app
        .ui
        .scene
        .words
        .iter()
        .find(|item| item.value == "Output latency ≈15.6 ms  ·  18 underruns")
        .context("latency and underruns at the bottom of a small window")?;
    assert!(rect.bottom() < latency.area.y && latency.area.bottom() <= SMALL[1]);
    let sources = app
        .ui
        .scene
        .words
        .iter()
        .find(|item| item.value == "Underruns  ·  Mix 1  ·  Device 17")
        .context("mixer and device counts in addition to the total")?;
    assert!(sources.area.y >= latency.area.bottom() && sources.area.bottom() <= SMALL[1]);
    assert!(crate::font::bundled_width(sources) <= sources.bounds.w);
    let queue = app
        .ui
        .scene
        .words
        .iter()
        .find(|item| item.value == "Last device underrun  ·  2560 queued frames")
        .context("device underrun snapshot below latency")?;
    assert!(queue.area.y >= sources.area.bottom() && queue.area.bottom() <= SMALL[1]);
    let padding = app
        .ui
        .scene
        .words
        .iter()
        .find(|item| item.value == "Mix shortfall  ·  682 frames  ·  14.2 ms")
        .context("mixer shortfall uses the stream rate and fits below the queue")?;
    assert!(padding.area.y >= queue.area.bottom() && padding.area.bottom() <= SMALL[1]);
    let mut recent = app.model.outputs.reading(key).context("last stream")?;
    recent.underruns = UnderrunCounts { mixer: 0, backend: 1 };
    recent.mixer_padding_frames = 0;
    recent.last_underrun_queue = Some(0);
    app.model.outputs.record(recent);
    app.ui.render(&mut app.model, SMALL)?;
    assert!(
        app.ui
            .scene
            .words
            .iter()
            .any(|item| item.value.ends_with("  ·  0 queued frames"))
    );
    assert!(
        app.ui
            .scene
            .words
            .iter()
            .any(|item| item.value.ends_with("  ·  1 underrun"))
    );
    assert!(
        !app.ui
            .scene
            .words
            .iter()
            .any(|item| item.value.starts_with("Mix shortfall"))
    );
    assert!(
        app.ui
            .scene
            .words
            .iter()
            .any(|item| item.value == "Underruns  ·  Mix 0  ·  Device 1")
    );
    let rect = control(&app, buffer)?.area;
    assert_eq!(control(&app, buffer)?.fraction(rect.cx()), None);
    app.touch(3, Started, [rect.cx(), rect.cy()]);
    assert_eq!(app.model.profile.tuning(Some(key)).buffer, None);
    app.touch(3, Ended, [rect.cx(), rect.cy()]);
    assert_eq!(app.model.profile.tuning(Some(key)).buffer, Some(Buffer::Fixed(441)));

    // Keep the previous period as a preference. Its first edit at a different rate restores Auto.
    app.model.apply(rate, false, None)?;
    assert_eq!(app.model.profile.tuning(Some(key)).buffer, Some(Buffer::Fixed(441)));
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.ui.scene.words.iter().any(|item| item.value == "441 *"));
    app.model.apply(buffer, false, None)?;
    assert_eq!(app.model.profile.tuning(Some(key)).buffer, None);
    app.ui.focus = Some(buffer);
    app.key(KeyCode::ArrowRight, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert_eq!(app.model.profile.tuning(Some(key)).buffer, Some(Buffer::LowLatency));
    assert!(app.ui.scene.words.iter().any(|item| item.value == "Low latency · 128"));
    app.model.apply(rate, true, None)?;
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.ui.scene.words.iter().any(|item| item.value == "Low latency *"));
    assert_eq!(app.model.profile.tuning(Some(key)).buffer, Some(Buffer::LowLatency));
    app.model.apply(buffer, false, None)?;
    assert_eq!(app.model.profile.tuning(Some(key)).buffer, None);
    app.model.apply(rate, false, None)?;
    app.model.apply(buffer, false, None)?;
    app.model.apply(buffer, false, None)?;
    assert_eq!(app.model.profile.tuning(Some(key)).buffer, Some(Buffer::Fixed(96)));
    app.model.apply(buffer, true, None)?;
    app.model.apply(buffer, true, None)?;
    assert_eq!(app.model.profile.tuning(Some(key)).buffer, None);
    app.model.apply(buffer, true, None)?;
    assert_eq!(app.model.profile.tuning(Some(key)).buffer, Some(Buffer::Fixed(256)));
    app.model.apply(rate, false, None)?;
    app.model.apply(buffer, true, None)?;
    assert!(app.model.apply(buffer, false, None).is_err());
    assert_eq!(app.model.profile.tuning(Some(key)).sample_rate, Some(96000));
    assert_eq!(app.model.settings.preferred_output, None);

    app.ui.focus = None;
    app.model.settings_scroll = f32::MAX;
    app.ui.render(&mut app.model, SMALL)?;
    assert!(control(&app, buffer).is_err());
    let words = &app.ui.scene.words;
    assert!(
        words
            .iter()
            .any(|item| item.value.contains("48000 Hz") && item.value.contains("Startup recovered"))
    );
    assert!(
        words
            .iter()
            .any(|item| item.value.contains("256") && item.value.contains("240"))
    );
    // A slightly taller window can already show the buffer picker while its
    // readback is still below the edge. Tab must reveal them together.
    app.model.apply(rate, true, None)?;
    let medium = [375.0, 400.0];
    app.model.settings_scroll = 0.0;
    app.ui.focus = Some(rate);
    app.ui.render(&mut app.model, medium)?;
    app.key(KeyCode::Tab, false);
    app.ui.render(&mut app.model, medium)?;
    assert_eq!(app.ui.focus, Some(buffer));
    assert_eq!(app.model.settings_scroll, app.ui.scroll_limit);
    assert!(
        app.ui
            .scene
            .words
            .iter()
            .any(|item| item.value.contains("Last callback"))
    );
    recent.latency = Some(std::time::Duration::from_micros(21));
    app.model.outputs.record(recent);
    app.ui.render(&mut app.model, medium)?;
    assert!(
        app.ui
            .scene
            .words
            .iter()
            .any(|item| item.value.contains("Output latency <0.1 ms"))
    );
    recent.latency = None;
    app.model.outputs.record(recent);
    app.ui.render(&mut app.model, [390.0, 844.0])?;
    assert!(
        app.ui
            .scene
            .words
            .iter()
            .any(|item| item.value.contains("Output latency —"))
    );
    assert_eq!(app.model.settings_scroll, 0.0);
    assert!(control(&app, rate)?.area.bottom() < control(&app, buffer)?.area.y);

    recent.last_underrun_queue = None;
    recent.last_underrun_callback_gap = Some(std::time::Duration::ZERO);
    app.model.outputs.record(recent);
    app.ui.render(&mut app.model, SMALL)?;
    assert!(
        app.ui
            .scene
            .words
            .iter()
            .any(|item| item.value == "Callback to last underrun report <0.1 ms")
    );
    assert!(
        app.ui
            .scene
            .words
            .iter()
            .all(|item| !item.value.contains("queued frames"))
    );
    recent.last_underrun_callback_gap = None;
    app.model.outputs.record(recent);
    app.ui.render(&mut app.model, SMALL)?;
    assert!(
        app.ui
            .scene
            .words
            .iter()
            .all(|item| !item.value.contains("Last device underrun") && !item.value.contains("underrun report"))
    );
    assert!(
        app.ui
            .scene
            .words
            .iter()
            .any(|item| item.value.contains("Output latency —"))
    );

    recent.underruns = UnderrunCounts::default();
    app.model.outputs.record(recent);
    app.ui.render(&mut app.model, SMALL)?;
    let labels = &app.ui.scene.words;
    assert!(labels.iter().any(|item| item.value.ends_with("  ·  0 underruns")));
    assert!(labels.iter().all(|item| !item.value.starts_with("Underruns  ·  ")));

    // No snapshot of another endpoint can be used to choose a format.
    app.model.outputs.probe.simulate(OutputKey::from_identifier("other"));
    assert!(app.model.apply(buffer, true, None).is_err());
    assert!(app.model.apply(rate, false, None).is_err());
    assert_eq!(app.model.profile.tuning(Some(key)).sample_rate, Some(48000));
    app.model.apply(Action::ResetTuning, false, None)?;
    assert_eq!(app.model.profile.device_keys().count(), 0);
    assert!(app.model.apply(rate, true, None).is_err());
    Ok(())
}

#[test]
fn buffer_retry_keeps_both_attempts_visible_beside_the_focused_setting() -> Result<()> {
    use crate::Language;
    use crate::outputs::{Control, RecentStream};
    use urg_client::audio::{Endpoint, OutputKey, StreamFormat};

    let mut app = settings()?;
    let key = OutputKey::from_identifier("buffer retry");
    app.model.page = Page::Device(key);
    app.model.outputs.devices.push(Endpoint {
        key: Some(key),
        name: "Private output".to_owned(),
        is_default: false,
    });
    app.model.outputs.probe.simulate(key);
    let first = RecentStream {
        key,
        format: StreamFormat {
            sample_rate: 44_100,
            buffer_frames: Some(128),
        },
        frames: Some(85),
        latency: None,
        underruns: UnderrunCounts { mixer: 0, backend: 3 },
        mixer_padding_frames: 0,
        last_underrun_queue: None,
        last_underrun_callback_gap: Some(std::time::Duration::from_micros(70_110)),
        recovered: false,
        is_test: false,
    };
    app.model.outputs.record(first);
    app.model.outputs.continued_on_auto(Some(key));
    let next = RecentStream {
        format: StreamFormat {
            sample_rate: 48_000,
            buffer_frames: None,
        },
        frames: Some(512),
        underruns: UnderrunCounts { mixer: 1, backend: 1 },
        mixer_padding_frames: 682,
        last_underrun_queue: Some(2560),
        last_underrun_callback_gap: Some(std::time::Duration::from_millis(2_970)),
        recovered: true,
        ..first
    };
    app.model.outputs.record(next);
    let buffer = Action::Tune(Control::Buffer);
    for language in [Language::English, Language::Chinese] {
        app.model.settings.language = language;
        let t = |zh, en| app.model.t(zh, en);
        let rows = [
            t(
                "重试前  ·  44100 Hz  ·  3 次欠载",
                "Before retry  ·  44100 Hz  ·  3 underruns",
            ),
            t(
                "缓冲请求 128  ·  最近回调 85",
                "Buffer request 128  ·  Last callback 85",
            ),
            t(
                "回调至上次欠载通知 ≈70.1 ms",
                "Callback to last underrun report ≈70.1 ms",
            ),
            t(
                "重试后  ·  48000 Hz  ·  启动已恢复",
                "After retry  ·  48000 Hz  ·  Startup recovered",
            ),
            t(
                "缓冲请求 自动  ·  最近回调 512",
                "Buffer request Auto  ·  Last callback 512",
            ),
            t("预计输出延迟 —  ·  2 次欠载", "Output latency —  ·  2 underruns"),
            t(
                "欠载  ·  混音 0 → 1  ·  设备 3 → 1",
                "Underruns  ·  Mix 0 → 1  ·  Device 3 → 1",
            ),
            t(
                "上次设备欠载  ·  2560 帧排队",
                "Last device underrun  ·  2560 queued frames",
            ),
            t(
                "回调至上次欠载通知 ≈2970.0 ms",
                "Callback to last underrun report ≈2970.0 ms",
            ),
            t(
                "混音缺口  ·  682 帧  ·  14.2 ms",
                "Mix shortfall  ·  682 frames  ·  14.2 ms",
            ),
        ];
        app.model.tell_output(t(
            "低延迟播放多次欠载，暂用自动缓冲",
            "Repeated underruns. Using Auto buffer for this playback.",
        ));
        for size in [
            SMALL,
            [321.0, 281.0],
            [320.0, 305.0],
            [320.0, 306.0],
            [320.0, 315.0],
            [320.0, 316.0],
            [480.0, 360.0],
            [640.0, 540.0],
            [1180.0, 795.0],
        ] {
            for focus in [None, Some(buffer)] {
                app.ui.focus = focus;
                app.model.settings_scroll = if focus.is_some() { 0.0 } else { f32::MAX };
                app.ui.render(&mut app.model, size)?;
                let picker = control(&app, buffer)?.area;
                let card = control(&app, Action::DismissNotice)?.area;
                let mut y = picker.bottom();
                for text in rows {
                    let word = app
                        .ui
                        .scene
                        .words
                        .iter()
                        .find(|word| word.value == text)
                        .with_context(|| format!("missing {text} at {size:?}"))?;
                    assert!(
                        word.area.y >= y - 0.01 && word.area.bottom() <= size[1],
                        "{text} at {size:?}"
                    );
                    assert!(crate::font::bundled_width(word) <= word.bounds.w, "{text} at {size:?}");
                    let overlap = card.intersection(word.bounds);
                    assert_eq!(overlap.w * overlap.h, 0.0);
                    y = word.area.bottom();
                }
            }
        }
        // A notice may cover the hint. Once dismissed its text must also
        // clear the two-pixel focus outline around the buffer picker.
        app.model.notice = None;
        app.ui.focus = Some(buffer);
        app.ui.render(&mut app.model, SMALL)?;
        let picker = control(&app, buffer)?.area;
        let hints = [
            app.model
                .t("仅本次有效，下次播放时生效", "Session only. Applies on next play."),
            app.model
                .t("更改音频参数可能影响其他应用", "Format changes may affect other apps."),
            app.model
                .t("仅此设备，下次播放时生效", "For this device on the next play."),
        ];
        let hint = app
            .ui
            .scene
            .words
            .iter()
            .find(|word| hints.contains(&word.value.as_str()))
            .context("device hint")?;
        assert!(hint.bounds.bottom() + 2.0 <= picker.y);
    }
    Ok(())
}

#[test]
fn fallback_notices_leave_the_last_playback_and_focused_buffer_visible() -> Result<()> {
    use crate::Language;
    use crate::outputs::{Control, RecentStream};
    use urg_client::audio::{Endpoint, OutputKey, StreamFormat};

    let mut app = settings()?;
    let key = OutputKey::from_identifier("fallback");
    app.model.page = Page::Device(key);
    app.model.outputs.devices.push(Endpoint {
        key: Some(key),
        name: "Default".to_owned(),
        is_default: true,
    });
    app.model.outputs.probe.simulate(key);
    let buffer = Action::Tune(Control::Buffer);
    for (queue, padding) in [(None, 0), (None, 1), (Some(1024), 0), (Some(1024), 480_001)] {
        let actual = StreamFormat {
            sample_rate: 48000,
            buffer_frames: Some(1024),
        };
        app.model.outputs.record(RecentStream {
            key,
            format: actual,
            frames: Some(682),
            latency: Some(std::time::Duration::from_millis(15)),
            underruns: UnderrunCounts {
                mixer: u64::from(padding > 0),
                backend: u64::from(queue.is_some() || padding == 0),
            },
            mixer_padding_frames: padding,
            last_underrun_queue: queue,
            last_underrun_callback_gap: None,
            recovered: false,
            is_test: false,
        });
        for language in [Language::English, Language::Chinese] {
            app.model.settings.language = language;
            for (device, rate) in [(true, 48000), (false, 44100), (true, 44100)] {
                let requested = crate::profile::devices::Tuning {
                    buffer: Some(crate::profile::devices::Buffer::Fixed(1024)),
                    sample_rate: Some(rate),
                    ..Default::default()
                };
                app.model.report_fallback(device, actual, requested);
                for size in [SMALL, [480.0, 360.0], [640.0, 540.0], [1180.0, 795.0]] {
                    for focus in [None, Some(buffer)] {
                        app.ui.focus = focus;
                        app.model.settings_scroll = f32::MAX;
                        app.ui.render(&mut app.model, size)?;
                        let card = control(&app, Action::DismissNotice)?.area;
                        if let Some(action) = focus {
                            assert_eq!(app.ui.focus, focus);
                            let overlap = card.intersection(control(&app, action)?.area);
                            assert_eq!(overlap.w * overlap.h, 0.0);
                        }
                        for text in ["48000 Hz", "682", "15.0 ms"] {
                            let words = &app.ui.scene.words;
                            assert!(words.iter().any(|word| word.value.contains(text)), "{text} at {size:?}");
                        }
                        if padding > 0 && queue.is_none() {
                            let mix_only = app
                                .model
                                .t("欠载  ·  混音 1  ·  设备 0", "Underruns  ·  Mix 1  ·  Device 0");
                            assert!(app.ui.scene.words.iter().any(|word| word.value == mix_only));
                        }
                        let label = app.model.t("混音缺口", "Mix shortfall");
                        let text = app.ui.scene.words.iter().find(|word| word.value.starts_with(label));
                        assert_eq!(text.is_some(), padding > 0);
                        if let Some(text) = text {
                            let duration = if padding == 1 { "<0.1 ms" } else { "10000.0 ms" };
                            assert!(text.value.ends_with(duration));
                            assert!(crate::font::bundled_width(text) <= text.bounds.w, "{}", text.value);
                        }
                        if queue.is_some() {
                            let label = app.model.t("上次设备欠载", "Last device underrun");
                            assert!(app.ui.scene.words.iter().any(|word| word.value.starts_with(label)));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn fallback_notices_identify_the_accepted_rate_and_buffer_request() -> Result<()> {
    use crate::Language;
    use crate::profile::devices::{Buffer, Tuning};
    use urg_client::audio::StreamFormat;

    let mut app = settings()?;
    let requested = Tuning {
        sample_rate: Some(44100),
        buffer: Some(Buffer::Fixed(256)),
        ..Tuning::default()
    };
    for language in [Language::English, Language::Chinese] {
        app.model.settings.language = language;
        for device in [false, true] {
            for (sample_rate, buffer_frames) in [(44100, None), (48000, Some(256)), (48000, None)] {
                let actual = StreamFormat {
                    sample_rate,
                    buffer_frames,
                };
                app.model.report_fallback(device, actual, requested);
                let message = &app.model.notice.as_ref().context("missing format fallback")?.0;
                let period = if buffer_frames.is_some() {
                    "256"
                } else {
                    app.model.t("自动", "Auto")
                };
                let label = app.model.t("缓冲请求", "Buffer request");
                assert!(message.contains(&format!("{sample_rate} Hz")), "{message}");
                assert!(message.contains(&format!("{label} {period}")), "{message}");
                assert_eq!(message.contains(app.model.t("备用输出", "Fallback output")), device);
            }
        }
    }
    Ok(())
}

#[test]
fn successful_play_retires_output_warnings_but_keeps_unrelated_notices() -> Result<()> {
    use crate::profile::devices::Tuning;
    use urg_client::audio::StreamFormat;

    let mut app = settings()?;
    let format = StreamFormat {
        sample_rate: 48000,
        buffer_frames: None,
    };
    let selected = Tuning::default();
    let rejected = Tuning {
        sample_rate: Some(44100),
        ..selected
    };
    app.model.report_fallback(true, format, selected);
    assert!(app.model.notice.is_some());
    app.model.report_fallback(false, format, selected);
    assert!(app.model.notice.is_none());

    app.model.report_fallback(true, format, rejected);
    assert!(app.model.notice.is_some());
    app.model.tell("Bookmark saved");
    app.model.report_fallback(false, format, selected);
    assert_eq!(
        app.model.notice.as_ref().context("bookmark confirmation")?.0,
        "Bookmark saved"
    );
    Ok(())
}

#[test]
fn choosing_an_output_clears_old_sound_trial_failures_only() -> Result<()> {
    let mut app = settings()?;
    app.model.page = Page::Calibration;
    app.model.settings.controls.music = 0.0;
    // No real endpoint is opened. This failure goes through the same window path as a lost device.
    app.dispatch(Action::Calibrate(Calibrate::Listen), false, None);
    assert!(app.model.notice.is_some());
    app.model.page = Page::Outputs;
    app.dispatch(Action::SelectOutput(None), false, None);
    assert_eq!(app.model.page, Page::Settings);
    assert!(app.model.notice.is_none());
    app.model.page = Page::Outputs;
    app.model.tell("Bookmark saved");
    app.dispatch(Action::SelectOutput(None), false, None);
    assert_eq!(
        app.model.notice.as_ref().context("bookmark confirmation")?.0,
        "Bookmark saved"
    );
    Ok(())
}

#[test]
fn layout_characters_are_text_and_repeated_enter_does_not_change_the_report() -> Result<()> {
    use crate::diagnostics::Field;

    let mut app = settings()?;
    app.key(KeyCode::KeyL, false);
    app.dispatch(Action::Log(Log::Show(LogMode::Draft)), false, None);
    app.dispatch(Action::Log(Log::Edit(Field::Description)), false, None);
    app.ime(Ime::Commit("1".into()));
    // Some keyboard layouts report AltGr as Control+Alt.
    app.modifiers = ModifiersState::CONTROL | ModifiersState::ALT;
    app.keyboard(KeyCode::KeyA, Some("ą"), false);
    app.modifiers = ModifiersState::SHIFT;
    app.keyboard(KeyCode::Enter, Some("\n"), false);
    app.keyboard(KeyCode::Enter, Some("\n"), true);
    assert_eq!(app.model.logs.fields.value(Field::Description), "1ą\n");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires pulseaudio and libasound2-plugins, uses a private audio server"]
fn sound_test_stops_on_escape_touch_and_focus_loss_without_leaving_the_device() -> Result<()> {
    use crate::private_audio as private;

    fn finish(app: &mut App) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.model.outputs.busy() {
            app.poll_model();
            assert!(Instant::now() < deadline);
            std::thread::sleep(private::POLL);
        }
    }

    private::isolated(
        "window::tests::sound_test_stops_on_escape_touch_and_focus_loss_without_leaving_the_device",
        |_| {
            let _server = private::Server::start()?;
            let mut app = settings()?;
            app.dispatch(Action::Page(Page::Outputs), false, None);
            finish(&mut app);
            let key = app
                .model
                .outputs
                .devices
                .iter()
                .find(|device| !device.is_default)
                .and_then(|device| device.key)
                .context("missing private output")?;
            app.dispatch(Action::Page(Page::Device(key)), false, None);
            finish(&mut app);
            let test = Action::TestOutput(key);
            for step in 0..3 {
                app.ui.render(&mut app.model, SMALL)?;
                app.ui.focus = Some(test);
                app.key(KeyCode::Enter, false);
                app.ui.render(&mut app.model, SMALL)?;
                assert_eq!(app.ui.focus, Some(Action::StopOutputTest));
                app.key(KeyCode::Escape, true);
                assert!(app.model.testing_output());
                match step {
                    0 => app.key(KeyCode::Escape, false),
                    1 => {
                        let rect = control(&app, Action::StopOutputTest)?.area;
                        let point = [rect.cx(), rect.cy()];
                        app.touch(1, Started, point);
                        app.touch(1, Ended, point);
                    }
                    _ => app.interrupted(),
                }
                assert!(!app.model.testing_output());
                finish(&mut app);
                app.ui.render(&mut app.model, SMALL)?;
                if step == 0 {
                    assert_eq!(app.ui.focus, Some(test));
                }
                assert_eq!(app.model.page, Page::Device(key));
                assert!(app.model.outputs.reading(key).is_none());
                assert!(app.model.notice.is_none());
                control(&app, test)?;
            }
            Ok(())
        },
    )
}
