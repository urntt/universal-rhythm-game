use super::*;

#[test]
fn composing_tracks_utf8_positions_before_removing_control_characters() {
    let mut preedit = Preedit::default();
    let text = "音\t🌙符";
    preedit.update(text, Some((4, 4)));
    assert_eq!(preedit.display("A", "B", 12), "A音│🌙符B");
    preedit.update(text, Some((4, 8)));
    assert_eq!(preedit.display("A", "B", 12), "A音[🌙]符B");
    for range in [None, Some((1, 4)), Some((8, 4)), Some((4, usize::MAX))] {
        preedit.update(text, range);
        assert_eq!(preedit.display("A", "B", 12), "A音🌙符B");
    }
    preedit.update("", None);
    assert!(preedit.is_empty());
    assert_eq!(preedit.display("A", "B", 12), "A│B");
}

#[test]
fn an_oversized_preedit_is_bounded_and_a_short_field_keeps_the_cursor() {
    let mut preedit = Preedit::default();
    let input = "音".repeat(MAX_PREEDIT + 1);
    preedit.update(&input, Some((input.len(), input.len())));
    assert_eq!(preedit.display("", "", 1024).chars().count(), MAX_PREEDIT);
    preedit.update("中英", Some((3, 3)));
    for budget in 1..=20 {
        let line = preedit.display(&input, &input, budget);
        assert_eq!(line.chars().count(), budget);
        assert!(line.contains('│'));
    }
}

#[test]
fn clipping_keeps_the_edges_of_a_selection_on_grapheme_boundaries() {
    let text = "A👩‍💻e\u{301}Z";
    assert_eq!(Preedit::selection("", text, "", true, 4), "[A👩‍💻…");
    assert_eq!(Preedit::selection("", text, "", false, 4), "…e\u{301}Z]");
    let preedit = Preedit::default();
    assert_eq!(preedit.display("A👩‍💻", "e\u{301}", 3), "👩‍💻│e\u{301}");
}

#[test]
fn a_very_long_combining_sequence_cannot_push_the_caret_out_of_a_scene_label() {
    let preedit = Preedit::default();
    let cluster = format!("A{}", "\u{301}".repeat(crate::scene::MAX_LABEL_CHARS));
    assert_eq!(preedit.display(&cluster, &cluster, 12), "…│…");
}
