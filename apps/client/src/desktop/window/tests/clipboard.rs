//! Exercise text shortcuts with an X11 clipboard that cannot see the user's selections.

use std::{env, process::Command};

use super::*;
use crate::diagnostics::{Export, Field};

#[test]
#[ignore = "needs xvfb-run for a private X11 clipboard"]
fn cut_and_paste_only_committed_selections() -> Result<()> {
    const NAME: &str = "window::tests::clipboard::cut_and_paste_only_committed_selections";
    const CHILD: &str = "URG_PRIVATE_CLIPBOARD_TEST";
    match env::var(CHILD).as_deref() {
        Ok("unavailable") => return unavailable(),
        Ok("private") => {}
        _ => {
            let dir = tempfile::tempdir()?;
            for mode in ["unavailable", "private"] {
                // Never inherit a real or shared clipboard, even if the suite already uses Xvfb.
                let mut command = if mode == "private" {
                    let mut runner = Command::new("xvfb-run");
                    runner.args(["-a", "-s", "-screen 0 640x480x24 -nolisten tcp"]);
                    runner.arg(env::current_exe()?);
                    runner
                } else {
                    Command::new(env::current_exe()?)
                };
                let output = command
                    .args(["--ignored", "--exact", NAME, "--nocapture"])
                    .env(CHILD, mode)
                    .env_remove("DISPLAY")
                    .env_remove("WAYLAND_DISPLAY")
                    .env_remove("WAYLAND_SOCKET")
                    .env("HOME", dir.path())
                    .env("XDG_RUNTIME_DIR", dir.path())
                    .output()?;
                let stdout = String::from_utf8_lossy(&output.stdout);
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(
                    output.status.success() && stdout.contains("1 passed"),
                    "{mode} {stdout} {stderr}"
                );
            }
            return Ok(());
        }
    }

    let mut external = arboard::Clipboard::new()?;
    external.set_text("a曲e\u{301}")?;
    let mut app = library()?;
    app.dispatch(Action::Browse(Browse::Search), false, None);
    app.modifiers = ModifiersState::CONTROL | ModifiersState::ALT;
    app.keyboard(KeyCode::KeyV, Some("@"), false);
    assert_eq!(app.model.library.browser.text, "@");
    assert!(app.clipboard.is_none());
    app.modifiers = ModifiersState::CONTROL;
    app.keyboard(KeyCode::KeyA, None, false);
    app.keyboard(KeyCode::KeyV, None, false);
    app.keyboard(KeyCode::KeyV, None, true);
    assert_eq!(app.model.library.browser.text, "a曲e\u{301}");
    app.modifiers = ModifiersState::SHIFT;
    app.keyboard(KeyCode::ArrowLeft, None, false);
    app.modifiers = ModifiersState::CONTROL;
    app.keyboard(KeyCode::KeyC, None, false);
    assert_eq!(external.get_text()?, "e\u{301}");
    app.ime(Ime::Preedit("候选".into(), None));
    app.keyboard(KeyCode::KeyX, None, false);
    assert_eq!(app.model.library.browser.text, "a曲e\u{301}");
    app.ime(Ime::Preedit(String::new(), None));
    external.set_text("unchanged")?;
    app.keyboard(KeyCode::KeyX, None, false);
    assert_eq!(external.get_text()?, "e\u{301}");
    assert_eq!(app.model.library.browser.text, "a曲");
    app.keyboard(KeyCode::KeyA, None, false);
    external.set_text("曲".repeat(129))?;
    app.keyboard(KeyCode::KeyV, None, false);
    assert_eq!(app.model.library.browser.text, "a曲");
    external.set_text("Unary")?;
    app.keyboard(KeyCode::KeyV, None, false);
    assert_eq!(app.model.library.browser.text, "Unary");
    assert!(!app.model.library.browser.hits.is_empty());

    let mut log = settings()?;
    log.key(KeyCode::KeyL, false);
    log.dispatch(Action::Log(Log::Show(LogMode::Draft)), false, None);
    log.dispatch(Action::Log(Log::Edit(Field::Description)), false, None);
    log.modifiers = ModifiersState::SUPER;
    external.set_text("first\r\n第二行")?;
    log.keyboard(KeyCode::KeyV, None, false);
    assert_eq!(log.model.logs.fields.value(Field::Description), "first\n第二行");
    log.keyboard(KeyCode::KeyA, None, false);
    log.keyboard(KeyCode::KeyX, None, false);
    assert_eq!(external.get_text()?, "first\n第二行");
    assert!(log.model.logs.fields.value(Field::Description).is_empty());
    log.dispatch(Action::Log(Log::Show(LogMode::Runtime)), false, None);
    let runtime = log.model.logs.export(Export::Runtime)?;
    log.dispatch(Action::Log(Log::Copy(Export::Runtime)), false, None);
    assert_eq!(external.get_text()?, runtime);
    log.dispatch(Action::Log(Log::Show(LogMode::Draft)), false, None);
    log.dispatch(Action::Log(Log::Edit(Field::Description)), false, None);
    log.ime(Ime::Commit("sample player@example.com".into()));
    log.dispatch(Action::Log(Log::Show(LogMode::Preview)), false, None);
    let reviewed = log.model.logs.export(Export::Report)?;
    assert!(reviewed.contains("sample") && !reviewed.contains("example.com"));
    log.dispatch(Action::Log(Log::Copy(Export::Report)), false, None);
    assert_eq!(external.get_text()?, reviewed);
    log.dispatch(Action::Log(Log::Show(LogMode::Draft)), false, None);
    log.dispatch(Action::Log(Log::Edit(Field::Description)), false, None);
    log.model.notice = None;
    external.set_text("not replaced")?;
    log.dispatch(Action::Log(Log::Copy(Export::Report)), false, None);
    assert_eq!(external.get_text()?, "not replaced");
    assert_eq!(log.model.logs.fields.active, Some(Field::Description));
    assert!(log.model.notice.is_none());
    log.model.settings.monitor = true;
    log.model.sync_history.observe(100.0, 1.5, -30, Some(2.5));
    log.dispatch(Action::Page(Page::Sync), false, None);
    let summary = log.model.sync_export()?;
    log.dispatch(Action::CopySync, false, None);
    assert_eq!(external.get_text()?, summary);
    log.dispatch(Action::ClearSync, false, None);
    external.set_text("unchanged")?;
    log.dispatch(Action::CopySync, false, None);
    assert_eq!(external.get_text()?, "unchanged");
    Ok(())
}

