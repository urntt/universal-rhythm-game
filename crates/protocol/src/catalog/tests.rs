use super::*;

#[test]
fn the_default_search_is_an_empty_query_string() {
    let query = Query::default();
    assert_eq!(query.to_query_string(), "");
    assert_eq!(Query::parse("").unwrap(), query);
    assert_eq!(Query::parse("?").unwrap(), query);
    assert!(query.filters().is_empty());
}

#[test]
fn every_part_round_trips() {
    let query = Query {
        text: "星 & sky".into(),
        chart_id: Some("a/b".into()),
        tags: ["vocaloid".to_owned(), "cute".to_owned()].into(),
        formats: ["simai".to_owned()].into(),
        playfields: ["falling".to_owned()].into(),
        levels: ["13+".to_owned(), "14".to_owned()].into(),
        constant: Range {
            min: Some(13.7),
            max: None,
        },
        bpm: Range {
            min: None,
            max: Some(200.0),
        },
        duration: Range {
            min: Some(60.0),
            max: Some(180.0),
        },
        note_kinds: ["slide".to_owned()].into(),
        complexity: Range {
            min: Some(3.0),
            max: Some(5.0),
        },
        sort: Sort::Random(42),
        page: 3,
        per_page: 50,
    };
    let text = query.to_query_string();
    assert!(
        text.starts_with("q=%E6%98%9F%20%26%20sky&id=a%2Fb&tag=cute&tag=vocaloid&"),
        "{text}"
    );
    assert!(text.contains("constant=13.7..&bpm=..200&duration=60..180"), "{text}");
    assert!(text.ends_with("sort=random%3A42&page=3&per_page=50"), "{text}");
    assert_eq!(Query::parse(&text).unwrap(), query);
    assert_eq!(query.filters().len(), 11);
}

#[test]
fn bad_searches_are_refused() {
    let long = Query {
        text: "a".repeat(MAX_TEXT + 1),
        ..Query::default()
    };
    assert_eq!(long.check(), Err(QueryError::TextTooLong));
    let mut query = Query {
        bpm: Range {
            min: Some(200.0),
            max: Some(100.0),
        },
        ..Query::default()
    };
    assert_eq!(query.check(), Err(QueryError::BadRange("bpm".into())));
    query.bpm = Range {
        min: Some(f64::NAN),
        max: None,
    };
    assert_eq!(query.check(), Err(QueryError::BadRange("bpm".into())));
    assert_eq!(Query::parse("per_page=500"), Err(QueryError::BadPage));
    assert_eq!(Query::parse("page=0"), Err(QueryError::BadPage));
    assert_eq!(Query::parse("tag="), Err(QueryError::BadValues("tag".into())));
    assert_eq!(Query::parse("bpm=fast"), Err(QueryError::BadValue("bpm".into())));
    assert_eq!(Query::parse("sort=random:x"), Err(QueryError::BadValue("sort".into())));
    assert_eq!(Query::parse("q=%E6"), Err(QueryError::BadValue("q".into())));
    // Names this version does not know are left out.
    assert_eq!(Query::parse("future=1&q=a").unwrap().text, "a");
}

#[test]
fn servers_say_what_they_can_search_by() {
    let query = Query {
        text: "a".into(),
        tags: ["x".to_owned()].into(),
        sort: Sort::Rating,
        ..Query::default()
    };
    let basic = Capabilities::default();
    assert_eq!(query.unsupported(&basic), [Filter::Tags]);
    assert!(!query.is_sort_supported(&basic));
    assert!(query.unsupported(&Capabilities::full()).is_empty());
    assert!(query.is_sort_supported(&Capabilities::full()));
    assert!(Query::default().is_sort_supported(&basic));
}

#[test]
fn ranges_hold_their_ends() {
    let range = Range {
        min: Some(1.0),
        max: Some(2.0),
    };
    assert!(range.contains(1.0) && range.contains(2.0) && !range.contains(2.5));
    assert!(Range::default().contains(-1e9));
}

#[test]
fn searches_read_from_json() {
    let query: Query = serde_json::from_str(r#"{"text": "a", "sort": {"kind": "random", "seed": 7}}"#).unwrap();
    assert_eq!(query.sort, Sort::Random(7));
    assert_eq!(query.per_page, DEFAULT_PER_PAGE);
    let server: Capabilities = serde_json::from_str(r#"{"filters": ["bpm"]}"#).unwrap();
    assert!(server.filters.contains(&Filter::Bpm) && server.sorts.is_empty());
}

fn ranges() -> impl proptest::strategy::Strategy<Value = Range> {
    use proptest::prelude::*;
    let end = || proptest::option::of(any::<f64>().prop_filter("finite", |value| value.is_finite()));
    (end(), end()).prop_map(|(a, b)| match (a, b) {
        (Some(a), Some(b)) => Range {
            min: Some(a.min(b)),
            max: Some(a.max(b)),
        },
        (min, max) => Range { min, max },
    })
}

fn lists() -> impl proptest::strategy::Strategy<Value = BTreeSet<String>> {
    proptest::collection::btree_set("\\PC{1,8}", 0..4)
}

fn sorts() -> impl proptest::strategy::Strategy<Value = Sort> {
    use proptest::prelude::*;
    prop_oneof![
        Just(Sort::Latest),
        Just(Sort::Popular),
        Just(Sort::Recommended),
        Just(Sort::Rating),
        any::<u64>().prop_map(Sort::Random),
    ]
}

proptest::proptest! {
    /// Any search that can be sent reads back from its query string unchanged, whatever its text and values hold.
    #[test]
    fn any_search_round_trips_through_its_query_string(
        text in "\\PC{0,40}",
        chart_id in proptest::option::of("\\PC{0,12}"),
        lists in (lists(), lists(), lists(), lists(), lists()),
        ranges in (ranges(), ranges(), ranges(), ranges()),
        sort in sorts(),
        page in 1u32..1000,
        per_page in 1..=MAX_PER_PAGE,
    ) {
        let (tags, formats, playfields, levels, note_kinds) = lists;
        let (constant, bpm, duration, complexity) = ranges;
        let query = Query {
            text,
            chart_id,
            tags,
            formats,
            playfields,
            levels,
            constant,
            bpm,
            duration,
            note_kinds,
            complexity,
            sort,
            page,
            per_page,
        };
        proptest::prop_assert_eq!(query.check(), Ok(()));
        let written = query.to_query_string();
        proptest::prop_assert_eq!(Query::parse(&written), Ok(query.clone()), "{}", written);
        proptest::prop_assert_eq!(Query::parse(&format!("?{written}")), Ok(query));
    }
}
