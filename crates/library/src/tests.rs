use proptest::prelude::*;
use urg_gameplay::history::{History, Playfield, Record, System};
use urg_gameplay::mods::Mod;
use urg_urc::ChartFormat;

use super::*;

fn level(hash: &str, name: &str, constant: Option<f64>, playfield: Playfield) -> Level {
    Level {
        hash: hash.to_owned(),
        name: name.to_owned(),
        level: String::new(),
        constant,
        color: None,
        designer: format!("{name} designer"),
        playfields: vec![playfield],
        bpm_min: 120.0,
        bpm_max: 120.0,
        length: 100.0,
    }
}

fn card(id: &str, title: &str, levels: Vec<Level>) -> Card {
    Card {
        id: id.to_owned(),
        title: title.to_owned(),
        levels,
        ..Card::default()
    }
}

fn run(chart: &str, played_at: i64, score: f64) -> Record {
    Record {
        played_at,
        chart: chart.to_owned(),
        playfield: Playfield::Ring,
        system: System::Achievement,
        score,
        full_combo: false,
        all_perfect: false,
        cleared: false,
        mods: Vec::new(),
        source: None,
    }
}

fn found(cards: &[Card], history: &History, query: &Query) -> Vec<String> {
    search(cards, history, query)
        .into_iter()
        .map(|hit| cards[hit.card].id.clone())
        .collect()
}

fn library() -> Vec<Card> {
    vec![
        card("b", "Beta", vec![level("b1", "Easy", Some(5.0), Playfield::Ring)]),
        card(
            "a",
            "alpha",
            vec![
                level("a1", "Expert", Some(12.0), Playfield::Ring),
                level("a2", "Master", Some(14.0), Playfield::Lines),
            ],
        ),
        card("c", "Ｇａｍｍａ", vec![level("c1", "Hard", None, Playfield::Lines)]),
    ]
}

#[test]
fn an_empty_query_finds_every_card_by_title() {
    let cards = library();
    assert_eq!(found(&cards, &History::new(), &Query::default()), ["a", "b", "c"]);
    let hits = search(&cards, &History::new(), &Query::default());
    assert_eq!(hits[0].levels, [0, 1]);
}

#[test]
fn text_matches_any_case_and_full_width_letters() {
    let cards = library();
    let query = |text: &str| Query {
        text: text.to_owned(),
        ..Query::default()
    };
    assert_eq!(found(&cards, &History::new(), &query("GAMMA")), ["c"]);
    assert_eq!(found(&cards, &History::new(), &query("ｂｅｔａ")), ["b"]);
    assert_eq!(found(&cards, &History::new(), &query("master designer")), ["a"]);
    assert!(found(&cards, &History::new(), &query("alpha nothing")).is_empty());
}

#[test]
fn text_matches_hiragana_and_katakana_either_way() {
    let cards = vec![
        card(
            "k",
            "ブルーアーカイヴ",
            vec![level("k1", "Easy", None, Playfield::Ring)],
        ),
        card("h", "さくらんぼ", vec![level("h1", "Easy", None, Playfield::Ring)]),
    ];
    let query = |text: &str| Query {
        text: text.to_owned(),
        ..Query::default()
    };
    assert_eq!(found(&cards, &History::new(), &query("ぶるー")), ["k"]);
    assert_eq!(found(&cards, &History::new(), &query("かいゔ")), ["k"]);
    assert_eq!(found(&cards, &History::new(), &query("サクラ")), ["h"]);
}

#[test]
fn half_width_katakana_and_separate_voicing_marks_match_whole_kana() {
    let cards = vec![
        card(
            "k",
            "ブルーアーカイヴ",
            vec![level("k1", "Easy", None, Playfield::Ring)],
        ),
        // A file name as macOS stores it: ぱ as は and a combining handakuten.
        card(
            "p",
            "\u{306f}\u{309a}んだ",
            vec![level("p1", "Easy", None, Playfield::Ring)],
        ),
        card("d", "つづき", vec![level("d1", "Easy", None, Playfield::Ring)]),
    ];
    let query = |text: &str| Query {
        text: text.to_owned(),
        ..Query::default()
    };
    assert_eq!(found(&cards, &History::new(), &query("ﾌﾞﾙｰ")), ["k"]);
    assert_eq!(found(&cards, &History::new(), &query("ｶｲｳﾞ")), ["k"]);
    assert_eq!(found(&cards, &History::new(), &query("パンダ")), ["p"]);
    assert_eq!(found(&cards, &History::new(), &query("ﾊﾟﾝﾀﾞ")), ["p"]);
    assert!(found(&cards, &History::new(), &query("はん")).is_empty());
    // つ to と have small っ before them, so their voiced kana are counted from つ.
    assert_eq!(found(&cards, &History::new(), &query("ﾂﾂﾞｷ")), ["d"]);
    assert!(found(&cards, &History::new(), &query("ｯﾂﾞ")).is_empty());
}

