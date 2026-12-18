use super::*;

#[test]
fn plain_lines_light_up_until_the_next_line() {
    let (lyrics, problems) = parse_lrc("[ti:Song]\n[00:10.00]abcd\n[00:12.00]efgh\n");
    assert!(problems.is_empty());
    assert_eq!(lyrics.title, "Song");
    assert_eq!(lyrics.at(9.0), None);
    let now = lyrics.at(11.0).unwrap();
    assert_eq!(now.line, 0);
    assert!((now.lit - 2.0).abs() < 1e-9);
    assert_eq!(lyrics.at(13.0).unwrap().line, 1);
    assert_eq!(lyrics.at(12.0 + LAST_LINE_SECONDS + 1.0), None);
}

#[test]
fn repeated_times_and_offsets() {
    let (lyrics, problems) = parse_lrc("[offset:500]\n[00:20.00][00:05.00]chorus\n[00:10.00]verse\n");
    assert!(problems.is_empty());
    let starts: Vec<_> = lyrics.lines.iter().map(|line| line.start).collect();
    assert_eq!(starts, [4.5, 9.5, 19.5]);
    assert_eq!(lyrics.lines[0].text(), "chorus");
    assert_eq!(lyrics.lines[2].text(), "chorus");
}

#[test]
fn word_times_end_the_line() {
    let (lyrics, _) = parse_lrc("[00:01.00]<00:01.00>ab<00:02.00>cd<00:03.00>\n[00:05.00]next\n");
    let line = &lyrics.lines[0];
    assert_eq!(line.end, Some(3.0));
    assert_eq!(line.words.len(), 2);
    assert!((lyrics.at(2.5).unwrap().lit - 3.0).abs() < 1e-9);
    assert!((lyrics.at(2.99).unwrap().lit - 3.98).abs() < 1e-6);
    assert_eq!(lyrics.at(4.0), None);
    assert_eq!(lyrics.at(5.0).unwrap().line, 1);
}

#[test]
fn words_before_the_first_word_time_start_with_the_line() {
    let (lyrics, _) = parse_lrc("[00:01.00]la <00:02.00>la\n");
    let words = &lyrics.lines[0].words;
    assert_eq!((words[0].start, words[0].text.as_str()), (1.0, "la "));
    assert_eq!(words[1].start, 2.0);
}

#[test]
fn text_in_angle_brackets_that_is_not_a_time_stays_in_the_line() {
    let (lyrics, problems) = parse_lrc("[00:01.00]<Intro>\n[00:02.00]I <3 you <00:03.00>so <b>much</b>\n");
    assert!(problems.is_empty(), "{problems:?}");
    let texts: Vec<Vec<&str>> = lyrics
        .lines
        .iter()
        .map(|line| line.words.iter().map(|word| word.text.as_str()).collect())
        .collect();
    assert_eq!(texts, [vec!["<Intro>"], vec!["I <3 you ", "so <b>much</b>"]]);
    assert!((lyrics.lines[1].words[1].start - 3.0).abs() < 1e-9);
}

#[test]
fn problems_are_listed_by_line() {
    let text = "just text\n[01:99.00]bad\n[00:02.00]a<00:01.00>b\n[00:03.00]<0x:00>c\n[offset:abc]\n[nope]\n";
    let (lyrics, problems) = parse_lrc(text);
    assert!(lyrics.lines.is_empty());
    assert_eq!(
        problems,
        [
            Problem::Line { number: 1 },
            Problem::Time { number: 2 },
            Problem::Order { number: 3 },
            Problem::Time { number: 4 },
            Problem::Time { number: 5 },
            Problem::Line { number: 6 },
        ]
    );
}

#[test]
fn a_line_that_ends_before_its_last_word_is_out_of_order() {
    let (lyrics, problems) = parse_lrc("[00:01.00]<00:01.00>ab<00:03.00>cd<00:02.00>\n[00:05.00]next\n");
    assert_eq!(problems, [Problem::Order { number: 1 }]);
    assert_eq!(lyrics.lines.len(), 1);
    assert_eq!(lyrics.lines[0].text(), "next");
    let (lyrics, problems) = parse_lrc("[00:04.00]<00:04.00>ab<00:04.00>\n");
    assert!(problems.is_empty());
    assert_eq!(lyrics.lines[0].end, Some(4.0));
}

#[test]
fn a_line_at_the_same_time_as_the_one_before_is_shown_with_it() {
    let (lyrics, problems) = parse_lrc("[00:01.00]original\n[00:01.00]translation\n[00:03.00]next\n");
    assert!(problems.is_empty());
    let now = lyrics.at(2.0).expect("a line is sung");
    assert_eq!((now.line, now.shown), (0, 2));
    assert!((now.lit - 4.0).abs() < 1e-9, "{now:?}");
    let now = lyrics.at(3.5).expect("the last line is sung");
    assert_eq!((now.line, now.shown), (2, 1));
    assert!((now.lit - 0.4).abs() < 1e-9, "{now:?}");
}

proptest::proptest! {
    #[test]
    fn any_text_reads_into_lines_in_order_that_light_up_within_bounds(
        text in "(\\[[0-9:.]{0,8}\\]|<[0-9:.]{0,8}>|[a-z \\n\\[\\]<>:]){0,60}",
        at in -10.0f64..200.0,
    ) {
        let (lyrics, _) = parse_lrc(&text);
        for pair in lyrics.lines.windows(2) {
            proptest::prop_assert!(pair[0].start <= pair[1].start);
        }
        for line in &lyrics.lines {
            proptest::prop_assert!(line.words.first().is_none_or(|word| word.start >= line.start));
            for pair in line.words.windows(2) {
                proptest::prop_assert!(pair[0].start <= pair[1].start);
            }
            if let (Some(end), Some(last)) = (line.end, line.words.last()) {
                proptest::prop_assert!(end >= last.start);
            }
        }
        if let Some(now) = lyrics.at(at) {
            let line = &lyrics.lines[now.line];
            let characters = line.text().chars().count() as f64;
            proptest::prop_assert!(line.start <= at);
            proptest::prop_assert!((0.0..=characters).contains(&now.lit), "{now:?}");
            let shown = &lyrics.lines[now.line..now.line + now.shown];
            proptest::prop_assert!(!shown.is_empty() && shown.iter().all(|other| other.start == line.start));
            proptest::prop_assert!(now.line == 0 || lyrics.lines[now.line - 1].start < line.start);
            proptest::prop_assert!(lyrics.lines.get(now.line + now.shown).is_none_or(|next| next.start > at));
        }
    }
}
