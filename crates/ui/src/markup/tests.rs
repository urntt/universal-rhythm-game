use super::*;

fn text(piece: &Piece) -> (&str, &Style) {
    match piece {
        Piece::Text { text, style } => (text, style),
        Piece::Icon { .. } => panic!("not text"),
    }
}

#[test]
fn styles_nest_and_sizes_multiply() {
    let (pieces, problems) = parse("a[b]b[i]c[size=2][size=1.5]d[/size][/size][/i][/b][u]e[/u]");
    assert!(problems.is_empty());
    let parts: Vec<_> = pieces.iter().map(text).collect();
    assert_eq!(parts.len(), 5);
    assert_eq!(parts[0].0, "a");
    assert!(parts[1].1.bold && !parts[1].1.italic);
    assert!(parts[2].1.bold && parts[2].1.italic);
    assert!((parts[3].1.size - 3.0).abs() < 1e-9);
    assert!(parts[4].1.underline && !parts[4].1.bold);
}

#[test]
fn nested_sizes_stay_in_range() {
    let (pieces, _) = parse("[size=4][size=4]big[/size][/size]");
    assert!((text(&pieces[0]).1.size - SIZE_RANGE.1).abs() < 1e-9);
}

#[test]
fn icons_take_the_style_around_them() {
    let (pieces, _) = parse("[color=#ff0000][icon=star][/color]");
    assert_eq!(
        pieces,
        vec![Piece::Icon {
            name: "star".to_owned(),
            style: Style {
                color: Some("#FF0000".to_owned()),
                ..Style::default()
            },
        }]
    );
}

#[test]
fn what_cannot_be_read_stays_as_text() {
    let (pieces, problems) = parse("[x]1[color=red]2[/i]3[size=9]4[icon=]5[b]6\\[b]\\\\[");
    assert_eq!(
        plain("[x]1[color=red]2[/i]3[size=9]4[icon=]5[b]6\\[b]\\\\["),
        "[x]1[color=red]2[/i]3[size=9]4[icon=]56[b]\\["
    );
    let kinds: Vec<_> = problems.iter().map(|diagnostic| &diagnostic.problem).collect();
    assert_eq!(
        kinds,
        [
            &Problem::Unknown { tag: "[x]".to_owned() },
            &Problem::Value {
                tag: "[color=red]".to_owned()
            },
            &Problem::Unmatched { tag: "[/i]".to_owned() },
            &Problem::Value {
                tag: "[size=9]".to_owned()
            },
            &Problem::Value {
                tag: "[icon=]".to_owned()
            },
            &Problem::Bracket,
            &Problem::Unclosed { tag: "b".to_owned() },
        ]
    );
    assert_eq!(problems[0].at, 0);
    assert!(text(pieces.last().unwrap()).1.bold);
}

#[test]
fn escaped_text_reads_back_as_it_was() {
    for text in ["[b]x[/b]", "a\\[b]", "\\", "plain", "[icon=star] \\\\[", ""] {
        let (pieces, problems) = parse(&escape(text));
        assert!(problems.is_empty(), "{text}");
        assert!(pieces.len() <= 1);
        assert_eq!(plain(&escape(text)), text);
    }
}

#[test]
fn nesting_is_bounded() {
    let deep = "[b]".repeat(MAX_DEPTH + 1);
    let (_, problems) = parse(&deep);
    assert_eq!(problems.iter().filter(|d| d.problem == Problem::TooDeep).count(), 1);
}

#[test]
fn styles_round_trip_as_json() {
    let (pieces, _) = parse("[b][color=#123abc]x[/color][/b]");
    let json = serde_json::to_string(&pieces).unwrap();
    assert!(json.contains(r##""color":"#123ABC""##));
    let back: Vec<Piece> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, pieces);
}

proptest::proptest! {
    #[test]
    fn any_text_escapes_to_itself(text in "(\\[|\\]|\\\\|/|=|b|i|#|[a-z ]|\\PC){0,40}") {
        let (pieces, problems) = parse(&escape(&text));
        proptest::prop_assert!(problems.is_empty());
        proptest::prop_assert_eq!(plain(&escape(&text)), text.clone());
        proptest::prop_assert!(pieces.len() <= 1);
    }

    #[test]
    fn any_markup_reads_with_sizes_in_range_and_problems_inside_the_text(
        source in "(\\[/?(b|i|u|size=[0-9.]{1,4}|color=#[0-9A-F]{6}|icon=x|q)\\]|\\[|\\]|\\\\|[a-z ]){0,40}",
    ) {
        let (pieces, problems) = parse(&source);
        for piece in &pieces {
            let style = match piece {
                Piece::Text { style, .. } | Piece::Icon { style, .. } => style,
            };
            proptest::prop_assert!((SIZE_RANGE.0..=SIZE_RANGE.1).contains(&style.size), "{style:?}");
        }
        for problem in &problems {
            proptest::prop_assert!(problem.at <= source.len() && source.is_char_boundary(problem.at));
        }
        proptest::prop_assert!(plain(&source).chars().count() <= source.chars().count());
    }
}
