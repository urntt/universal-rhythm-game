use super::*;

fn face(family: &str, origin: Origin, ranges: &[(char, char)]) -> Face {
    Face::new(family, origin, Coverage::from_ranges(ranges.iter().copied()))
}

fn pieces<'a>(text: &'a str, runs: &[Run]) -> Vec<(&'a str, Option<usize>)> {
    runs.iter().map(|run| (&text[run.range.clone()], run.face)).collect()
}

#[test]
fn coverage_merges_ranges_and_finds_characters() {
    let coverage = Coverage::from_ranges([('d', 'f'), ('a', 'b'), ('c', 'c'), ('x', 'z'), ('q', 'p')]);
    assert_eq!(coverage.ranges(), &[('a', 'f'), ('x', 'z')]);
    for (character, is_covered) in [
        ('a', true),
        ('f', true),
        ('g', false),
        ('y', true),
        ('`', false),
        ('{', false),
    ] {
        assert_eq!(coverage.contains(character), is_covered, "{character}");
    }
    assert!(!Coverage::default().contains('a'));
    let json = serde_json::to_string(&coverage).unwrap();
    assert_eq!(json, r#"[["a","f"],["x","z"]]"#);
    let read: Coverage = serde_json::from_str(r#"[["x","z"],["a","c"],["b","f"]]"#).unwrap();
    assert_eq!(read, coverage, "read coverage is merged too");
}

#[test]
fn faces_are_tried_by_origin_and_chart_fonts_only_for_chart_text() {
    let faces = [
        face("System CJK", Origin::System, &[('\u{3000}', '\u{9fff}')]),
        face("Chart Title", Origin::Chart, &[('A', 'Z')]),
        face("Built-in", Origin::BuiltIn, &[(' ', '~')]),
        face("Skin", Origin::Skin, &[('0', '9')]),
        face("Mine", Origin::Imported, &[('a', 'z')]),
        face("Skin 2", Origin::Skin, &[('a', 'z')]),
    ];
    assert_eq!(order(&faces, Use::Chart), vec![1, 3, 5, 4, 2, 0]);
    assert_eq!(order(&faces, Use::Interface), vec![3, 5, 4, 2, 0]);

    let text = "AB1c 音";
    let chart = order(&faces, Use::Chart);
    assert_eq!(
        pieces(text, &runs(text, &faces, &chart)),
        vec![("AB", Some(1)), ("1", Some(3)), ("c ", Some(5)), ("音", Some(0)),]
    );
    let interface = order(&faces, Use::Interface);
    assert_eq!(
        pieces(text, &runs(text, &faces, &interface)),
        vec![("AB", Some(2)), ("1", Some(3)), ("c ", Some(5)), ("音", Some(0)),]
    );
}

#[test]
fn missing_characters_form_runs_without_a_face() {
    let faces = [face("Latin", Origin::BuiltIn, &[(' ', '~')])];
    let chain = order(&faces, Use::Interface);
    let text = "ok \u{1f600}\u{1f600}!";
    assert_eq!(
        pieces(text, &runs(text, &faces, &chain)),
        vec![("ok ", Some(0)), ("\u{1f600}\u{1f600}", None), ("!", Some(0)),]
    );
    assert!(runs("", &faces, &chain).is_empty());
    assert_eq!(
        pieces("a", &runs("a", &faces, &[7])),
        vec![("a", None)],
        "a position past the faces is skipped"
    );
}

#[test]
fn a_space_after_a_missing_character_is_drawn_by_a_face() {
    let faces = [face("Latin", Origin::BuiltIn, &[(' ', '~')])];
    let chain = order(&faces, Use::Interface);
    let text = "\u{1f600} ok";
    assert_eq!(
        pieces(text, &runs(text, &faces, &chain)),
        vec![("\u{1f600}", None), (" ok", Some(0))]
    );
    let accented = "\u{1f600}\u{0301} ok";
    assert_eq!(
        pieces(accented, &runs(accented, &faces, &chain)),
        vec![("\u{1f600}\u{0301}", None), (" ok", Some(0))],
        "a mark still stays with its missing character"
    );
}

#[test]
fn joining_characters_stay_with_the_one_before() {
    let faces = [
        face("Latin", Origin::BuiltIn, &[('a', 'z')]),
        face("Marks", Origin::System, &[('\u{0300}', '\u{036f}')]),
        face(
            "Emoji",
            Origin::System,
            &[
                ('\u{1f300}', '\u{1faff}'),
                ('\u{2640}', '\u{2640}'),
                ('\u{fe0f}', '\u{fe0f}'),
            ],
        ),
    ];
    let chain = order(&faces, Use::Interface);
    // e with a combining acute, then a woman with a skin tone, a joiner and the female sign: one emoji.
    let text = "e\u{301}\u{1f469}\u{1f3fd}\u{200d}\u{2640}\u{fe0f}x";
    assert_eq!(
        pieces(text, &runs(text, &faces, &chain)),
        vec![
            ("e\u{301}", Some(0)),
            ("\u{1f469}\u{1f3fd}\u{200d}\u{2640}\u{fe0f}", Some(2)),
            ("x", Some(0)),
        ]
    );
    // A mark at the very start has nothing to join, so it looks for a face of its own.
    assert_eq!(
        pieces("\u{301}a", &runs("\u{301}a", &faces, &chain)),
        vec![("\u{301}", Some(1)), ("a", Some(0))]
    );
}

#[test]
fn subsets_list_the_blocks_of_code_points_text_needs() {
    assert_eq!(subsets("Play"), BTreeSet::from([0]));
    assert_eq!(subsets("Café 音楽 音"), BTreeSet::from([0, 0x97, 0x69]));
    assert_eq!(subsets("\u{1f600}"), BTreeSet::from([0x1f6]));
    assert!(subsets("").is_empty());
}

proptest::proptest! {
    #[test]
    fn coverage_is_sorted_apart_and_holds_what_was_given(
        ranges in proptest::collection::vec((0u32..400, 0u32..40), 0..8),
        probe in 0u32..500,
    ) {
        let ranges: Vec<(char, char)> = ranges
            .iter()
            .filter_map(|&(start, length)| Some((char::from_u32(start)?, char::from_u32(start + length)?)))
            .collect();
        let coverage = Coverage::from_ranges(ranges.iter().copied());
        for pair in coverage.ranges().windows(2) {
            proptest::prop_assert!(u32::from(pair[0].1) + 1 < u32::from(pair[1].0), "{:?}", coverage.ranges());
        }
        let probe = char::from_u32(probe).unwrap();
        let expected = ranges.iter().any(|&(start, end)| (start..=end).contains(&probe));
        proptest::prop_assert_eq!(coverage.contains(probe), expected);
    }

    #[test]
    fn runs_cover_the_text_with_faces_that_have_their_first_character(text in "[a-e\\u{301}\\u{200d} 日本]{0,20}") {
        let faces = [face("Latin", Origin::BuiltIn, &[('a', 'c')]), face("CJK", Origin::System, &[('日', '日')])];
        let runs = runs(&text, &faces, &[0, 1]);
        let mut at = 0;
        for (index, run) in runs.iter().enumerate() {
            proptest::prop_assert_eq!(run.range.start, at);
            proptest::prop_assert!(run.range.end > run.range.start && text.is_char_boundary(run.range.end));
            at = run.range.end;
            if index > 0 {
                proptest::prop_assert_ne!(runs[index - 1].face, run.face);
            }
            let first = text[run.range.clone()].chars().next().unwrap();
            // A run starts where a face was looked up, so its face has its first character.
            if let Some(face) = run.face {
                proptest::prop_assert!(faces[face].coverage.contains(first));
            }
        }
        proptest::prop_assert_eq!(at, text.len());
    }
}
