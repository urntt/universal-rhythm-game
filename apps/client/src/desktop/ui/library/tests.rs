use anyhow::Context;
use clap::Parser;

use super::*;
use crate::Options;

fn library(count: usize) -> Result<Model> {
    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--language", "en"])?)?;
    let library = &mut model.library;
    let seed = library
        .entries
        .iter()
        .find(|item| item.card.format == "adx")
        .context("ADX")?
        .clone();
    library.entries = (0..count)
        .map(|i| {
            let mut entry = seed.clone();
            entry.card.id = format!("local-{i}");
            entry.card.title = format!("Track {i:05}");
            entry.card.source = "local".into();
            entry.last_opened = Some((count - i) as i64);
            if i % 3 == 1 {
                entry.ids.truncate(1);
                entry.card.levels.truncate(1);
                entry.selected.clone_from(&entry.ids[0]);
            }
            entry
        })
        .collect();
    library.browser.refresh(&library.entries);
    Ok(model)
}

fn pick(card: usize, level: usize) -> Action {
    Action::Browse(Command::Pick(card, level))
}

#[test]
fn only_nearby_library_controls_are_materialized() -> Result<()> {
    let mut model = library(10_001)?;
    let mut ui = Ui::default();
    ui.render(&mut model, [1280.0, 800.0])?;
    let middle = ui.scroll_limit * 0.5;
    model.library.browser.scroll = middle;
    ui.render(&mut model, [1280.0, 800.0])?;
    assert!(
        ui.hits
            .iter()
            .any(|hit| matches!(hit.action, Action::Browse(Command::Pick(..))))
    );
    assert!(ui.stops.len() < 64, "{} tab stops per frame", ui.stops.len());
    Ok(())
}

#[test]
fn rapid_tabs_reveal_remote_difficulties_across_variable_rows() -> Result<()> {
    let mut model = library(501)?;
    let mut ui = Ui::default();
    for size in [[320.0, 280.0], [1280.0, 800.0], [900.0, 350.0]] {
        ui.focus = None;
        model.library.browser.scroll = 0.0;
        ui.render(&mut model, size)?;
        ui.tab(true);
        assert_eq!(ui.focus, Some(pick(500, 4)));
        ui.render(&mut model, size)?;
        assert!(ui.action_area(pick(500, 4)).is_some());
        ui.tab(false);
        assert_eq!(ui.focus, Some(ui.hits[0].action));

        // A fast key repeat can move across several cards before the next redraw.
        ui.focus = Some(pick(222, 3));
        for _ in 0..8 {
            ui.tab(false);
        }
        assert_eq!(ui.focus, Some(pick(225, 0)));
        ui.render(&mut model, size)?;
        assert!(ui.action_area(pick(225, 0)).is_some());
        for _ in 0..8 {
            ui.tab(true);
        }
        assert_eq!(ui.focus, Some(pick(222, 3)));
        ui.render(&mut model, size)?;
        assert!(ui.action_area(pick(222, 3)).is_some());
    }
    Ok(())
}

#[test]
fn resizing_and_reordering_preserve_the_right_package() -> Result<()> {
    let mut model = library(301)?;
    let mut ui = Ui::default();
    let wide = [1280.0, 800.0];
    let narrow = [390.0, 844.0];
    ui.render(&mut model, wide)?;
    model.library.browser.scroll = ui.library_rows.as_ref().context("library rows")?.starts[70] + 8.0;
    ui.render(&mut model, wide)?;
    let first = |ui: &Ui| {
        ui.scene
            .words
            .iter()
            .find(|word| word.value.starts_with("Track "))
            .map(|word| word.value.clone())
    };
    let expected = first(&ui).context("visible package")?;
    assert_eq!(expected, "Track 00140");
    ui.render(&mut model, narrow)?;
    assert_eq!(first(&ui).as_ref(), Some(&expected));

    let entry = &model.library.entries[299];
    let key = entry.card.id.clone();
    let level = entry.ids[4].clone();
    ui.focus = Some(Action::Browse(model.library.focus_target(&key, &level)));
    ui.render(&mut model, narrow)?;
    assert!(ui.action_area(pick(299, 4)).is_some());

    // An edit can reorder the same set of results, even at an unchanged size.
    model.library.entries[299].last_opened = Some(1000);
    model.library.browser.refresh(&model.library.entries);
    ui.render(&mut model, narrow)?;
    assert!(ui.action_area(pick(299, 4)).is_some());
    ui.tab(false);
    assert_eq!(ui.focus, Some(pick(0, 0)));
    ui.render(&mut model, narrow)?;
    assert!(ui.action_area(pick(0, 0)).is_some());

    model.library.browser.text = "Track 00300".into();
    model.library.browser.refresh(&model.library.entries);
    ui.render(&mut model, narrow)?;
    assert_eq!(ui.focus, None);
    ui.tab(true);
    assert_eq!(ui.focus, Some(pick(300, 4)));
    model.library.browser.text = "missing".into();
    model.library.browser.refresh(&model.library.entries);
    ui.render(&mut model, wide)?;
    assert_eq!(ui.focus, None);
    assert!(ui.library_rows.is_none());
    Ok(())
}

