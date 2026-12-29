//! Pointer, touch, and input method behavior in text fields.

use super::*;

#[test]
fn tapping_blank_space_after_search_restores_shortcuts_like_a_click() -> Result<()> {
    for touch in [false, true] {
        let mut app = library()?;
        app.dispatch(Action::Browse(Browse::Search), false, None);
        app.ime(Ime::Commit("曲库".into()));
        app.ui.render(&mut app.model, SMALL)?;
        let margin = [3.0, 140.0];
        assert!(app.ui.hit(margin).is_none());
        if touch {
            app.touch(1, Started, margin);
            app.touch(1, Ended, [4.0, 142.0]);
        } else {
            app.ui.mouse = Some(margin);
            app.press(false);
            app.end_drag();
        }
        app.keyboard(KeyCode::KeyM, Some("m"), false);
        assert_eq!(app.model.library.browser.text, "曲库", "touch = {touch}");
        assert_eq!(app.model.page, Page::Settings);
    }
    Ok(())
}

#[test]
fn cancelling_or_swiping_from_the_margin_preserves_the_report_editor() -> Result<()> {
    use crate::diagnostics::Field;

    let mut app = settings()?;
    app.key(KeyCode::KeyL, false);
    app.dispatch(Action::Log(Log::Show(LogMode::Draft)), false, None);
    let edit = Action::Log(Log::Edit(Field::Description));
    app.dispatch(edit, false, None);
    app.ime(Ime::Commit("草稿".into()));
    app.ui.render(&mut app.model, SMALL)?;
    let margin = [3.0, 140.0];
    assert!(app.ui.hit(margin).is_none());
    app.touch(1, Started, margin);
    app.touch(1, Cancelled, margin);
    assert_eq!(app.ui.focus, Some(edit));
    app.touch(2, Started, margin);
    app.touch(2, Ended, [3.0, 80.0]);
    assert!(app.ui.focus.is_none());
    assert_eq!(app.input_action(), Some(edit));
    app.ime(Ime::Commit("保留".into()));
    app.ui.render(&mut app.model, SMALL)?;
    app.touch(3, Started, margin);
    app.touch(3, Ended, margin);
    assert!(app.input_action().is_none());
    app.ime(Ime::Commit("迟到".into()));
    assert_eq!(app.model.logs.fields.value(Field::Description), "草稿保留");
    Ok(())
}

#[test]
fn a_pointer_can_insert_at_the_start_and_extend_an_existing_selection() -> Result<()> {
    let mut app = library()?;
    let search = Action::Browse(Browse::Search);
    app.dispatch(search, false, None);
    app.ime(Ime::Commit("曲库".into()));
    app.ui.render(&mut app.model, SMALL)?;
    let area = control(&app, search)?.area;
    app.ui.mouse = Some([area.x + 2.0, area.cy()]);
    app.press(false);
    app.end_drag();
    app.keyboard(KeyCode::KeyA, Some("A"), false);
    assert_eq!(app.model.library.browser.text, "A曲库");
    app.ui.render(&mut app.model, SMALL)?;
    app.modifiers = ModifiersState::SHIFT;
    app.ui.mouse = Some([area.right() - 2.0, area.cy()]);
    app.press(true);
    app.end_drag();
    let browser = &app.model.library.browser;
    assert_eq!(browser.editor.selected(&browser.text), "曲库");
    Ok(())
}

#[test]
fn tapping_the_start_of_a_report_field_preserves_the_rest_of_the_draft() -> Result<()> {
    use crate::diagnostics::Field;

    let mut app = settings()?;
    app.key(KeyCode::KeyL, false);
    app.dispatch(Action::Log(Log::Show(LogMode::Draft)), false, None);
    let edit = Action::Log(Log::Edit(Field::Description));
    app.dispatch(edit, false, None);
    app.ime(Ime::Commit("第二行\n🌙".into()));
    app.ui.render(&mut app.model, SMALL)?;
    let area = control(&app, edit)?.area;
    let point = [area.x + 2.0, area.cy()];
    app.touch(3, Started, point);
    app.touch(3, Ended, point);
    app.ime(Ime::Commit("第一行\n".into()));
    assert_eq!(app.model.logs.fields.value(Field::Description), "第一行\n第二行\n🌙");
    Ok(())
}

