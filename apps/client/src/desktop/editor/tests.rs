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
    assert_eq!(editor.display(&text, 12), "A[👩‍💻B]");
    editor.edit(&mut text, arrow(Previous), 128, false);
    assert_eq!(editor.display(&text, 12), "A│👩‍💻B");
    editor.edit(&mut text, shift(Next), 128, false);
    assert_eq!(editor.selected(&text), "👩‍💻");
    editor.edit(&mut text, arrow(Next), 128, false);
    assert_eq!(editor.display(&text, 12), "A👩‍💻│B");
    editor.edit(&mut text, Delete(Previous), 128, false);
    assert_eq!(editor.display(&text, 12), "A│B");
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
    assert_eq!(editor.display(&text, 8), "🇨🇳│");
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