#[test]
fn card_filters_need_every_tag_and_one_of_each_list() {
    let mut cards = library();
    cards[0].tags = vec!["fav".to_owned(), "dx".to_owned()];
    cards[0].format = "simai".to_owned();
    cards[1].tags = vec!["dx".to_owned()];
    cards[1].format = "rpe".to_owned();
    cards[1].favorite = true;
    cards[2].folder = Some("old".to_owned());
    let history = History::new();
    let tags = Query {
        tags: vec!["dx".to_owned(), "fav".to_owned()],
        ..Query::default()
    };
    assert_eq!(found(&cards, &history, &tags), ["b"]);
    let formats = Query {
        formats: vec!["simai".to_owned(), "rpe".to_owned()],
        ..Query::default()
    };
    assert_eq!(found(&cards, &history, &formats), ["a", "b"]);
    let favorites = Query {
        favorites_only: true,
        ..Query::default()
    };
    assert_eq!(found(&cards, &history, &favorites), ["a"]);
    let folder = Query {
        folder: Some("old".to_owned()),
        ..Query::default()
    };
    assert_eq!(found(&cards, &history, &folder), ["c"]);
}

#[test]
fn level_filters_list_the_levels_that_pass() {
    let cards = library();
    let history = History::new();
    let hard = Query {
        constant_min: Some(13.0),
        ..Query::default()
    };
    let hits = search(&cards, &history, &hard);
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].card, hits[0].levels.as_slice()), (1, [1].as_slice()));
    // A level with no constant fails a range.
    let up_to = Query {
        constant_max: Some(100.0),
        ..Query::default()
    };
    assert_eq!(found(&cards, &history, &up_to), ["a", "b"]);
    let lines = Query {
        playfields: vec![Playfield::Lines],
        ..Query::default()
    };
    assert_eq!(found(&cards, &history, &lines), ["a", "c"]);
}

#[test]
fn goals_read_the_runs_that_count_for_the_best() {
    let cards = library();
    let mut history = History::new();
    let mut auto = run("a1", 1, 101.0);
    auto.full_combo = true;
    auto.cleared = true;
    auto.mods = vec![Mod::AutoPlay];
    history.add(auto);
    let mut cleared = run("b1", 2, 97.0);
    cleared.cleared = true;
    history.add(cleared);
    let goal = |goal| Query {
        goal: Some(goal),
        ..Query::default()
    };
    // The autoplay run is a play, but marks nothing.
    assert_eq!(found(&cards, &history, &goal(Goal::Unplayed)), ["a", "c"]);
    assert_eq!(search(&cards, &history, &goal(Goal::Unplayed))[0].levels, [1]);
    assert_eq!(found(&cards, &history, &goal(Goal::Uncleared)), ["a", "c"]);
    assert_eq!(found(&cards, &history, &goal(Goal::NoFullCombo)), ["a", "b", "c"]);
}

#[test]
fn one_playfield_counts_only_its_runs() {
    let cards = library();
    let mut history = History::new();
    history.add(run("a2", 1, 99.0));
    let query = |playfields| Query {
        playfields,
        goal: Some(Goal::Unplayed),
        ..Query::default()
    };
    // a2 was played on the ring, so on lines it is still unplayed.
    assert_eq!(found(&cards, &history, &query(vec![Playfield::Lines])), ["a", "c"]);
    assert_eq!(found(&cards, &history, &query(Vec::new())), ["a", "b", "c"]);
    let hits = search(&cards, &history, &query(Vec::new()));
    assert_eq!(hits[0].levels, [0]);
}

