//! The layout editor moves the parts of the HUD, snaps them and keeps where they were let go (D819).

use super::*;
use crate::scene::Rect;
use urg_client::hud::Part;

const LARGE: [f32; 2] = [1280.0, 800.0];

fn editing() -> Result<App> {
    let mut app = selection::library()?;
    let root = tempfile::tempdir()?;
    // Two empty beats first, so nothing has been counted at the start.
    let chart = root.path().join("Layout.txt");
    std::fs::write(&chart, "&title=Layout\n&inote_5=(120){4},,1,2,E\n")?;
    app.selected(&[chart]);
    drain(&mut app);
    assert_eq!(app.model.page, Page::Player);
    app.ui.render(&mut app.model, LARGE)?;
    assert!(!app.ui.hits.iter().any(|hit| matches!(hit.action, Action::MovePart(_))));
    app.pointer_action(control(&app, Action::EditLayout)?.action, false, None);
    assert!(app.model.editing_layout);
    app.ui.render(&mut app.model, LARGE)?;
    Ok(app)
}

fn area(app: &App, part: Part) -> Result<Rect> {
    app.ui.hud_box(part).context("drawn part")
}

/// Hold `part` by its middle, move it by `by` and let it go, drawing a frame in between as the window does.
fn drag(app: &mut App, part: Part, by: [f32; 2]) -> Result<()> {
    let from = area(app, part)?;
    let start = [from.cx(), from.cy()];
    assert_eq!(app.ui.hit(start).map(|hit| hit.action), Some(Action::MovePart(part)));
    app.touch(9, Started, start);
    app.touch(9, Moved, [start[0] + by[0], start[1] + by[1]]);
    app.ui.render(&mut app.model, LARGE)?;
    app.touch(9, Ended, [start[0] + by[0], start[1] + by[1]]);
    app.ui.render(&mut app.model, LARGE)?;
    Ok(())
}

#[test]
fn every_part_can_be_held_over_its_own_buttons_and_stays_where_it_is_let_go() -> Result<()> {
    let mut app = editing()?;
    for part in Part::ALL {
        let held = control(&app, Action::MovePart(part))?.area;
        assert!(
            held.contains([area(&app, part)?.cx(), area(&app, part)?.cy()]),
            "{part:?}"
        );
    }
    // The view switch sits inside the difficulty part, which is held rather than pressed.
    let difficulty = area(&app, Part::Difficulty)?;
    let view = song_view(&app);
    app.touch(3, Started, [difficulty.cx(), difficulty.bottom() - 8.0]);
    app.touch(3, Ended, [difficulty.cx(), difficulty.bottom() - 8.0]);
    assert_eq!(song_view(&app), view);

    let before = area(&app, Part::Score)?;
    drag(&mut app, Part::Score, [-420.0, 170.0])?;
    let after = area(&app, Part::Score)?;
    assert!((after.x - (before.x - 420.0)).abs() <= 8.0, "{after:?}");
    assert!((after.y - (before.y + 170.0)).abs() <= 8.0, "{after:?}");
    assert!(app.model.settings.hud_layout.is_moved(Part::Score));
    assert!(!app.model.settings.hud_layout.is_moved(Part::Title));

    // Leaving the editor keeps the place, and the score is drawn there.
    app.key(KeyCode::Escape, false);
    assert!(!app.model.editing_layout);
    app.ui.render(&mut app.model, LARGE)?;
    assert_eq!(area(&app, Part::Score)?, after);
    assert!(!app.ui.hits.iter().any(|hit| matches!(hit.action, Action::MovePart(_))));
    Ok(())
}

fn song_view(app: &App) -> Option<PlayfieldKind> {
    app.model.song.as_ref().map(|song| song.player.view().field())
}

#[test]
fn a_part_snaps_to_the_middle_of_another_and_returns_on_reset() -> Result<()> {
    let mut app = editing()?;
    let combo = area(&app, Part::Combo)?;
    let score = area(&app, Part::Score)?;
    let original = area(&app, Part::Title)?;
    // Five pixels off the combo's middle is close enough to snap onto it.
    drag(&mut app, Part::Score, [combo.cx() + 5.0 - score.cx(), 120.0])?;
    assert!((area(&app, Part::Score)?.cx() - combo.cx()).abs() < 0.01);
    drag(&mut app, Part::Title, [300.0, 300.0])?;
    assert_ne!(area(&app, Part::Title)?, original);

    app.pointer_action(control(&app, Action::ResetLayout)?.action, false, None);
    assert!(app.model.settings.hud_layout.is_default());
    app.ui.render(&mut app.model, LARGE)?;
    assert_eq!(area(&app, Part::Score)?, score);
    assert_eq!(area(&app, Part::Title)?, original);
    Ok(())
}