#[test]
fn filtered_levels_keep_their_original_indices_in_both_directions() -> Result<()> {
    let mut model = library(3)?;
    let mut ui = Ui::default();
    model.library.browser.hits = [
        SearchHit {
            card: 2,
            levels: vec![1, 4],
        },
        SearchHit {
            card: 0,
            levels: vec![3],
        },
    ]
    .into();
    ui.render(&mut model, [320.0, 280.0])?;
    let order = [pick(2, 1), pick(2, 4), pick(0, 3)];
    for &action in order.iter().rev() {
        ui.tab(true);
        assert_eq!(ui.focus, Some(action));
    }
    ui.tab(true);
    assert!(!matches!(ui.focus, Some(Action::Browse(Command::Pick(..)))));
    for &action in &order {
        ui.tab(false);
        assert_eq!(ui.focus, Some(action));
    }
    model.page = Page::Settings;
    ui.render(&mut model, [320.0, 280.0])?;
    assert!(ui.library_rows.is_none());
    assert!(ui.focus.is_none());
    Ok(())
}

#[test]
fn resizing_in_the_gap_preserves_the_next_visible_card() -> Result<()> {
    let mut model = library(501)?;
    let mut ui = Ui::default();
    ui.render(&mut model, [1280.0, 800.0])?;
    let rows = ui.library_rows.as_ref().context("wide rows")?;
    // Only the gap is visible above row 70. Both cards from row 69 have left the screen.
    model.library.browser.scroll = rows.starts[70] + INSET - GAP * 0.5;
    ui.render(&mut model, [390.0, 844.0])?;
    let rows = ui.library_rows.as_ref().context("narrow rows")?;
    let offset = rows.starts[140] + INSET - model.library.browser.scroll;
    assert!((0.0..=GAP).contains(&offset), "first visible package moved by {offset}");
    Ok(())
}

#[test]
fn editing_reuses_the_order_and_replacing_entries_discards_their_search_text() -> Result<()> {
    use crate::editor::{Destination, Edit};

    let mut model = library(40)?;
    let library = &mut model.library;
    library.entries[6].card.title = "ﾌﾞﾙｰ".into();
    library.entries[6].card.favorite = true;
    library.entries[14].card.title = "ブルー".into();
    let browser = &mut library.browser;
    let entries = &mut library.entries;
    browser.refresh(entries);
    let initial = Arc::clone(&browser.hits);
    let cards = |browser: &crate::library::Browser| browser.hits.iter().map(|hit| hit.card).collect::<Vec<_>>();
    browser.control(Command::Search, false, None, entries);
    browser.edit(Edit::Insert("ぶるー"), entries);
    assert_eq!(cards(browser), [6, 14]);
    browser.edit(Edit::SelectAll, entries);
    browser.edit(Edit::Delete(Destination::Previous), entries);
    assert!(Arc::ptr_eq(&initial, &browser.hits));
    browser.edit(Edit::Insert("ﾌﾞﾙｰ"), entries);
    browser.control(Command::Filter, false, None, entries);
    assert_eq!(cards(browser), [6]);
    browser.control(Command::Order, false, None, entries);
    assert_eq!(cards(browser), [6]);

    // A restore can replace every field without changing the number or IDs of the entries.
    entries[6].card.title = "New".into();
    entries[14].card.favorite = true;
    browser.refresh(entries);
    assert_eq!(cards(browser), [14]);
    browser.control(Command::Reset, false, None, entries);
    assert_eq!(browser.hits.len(), entries.len());
    browser.control(Command::Search, false, None, entries);
    browser.edit(Edit::Insert("new"), entries);
    assert_eq!(cards(browser), [6]);
    Ok(())
}

#[test]
fn typing_into_an_empty_filter_keeps_the_same_empty_result() -> Result<()> {
    use crate::editor::Edit;

    let mut model = library(5)?;
    let library = &mut model.library;
    let browser = &mut library.browser;
    browser.control(Command::Filter, false, None, &library.entries);
    assert!(browser.hits.is_empty());
    let initial = Arc::clone(&browser.hits);
    browser.control(Command::Search, false, None, &library.entries);
    browser.edit(Edit::Insert("Track"), &library.entries);
    assert!(Arc::ptr_eq(&initial, &browser.hits));
    browser.control(Command::Filter, true, None, &library.entries);
    assert_eq!(browser.hits.len(), library.entries.len());
    Ok(())
}