#[test]
fn progress_keeps_scoring_systems_apart() {
    let mut million = run("x", 5, 990_000.0);
    million.system = System::Million;
    let runs = [run("x", 1, 98.0), million, run("x", 3, 99.5)];
    let progress = Progress::of(&runs, None, System::Achievement);
    assert_eq!(progress.plays, 3);
    assert_eq!(progress.best, Some(99.5));
    assert_eq!(progress.last_played, Some(5));
    assert_eq!(Progress::of(&runs, None, System::Million).best, Some(990_000.0));
    assert_eq!(
        Progress::of(&runs, Some(Playfield::Lines), System::Million),
        Progress::default()
    );
}

#[test]
fn sorts_put_missing_values_last_either_way() {
    let cards = library();
    let mut history = History::new();
    history.add(run("b1", 10, 95.0));
    history.add(run("a2", 20, 99.0));
    history.add(run("a1", 30, 97.0));
    let sort = |sort, descending| Query {
        sort,
        descending,
        ..Query::default()
    };
    assert_eq!(found(&cards, &history, &sort(Sort::Best, true)), ["a", "b", "c"]);
    assert_eq!(found(&cards, &history, &sort(Sort::Best, false)), ["b", "a", "c"]);
    assert_eq!(found(&cards, &history, &sort(Sort::LastPlayed, true)), ["a", "b", "c"]);
    assert_eq!(found(&cards, &history, &sort(Sort::Level, false)), ["b", "a", "c"]);
    assert_eq!(found(&cards, &history, &sort(Sort::Level, true)), ["a", "b", "c"]);
    assert_eq!(found(&cards, &history, &sort(Sort::Plays, true)), ["a", "b", "c"]);
    assert_eq!(found(&cards, &history, &sort(Sort::Title, true)), ["c", "b", "a"]);
}

#[test]
fn designers_bpm_and_length_sort_by_the_levels_shown() {
    let mut cards = library();
    // Card a has an Expert and a Master designer, so it comes first going up and last going down.
    cards[0].artist = "Zed".into();
    cards[1].artist = "ａｍｙ".into();
    cards[0].levels[0].bpm_max = 200.0;
    cards[2].levels[0].length = 300.0;
    let history = History::new();
    let sort = |sort, descending| Query {
        sort,
        descending,
        ..Query::default()
    };
    assert_eq!(found(&cards, &history, &sort(Sort::Designer, false)), ["b", "a", "c"]);
    assert_eq!(found(&cards, &history, &sort(Sort::Designer, true)), ["a", "c", "b"]);
    // Card c has no artist, so it comes last either way, and so does a card whose only designer is blank.
    assert_eq!(found(&cards, &history, &sort(Sort::Artist, false)), ["a", "b", "c"]);
    assert_eq!(found(&cards, &history, &sort(Sort::Artist, true)), ["b", "a", "c"]);
    cards[0].title = String::new();
    assert_eq!(found(&cards, &history, &sort(Sort::Title, false)), ["a", "c", "b"]);
    assert_eq!(found(&cards, &history, &sort(Sort::Title, true)), ["c", "a", "b"]);
    cards[0].levels[0].designer = " ".into();
    assert_eq!(found(&cards, &history, &sort(Sort::Designer, false)), ["a", "c", "b"]);
    assert_eq!(found(&cards, &history, &sort(Sort::Bpm, true)), ["b", "a", "c"]);
    assert_eq!(found(&cards, &history, &sort(Sort::Length, true)), ["c", "a", "b"]);
}

#[test]
fn ties_sort_by_title_then_library_order() {
    let mut cards = library();
    cards.push(card("d", "alpha", vec![level("d1", "Easy", None, Playfield::Ring)]));
    for card in &mut cards {
        card.added_at = 7;
    }
    let query = Query {
        sort: Sort::Added,
        ..Query::default()
    };
    assert_eq!(found(&cards, &History::new(), &query), ["a", "d", "b", "c"]);
}