#[test]
fn a_moved_part_keeps_its_place_in_proportion_in_a_larger_window_and_leaving_the_player_ends_editing() -> Result<()> {
    let mut app = editing()?;
    drag(&mut app, Part::Status, [500.0, -300.0])?;
    let small = area(&app, Part::Status)?;
    app.ui.render(&mut app.model, [1600.0, 1000.0])?;
    let large = app.ui.hud_box(Part::Status).context("drawn part")?;
    assert!(large.x > small.x && large.y > small.y, "{small:?} {large:?}");
    assert!(large.right() < 1600.0 && large.bottom() < 1000.0);

    app.pointer_action(Action::Page(Page::Library), false, None);
    assert!(!app.model.editing_layout);
    Ok(())
}

#[test]
fn a_second_finger_or_a_cancelled_touch_never_moves_a_part() -> Result<()> {
    let mut app = editing()?;
    let score = area(&app, Part::Score)?;
    app.touch(1, Started, [score.cx(), score.cy()]);
    app.touch(2, Started, [score.cx() - 300.0, score.cy() + 200.0]);
    app.touch(2, Moved, [score.cx() - 280.0, score.cy() + 220.0]);
    app.touch(1, Moved, [score.cx() - 200.0, score.cy() + 100.0]);
    app.ui.render(&mut app.model, LARGE)?;
    app.touch(1, Cancelled, [score.cx() - 200.0, score.cy() + 100.0]);
    app.touch(2, Ended, [score.cx() - 280.0, score.cy() + 220.0]);
    app.ui.render(&mut app.model, LARGE)?;
    assert!(app.model.settings.hud_layout.is_default());
    assert_eq!(area(&app, Part::Score)?, score);
    Ok(())
}

fn stage(app: &App) -> Result<Rect> {
    app.ui
        .scene
        .layers
        .iter()
        .find_map(|layer| match layer {
            crate::scene::Layer::Stage(rect, _) => Some(*rect),
            _ => None,
        })
        .context("stage")
}

#[test]
fn a_part_pulled_to_an_edge_docks_there_and_the_chart_moves_out_of_its_way() -> Result<()> {
    use urg_client::hud::Side;
    let mut app = editing()?;
    let before = stage(&app)?;
    let score = area(&app, Part::Score)?;
    // Hold the score and pull the pointer to the stage's right edge.
    let start = [score.cx(), score.cy()];
    let edge = before.right() - 4.0;
    app.touch(4, Started, start);
    app.touch(4, Moved, [edge, start[1] + 150.0]);
    // The chart already makes room while the part is held, from the frame after the one that placed it.
    app.ui.render(&mut app.model, LARGE)?;
    app.ui.render(&mut app.model, LARGE)?;
    assert!(stage(&app)?.right() < before.right());
    app.touch(4, Ended, [edge, start[1] + 150.0]);
    app.ui.render(&mut app.model, LARGE)?;
    assert_eq!(app.model.settings.hud_layout.side(Part::Score), Some(Side::Right));
    let docked = area(&app, Part::Score)?;
    let chart = stage(&app)?;
    assert!(chart.right() <= docked.x, "{chart:?} {docked:?}");
    assert!(docked.y > score.y + 100.0);
    // The strip stays when the editor closes, and Reset gives the stage back.
    app.key(KeyCode::Escape, false);
    app.ui.render(&mut app.model, LARGE)?;
    assert_eq!(stage(&app)?, chart);
    app.pointer_action(Action::EditLayout, false, None);
    app.pointer_action(Action::ResetLayout, false, None);
    app.ui.render(&mut app.model, LARGE)?;
    assert_eq!(stage(&app)?, before);
    Ok(())
}

#[test]
fn the_editor_shows_a_sample_combo_where_there_is_no_count_yet() -> Result<()> {
    // The ring's combo lies on its disc, drawn with the stage.
    let combo = |app: &App| -> Vec<String> {
        let words = app.ui.scene.floor.iter().map(|(label, ..)| label.text.clone());
        words.filter(|text| text.chars().all(|c| c.is_ascii_digit())).collect()
    };
    let mut app = editing()?;
    assert_eq!(combo(&app), ["123"]);
    app.key(KeyCode::Escape, false);
    app.ui.render(&mut app.model, LARGE)?;
    assert!(combo(&app).is_empty());
    // A real count is shown as it is.
    app.pointer_action(Action::End, false, None);
    app.pointer_action(Action::EditLayout, false, None);
    app.ui.render(&mut app.model, LARGE)?;
    assert_eq!(combo(&app), ["2"]);
    Ok(())
}
