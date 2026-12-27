use super::*;

#[test]
fn composing_tracks_utf8_positions_before_removing_control_characters() {
    let mut preedit = Preedit::default();
    let text = "音\t🌙符";
    preedit.update(text, Some((4, 4)));
    assert_eq!(preedit.display("A", "", "B", 12).text, "A音│🌙符B");
    preedit.update(text, Some((4, 8)));
    assert_eq!(preedit.display("A", "", "B", 12).text, "A音[🌙]符B");
    for range in [None, Some((1, 4)), Some((8, 4)), Some((4, usize::MAX))] {
        preedit.update(text, range);
        assert_eq!(preedit.display("A", "", "B", 12).text, "A音🌙符B");
    }
    preedit.update("", None);
    assert!(preedit.is_empty());
    assert_eq!(preedit.display("A", "", "B", 12).text, "A│B");
}

#[test]
fn an_oversized_preedit_is_bounded_and_a_short_field_keeps_the_cursor() {
    let mut preedit = Preedit::default();
    let input = "音".repeat(MAX_PREEDIT + 1);
    preedit.update(&input, Some((input.len(), input.len())));
    assert_eq!(preedit.display("", "", "", 1024).text.chars().count(), MAX_PREEDIT);
    preedit.update("中英", Some((3, 3)));
    for budget in 1..=20 {
        let line = preedit.display(&input, "", &input, budget).text;
        assert_eq!(line.chars().count(), budget);
        assert!(line.contains('│'));
    }
}

#[test]
fn clipping_keeps_the_edges_of_a_selection_on_grapheme_boundaries() {
    let text = "A👩‍💻e\u{301}Z";
    assert_eq!(Preedit::selection("", text, "", true, 4).text, "[A👩‍💻…");
    assert_eq!(Preedit::selection("", text, "", false, 4).text, "…e\u{301}Z]");
    let preedit = Preedit::default();
    assert_eq!(preedit.display("A👩‍💻", "", "e\u{301}", 3).text, "👩‍💻│e\u{301}");
}

#[test]
fn a_very_long_combining_sequence_cannot_push_the_caret_out_of_a_scene_label() {
    let preedit = Preedit::default();
    let cluster = format!("A{}", "\u{301}".repeat(crate::scene::MAX_LABEL_CHARS));
    assert_eq!(preedit.display(&cluster, "", &cluster, 12).text, "…│…");
}

#[test]
fn clipped_lines_map_inserted_marks_and_line_breaks_to_the_original_bytes() {
    let text = "甲乙A👩‍💻e\u{301}\nZ";
    let line = Line::inactive(text, 4, true);
    assert_eq!(line.text, "…e\u{301}⏎Z");
    let source = "甲乙A👩‍💻".len();
    assert_eq!(line.offsets.source("…".len()), source);
    assert_eq!(line.offsets.source("…e\u{301}⏎".len()), text.len() - 1);
    assert_eq!(line.offsets.source(usize::MAX), text.len());
    let line = Line::inactive(text, 4, false);
    assert_eq!(line.text, "甲乙A…");
    assert_eq!(line.offsets.source(line.text.len()), source);

    let line = Preedit::selection("A", "曲", "B", false, 9);
    assert_eq!(line.text, "A[曲]B");
    assert_eq!(line.caret, Some("A[曲".len()));
    assert_eq!(line.offsets.source("A[".len()), 1);
    assert_eq!(line.offsets.source("A[曲]".len()), "A曲".len());
}

#[test]
fn the_ime_anchor_follows_the_shown_cursor_even_when_the_field_contains_literal_marks() {
    let mut pending = Preedit::default();
    pending.update("其他", Some((3, 3)));
    let line = pending.display("A│\n", "", "B", 10);
    assert_eq!(line.text, "A│⏎其│他B");
    assert_eq!(line.caret, Some("A│⏎其".len()));
    let line = pending.display("前".repeat(10).as_str(), "", "尾", 6);
    assert_eq!(line.text, "…前其│他尾");
    assert_eq!(line.caret, Some("…前其".len()));
    let line = Line::inactive("│[]", 3, true);
    assert_eq!(line.caret, None);
}