#[test]
fn a_query_saves_as_json() {
    let query = Query {
        text: "star".to_owned(),
        playfields: vec![Playfield::Ring],
        goal: Some(Goal::NoFullCombo),
        sort: Sort::LastPlayed,
        descending: true,
        ..Query::default()
    };
    let json = serde_json::to_string(&query).unwrap();
    assert!(json.contains(r#""goal":"no_full_combo""#));
    assert_eq!(serde_json::from_str::<Query>(&json).unwrap(), query);
    assert_eq!(serde_json::from_str::<Query>("{}").unwrap(), Query::default());
}

#[test]
fn a_card_reads_a_document() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/samples/simai/features/maidata.txt"
    ));
    let document = urg_format_simai::Simai.import(&bytes.unwrap()).unwrap().document;
    let card = Card::of("pack", &document, "simai", 42);
    assert_eq!(card.id, "pack");
    assert_eq!(card.format, "simai");
    assert_eq!(card.added_at, 42);
    assert_eq!(card.title, document.metadata.title);
    assert_eq!(card.levels.len(), document.charts.len());
    let first = &card.levels[0];
    assert_eq!(first.hash, document.charts[0].content_hash());
    assert_eq!(first.playfields, [Playfield::Ring]);
    assert_eq!((first.bpm_min, first.bpm_max), (120.0, 150.0));
    assert!(first.length > 0.0);
}

#[test]
fn a_plain_number_level_is_the_constant() {
    let mut chart = Chart::new("c", urg_core::Rational::from_integer(120));
    chart.level = " 13.7 ".to_owned();
    assert_eq!(Level::of(&chart).constant, Some(13.7));
    chart.level = "13+".to_owned();
    assert_eq!(Level::of(&chart).constant, None);
    chart.level = "inf".to_owned();
    assert_eq!(Level::of(&chart).constant, None);
    assert_eq!(Level::of(&chart).color, None);
}

#[test]
fn a_chart_constant_and_color_come_before_the_level_text() {
    let mut chart = Chart::new("c", urg_core::Rational::from_integer(120));
    chart.level = "13".to_owned();
    chart.constant = Some(urg_core::Rational::new(137, 10).unwrap());
    chart.color = Some([200, 40, 160]);
    let level = Level::of(&chart);
    assert_eq!((level.constant, level.color), (Some(13.7), Some([200, 40, 160])));
    // A card without a color reads as before.
    let json = serde_json::to_value(Level { color: None, ..level }).unwrap();
    assert!(json.get("color").is_none());
}

#[test]
fn pick_is_none_for_no_hits() {
    assert_eq!(pick(&[], 3), None);
}

proptest! {
    #[test]
    fn folding_is_stable_and_a_title_finds_itself(title in "[a-cA-CＡｂｶﾊﾞﾟかはカハ\u{3099}\u{309a} 　]{0,10}") {
        let folded = fold(&title);
        prop_assert_eq!(fold(&folded), folded.clone());
        let cards = vec![card("t", &title, vec![level("h", "L", None, Playfield::Ring)])];
        let query = Query { text: title.clone(), ..Query::default() };
        prop_assert_eq!(found(&cards, &History::new(), &query), ["t"]);
    }

    #[test]
    fn pick_always_returns_a_hit(count in 1_usize..50, seed: u64) {
        let hits: Vec<Hit> = (0..count).map(|card| Hit { card, levels: vec![0] }).collect();
        let first = pick(&hits, seed).unwrap();
        prop_assert!(first.card < count);
        prop_assert_eq!(pick(&hits, seed), Some(first));
    }

    #[test]
    fn search_never_finds_more_than_it_was_given(titles in proptest::collection::vec("[a-c ]{0,6}", 0..12),
            text in "[a-c ]{0,3}", descending: bool) {
        let cards: Vec<Card> = titles
            .iter()
            .enumerate()
            .map(|(index, title)| card(&index.to_string(), title, vec![level("h", "L", None, Playfield::Ring)]))
            .collect();
        let query = Query { text, descending, ..Query::default() };
        let hits = search(&cards, &History::new(), &query);
        prop_assert!(hits.len() <= cards.len());
        let mut seen: Vec<usize> = hits.iter().map(|hit| hit.card).collect();
        seen.sort_unstable();
        seen.dedup();
        prop_assert_eq!(seen.len(), hits.len());
    }
}

#[test]
fn a_playlist_finds_only_its_cards_in_its_order() {
    let cards = library();
    let mut query = Query {
        cards: Some(vec!["c".to_owned(), "b".to_owned(), "missing".to_owned()]),
        sort: Sort::Listed,
        ..Query::default()
    };
    assert_eq!(found(&cards, &History::new(), &query), ["c", "b"]);
    query.descending = true;
    assert_eq!(found(&cards, &History::new(), &query), ["b", "c"]);
    query.cards = Some(Vec::new());
    assert!(found(&cards, &History::new(), &query).is_empty());
    let unlisted = Query {
        sort: Sort::Listed,
        ..Query::default()
    };
    assert_eq!(found(&cards, &History::new(), &unlisted), ["a", "b", "c"]);
}