fn unavailable() -> Result<()> {
    let mut app = library()?;
    app.dispatch(Action::Browse(Browse::Search), false, None);
    app.ime(Ime::Commit("keep".into()));
    app.modifiers = ModifiersState::CONTROL;
    app.keyboard(KeyCode::KeyA, None, false);
    let mut log = settings()?;
    log.key(KeyCode::KeyL, false);
    log.dispatch(Action::Log(Log::Show(LogMode::Runtime)), false, None);
    log.dispatch(Action::Log(Log::Copy(Export::Runtime)), false, None);
    let message = &log.model.notice.as_ref().context("missing copy notice")?.0;
    assert_eq!(message, "Copy failed. Save a file instead.");
    assert!(log.model.logs.export(Export::Runtime)?.contains("[environment]"));
    for (code, expected) in [
        (KeyCode::KeyC, "Copy failed."),
        (KeyCode::KeyX, "Copy failed."),
        (KeyCode::KeyV, "Cannot paste text."),
    ] {
        app.keyboard(code, None, false);
        assert_eq!(app.model.notice.as_ref().context("missing error")?.0, expected);
        let browser = &app.model.library.browser;
        assert_eq!(browser.text, "keep");
        assert_eq!(browser.editor.selected(&browser.text), "keep");
    }
    Ok(())
}