#[test]
fn dragging_keeps_the_press_anchor_when_the_input_method_becomes_available() -> Result<()> {
    let mut app = library()?;
    let search = Action::Browse(Browse::Search);
    app.dispatch(search, false, None);
    app.ime(Ime::Commit("A曲库".into()));
    app.keyboard(KeyCode::Escape, None, false);
    app.ui.render(&mut app.model, SMALL)?;
    let area = control(&app, search)?.area;
    app.ui.mouse = Some([area.x + 2.0, area.cy()]);
    app.press(false);
    app.ime(Ime::Enabled);
    let drag = app.drag.context("the press should still be active")?;
    app.place_text(drag.action, area.right() - 2.0, true);
    app.end_drag();
    let browser = &app.model.library.browser;
    assert_eq!(browser.editor.selected(&browser.text), "A曲库");
    app.ime(Ime::Preedit("保留".into(), Some((3, 3))));
    app.ui.render(&mut app.model, SMALL)?;
    let (word, byte) = app.ui.ime_target().context("missing IME anchor")?;
    assert_eq!(&app.ui.scene.words[word].value[..byte], "保");
    app.press(false);
    app.end_drag();
    app.ime(Ime::Commit("替换".into()));
    assert_eq!(app.model.library.browser.text, "替换");
    app.keyboard(KeyCode::Escape, None, false);
    app.ui.render(&mut app.model, SMALL)?;
    assert!(app.ui.ime_target().is_none());
    Ok(())
}

/// Exercise the current software renderer and font cache in the same event loop
/// as the presentation test. winit allows only one event loop in the process.
#[cfg(any(target_os = "linux", windows))]
pub(super) fn drawn_field(app: &mut App) -> Result<()> {
    fn point(app: &App, byte: usize) -> Result<PhysicalPosition<f64>> {
        let screen = app.screen.as_ref().context("missing editor window")?;
        let input = app.ui.inputs.first().context("missing search field")?;
        let scene = &app.ui.scene;
        let area = scene.words[input.word].area;
        let x = (1..area.w as u32)
            .map(|step| area.x + step as f32)
            .find(|&x| {
                screen
                    .field_hit(scene, input.word, x)
                    .is_some_and(|at| input.offsets.source(at) == byte)
            })
            .context("no glyph edge for the requested byte")?;
        let scale = screen.window.scale_factor();
        Ok(PhysicalPosition::new(
            f64::from(x) * scale,
            f64::from(area.cy()) * scale,
        ))
    }

    app.dispatch(Action::Page(Page::Library), false, None);
    app.dispatch(Action::Browse(Browse::Search), false, None);
    app.ime(Ime::Commit("WiW曲".into()));
    assert!(app.paint()?);
    app.pointer(point(app, 1)?);
    app.press(false);
    assert!(app.paint()?);
    app.pointer(point(app, 3)?);
    app.end_drag();
    let browser = &app.model.library.browser;
    assert_eq!(browser.editor.selected(&browser.text), "iW");
    app.ime(Ime::Preedit("输入".into(), Some((3, 3))));
    assert!(app.paint()?);
    let (index, byte) = app.ui.ime_target().context("missing preedit position")?;
    assert_eq!(&app.ui.scene.words[index].value[..byte], "W输");
    app.ime(Ime::Commit("音".into()));
    assert!(app.paint()?);
    assert_eq!(app.model.library.browser.text, "W音曲");
    app.keyboard(KeyCode::Escape, None, false);
    Ok(())
}