#[test]
fn the_last_level_chosen_opens_while_it_is_found() {
    let cards = library();
    let hits = search(&cards, &History::new(), &Query::default());
    let alpha = &hits[0];
    assert_eq!(level_to_open(&cards[alpha.card], alpha, Some("a2")), Some(1));
    assert_eq!(level_to_open(&cards[alpha.card], alpha, Some("gone")), Some(0));
    assert_eq!(level_to_open(&cards[alpha.card], alpha, None), Some(0));
    let ring = Query {
        playfields: vec![Playfield::Ring],
        ..Query::default()
    };
    let hits = search(&cards, &History::new(), &ring);
    assert_eq!(level_to_open(&cards[hits[0].card], &hits[0], Some("a2")), Some(0));
    let empty = Hit {
        card: 0,
        levels: Vec::new(),
    };
    assert_eq!(level_to_open(&cards[0], &empty, Some("b1")), None);
}

#[test]
fn position_finds_a_card_among_the_hits() {
    let cards = library();
    let hits = search(&cards, &History::new(), &Query::default());
    assert_eq!(position(&cards, &hits, "b"), Some(1));
    assert_eq!(position(&cards, &hits, "missing"), None);
}

fn import_match(case: urg_urc::matching::ImportCase, differs: bool) -> urg_urc::matching::ImportMatch {
    urg_urc::matching::ImportMatch {
        case,
        charts: Vec::new(),
        metadata_differs: false,
        resources_differ: differs,
    }
}

#[test]
fn duplicate_imports_name_the_conflict_to_ask_about() {
    use crate::imports::{Choice, Conflict, conflict};
    use urg_urc::matching::ImportCase;

    assert_eq!(conflict(true, None), Some(Conflict::SameFile));
    assert_eq!(conflict(false, None), None);
    let same = import_match(ImportCase::SameContent, false);
    assert_eq!(conflict(false, Some(&same)), Some(Conflict::SameFile));
    let resources = import_match(ImportCase::SameContent, true);
    assert_eq!(conflict(false, Some(&resources)), Some(Conflict::SameCharts));
    let partly = import_match(ImportCase::PartlyChanged, false);
    assert_eq!(conflict(false, Some(&partly)), Some(Conflict::PartlyChanged));
    let title = import_match(ImportCase::SameTitle, false);
    assert_eq!(conflict(false, Some(&title)), Some(Conflict::SameTitle));
    assert_eq!(conflict(false, Some(&import_match(ImportCase::Different, true))), None);

    assert_eq!(Conflict::SameFile.recommended(), Choice::Skip);
    assert_eq!(Conflict::SameCharts.recommended(), Choice::Update);
    assert_eq!(Conflict::PartlyChanged.recommended(), Choice::Update);
    assert_eq!(Conflict::SameTitle.recommended(), Choice::KeepBoth);
    assert!(!Conflict::SameFile.choices().contains(&Choice::Update));
}

