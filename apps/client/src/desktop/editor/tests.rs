use super::*;
use Destination::*;
use Edit::*;

#[test]
fn selection_follows_the_moving_end_and_collapse_does_not_skip_a_grapheme() {
    let mut text = String::from("A👩‍💻B");
    let mut editor = Editor::at_end(&text);
    let shift = |to| Move { to, extend: true };
    let arrow = |to| Move { to, extend: false };
    editor.edit(&mut text, shift(Previous), 128, false);
    assert_eq!(editor.selected(&text), "B");
    editor.edit(&mut text, shift(Previous), 128, false);
    let line = editor.display(&text, 12);
    assert_eq!(line.text, "A👩‍💻B");
    assert_eq!(line.selection, Some(1..text.len()));
    editor.edit(&mut text, arrow(Previous), 128, false);
    assert_eq!(editor.display(&text, 12).text, "A│👩‍💻B");
    editor.edit(&mut text, shift(Next), 128, false);
    assert_eq!(editor.selected(&text), "👩‍💻");
    editor.edit(&mut text, arrow(Next), 128, false);
    assert_eq!(editor.display(&text, 12).text, "A👩‍💻│B");
    editor.edit(&mut text, Delete(Previous), 128, false);
    assert_eq!(editor.display(&text, 12).text, "A│B");
}

#[test]
fn joining_graphemes_across_an_edit_keeps_the_next_deletion_atomic() {
    let mut text = String::from("🇨-🇳");
    let mut editor = Editor::at_end(&text);
    editor.edit(
        &mut text,
        Move {
            to: Previous,
            extend: false,
        },
        128,
        false,
    );
    editor.edit(&mut text, Delete(Previous), 128, false);
    assert_eq!(editor.display(&text, 8).text, "🇨🇳│");
    editor.edit(&mut text, Delete(Previous), 128, false);
    assert!(text.is_empty());
}

#[test]
fn rejecting_an_oversized_replacement_preserves_both_the_buffer_and_selection() {
    let mut text = String::from("abc");
    let mut editor = Editor::at_end(&text);
    editor.edit(
        &mut text,
        Move {
            to: Previous,
            extend: true,
        },
        3,
        false,
    );
    assert_eq!(editor.edit(&mut text, Insert("过长"), 3, false), Change::TooLong);
    assert_eq!(editor.selected(&text), "c");
    assert_eq!(editor.edit(&mut text, Insert("\r\n"), 3, false), Change::Unchanged);
    assert_eq!(editor.selected(&text), "c");
    assert_eq!(editor.edit(&mut text, Insert("曲"), 3, false), Change::Modified);
    assert_eq!(text, "ab曲");
}

#[test]
fn a_stale_pointer_cannot_position_the_cursor_inside_a_new_cluster() {
    let mut text = String::from("👩‍💻曲");
    let mut editor = Editor::at_end(&text);
    let place = |byte| Move {
        to: Index(byte),
        extend: false,
    };
    editor.edit(&mut text, place(2), 128, false);
    assert_eq!(editor.display(&text, 8).text, "👩‍💻│曲");
    editor.edit(&mut text, place(usize::MAX), 128, false);
    assert_eq!(editor.display(&text, 8).text, "👩‍💻曲│");
}

#[test]
fn cancelling_an_ime_replacement_preserves_pointer_offsets_in_the_visible_suffix() {
    let mut text = String::from("A音BC");
    let mut editor = Editor::at_end(&text);
    editor.edit(
        &mut text,
        Move {
            to: Index(1),
            extend: false,
        },
        64,
        false,
    );
    editor.edit(&mut text, Move { to: Next, extend: true }, 64, false);
    editor.composing.update("P", Some((1, 1)));
    let line = editor.display(&text, 10);
    assert_eq!(line.text, "AP│BC");
    // A click can arrive between the cancellation and the next paint.
    editor.composing.clear();
    let byte = line.offsets.source("AP│B".len());
    editor.edit(
        &mut text,
        Move {
            to: Index(byte),
            extend: false,
        },
        64,
        false,
    );
    assert_eq!(editor.display(&text, 10).text, "A音B│C");
}