#[test]
fn a_batch_remembers_answers_given_for_all() {
    use crate::imports::{Batch, Choice, Conflict, ImportError};

    let mut batch = Batch::default();
    assert_eq!(
        batch.answer(Conflict::SameTitle, Choice::Update, false),
        Ok(Choice::Update)
    );
    assert_eq!(batch.remembered(Conflict::SameTitle), None);
    batch.answer(Conflict::SameTitle, Choice::KeepBoth, true).unwrap();
    assert_eq!(batch.remembered(Conflict::SameTitle), Some(Choice::KeepBoth));
    assert_eq!(
        batch.answer(Conflict::SameFile, Choice::Update, true),
        Err(ImportError {
            conflict: Conflict::SameFile,
            choice: Choice::Update,
        })
    );
    assert_eq!(batch.remembered(Conflict::SameFile), None);
    assert_eq!(serde_json::to_string(&batch).unwrap(), r#"{"same_title":"keep_both"}"#);
    batch.forget(Conflict::SameTitle);
    assert_eq!(batch, Batch::default());
}

#[test]
fn spaces_around_a_name_do_not_move_it_in_a_name_sort() {
    let level = |designer: &str| Level {
        designer: designer.to_owned(),
        ..level("h", "L", None, Playfield::Ring)
    };
    let cards = vec![
        card("zeta", " Zeta", vec![level(" Zed")]),
        card("alpha", "Alpha", vec![level("Ann")]),
        card("beta", "Beta ", vec![level("Bea\t")]),
    ];
    for sort in [Sort::Title, Sort::Designer] {
        let query = Query {
            sort,
            ..Query::default()
        };
        assert_eq!(
            found(&cards, &History::new(), &query),
            ["alpha", "beta", "zeta"],
            "{sort:?}"
        );
    }
    // Ties go by the title without its spaces too.
    let cards = vec![card("second", " B", Vec::new()), card("first", "A", Vec::new())];
    let cards: Vec<Card> = cards
        .into_iter()
        .map(|mut card| {
            card.levels = vec![level("x")];
            card
        })
        .collect();
    let by_level = Query {
        sort: Sort::Level,
        ..Query::default()
    };
    assert_eq!(found(&cards, &History::new(), &by_level), ["first", "second"]);
}

#[test]
fn a_saved_batch_remembers_only_offered_choices() {
    use crate::imports::{Batch, Choice, Conflict};
    let batch: Batch = serde_json::from_str(r#"{"same_file": "update", "same_title": "keep_both"}"#).unwrap();
    // A byte-for-byte copy is never updated over the old one, so the player is asked.
    assert_eq!(batch.remembered(Conflict::SameFile), None);
    assert_eq!(batch.remembered(Conflict::SameTitle), Some(Choice::KeepBoth));
}

#[test]
fn narrowing_an_ordered_result_is_equivalent_to_a_fresh_query() {
    let mut cards = library();
    cards[0].artist = "は\u{309a}んだ".into();
    cards[0].tags = vec!["ﾌﾞﾙｰ".into(), "Electro".into()];
    cards[1].levels[0].designer = "ΛμΣ".into();
    cards[1].levels[1].designer = "佐藤".into();
    cards[1].source = "festival".into();
    cards[2].levels[0].name = "🎶 Hard".into();
    cards.push(card(
        "other",
        "Beta",
        vec![level("d1", "Expert", None, Playfield::Lines)],
    ));
    let mut history = History::new();
    history.add(run("a1", 2, 82.0));
    history.add(run("b1", 1, 92.0));
    let index = TextIndex::new(&cards);
    for sort in [Sort::Title, Sort::Level, Sort::Best, Sort::Designer, Sort::LastPlayed] {
        for playfields in [vec![], vec![Playfield::Ring], vec![Playfield::Lines]] {
            let mut query = Query {
                sort,
                playfields,
                descending: true,
                ..Query::default()
            };
            let base = search_iter(cards.iter(), &history, &query);
            for text in [
                "",
                "　\t",
                "beta",
                "β",
                "が",
                "ぶるー パンダ electro",
                "gAMma 🎶",
                "EASY",
                "佐藤  festival expert",
                "ΛμΣ",
                "missing",
                "betapa",
                "ぶるーelectro",
            ] {
                query.text = text.into();
                assert_eq!(index.filter(&base, text), search(&cards, &history, &query), "{query:?}");
            }
        }
    }
}

#[test]
fn indexed_terms_cannot_span_two_fields_or_two_cards() {
    let cards = library();
    let hits = search(&cards, &History::new(), &Query::default());
    let index = TextIndex::new(&cards);
    assert!(index.filter(&hits, "betaeasy").is_empty());
    assert!(index.filter(&hits, "beta master").is_empty());
    assert_eq!(index.filter(&hits, "alpha　master"), hits[..1]);
    assert!(TextIndex::new(&[]).filter(&hits, "alpha").is_empty());
}

#[test]
fn ascii_in_mixed_names_breaks_voicing_pairs_and_keeps_punctuation() {
    let ascii = (0_u8..=127).map(char::from).collect::<String>();
    assert_eq!(fold(&ascii), ascii.to_ascii_lowercase());
    assert_eq!(fold("カA\u{3099} ｶﾞB ﾊZﾟ İΣ"), "かa\u{3099} がb はz゜ i\u{307}σ");
    assert_eq!(
        fold(&format!("ｶﾞ{ascii}ﾊﾟ")),
        format!("が{}ぱ", ascii.to_ascii_lowercase())
    );
}
