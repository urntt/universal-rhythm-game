//! Measure the search work behind repeated desktop library edits without drawing a window.

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use urg_gameplay::history::History;
use urg_library::local::Entry;
use urg_library::{Card, Query, TextIndex, search};

const PACKAGES: usize = 10_000;

fn cards() -> Vec<Card> {
    let entries: Vec<Entry> = serde_json::from_str(include_str!("../official.json")).expect("valid built-in index");
    let template = entries
        .into_iter()
        .find(|entry| entry.card.format == "adx")
        .expect("built-in ADX package")
        .card;
    (0..PACKAGES)
        .map(|i| {
            let mut card = template.clone();
            card.id = format!("local-{i}");
            card.title = format!("Track {i:05}");
            card.source = "local".into();
            if i % 3 == 1 {
                card.levels.truncate(1);
            }
            card
        })
        .collect()
}

fn library(c: &mut Criterion) {
    let mut cards = cards();
    let history = History::new();
    let base = Query::default();
    let ordered = search(&cards, &history, &base);
    let index = TextIndex::new(&cards);
    assert_eq!(ordered.len(), PACKAGES);
    let mut group = c.benchmark_group("library");
    group.throughput(Throughput::Elements(PACKAGES as u64));
    group.bench_function("initial-order", |b| {
        b.iter(|| search(black_box(&cards), &history, &base));
    });
    group.bench_function("text-index", |b| b.iter(|| TextIndex::new(black_box(&cards))));
    for (case, text, count) in [
        ("all", "track", PACKAGES),
        ("one", "track 02971", 1),
        ("none", "missing", 0),
    ] {
        let query = Query {
            text: text.into(),
            ..Query::default()
        };
        let expected = search(&cards, &history, &query);
        assert_eq!(expected.len(), count);
        assert_eq!(index.filter(&ordered, text), expected);
        group.bench_function(format!("full/{case}"), |b| {
            b.iter(|| search(black_box(&cards), &history, &query));
        });
        group.bench_function(format!("indexed/{case}"), |b| {
            b.iter(|| index.filter(black_box(&ordered), text));
        });
    }
    // A mixed title also tests the ASCII runs in the remaining fields.
    for card in &mut cards {
        card.title.push_str(" 音游 ﾌﾞﾙｰ");
    }
    let mixed = TextIndex::new(&cards);
    let hits = search(&cards, &history, &base);
    assert_eq!(mixed.filter(&hits, "ぶるー"), hits);
    group.bench_function("text-index-mixed", |b| b.iter(|| TextIndex::new(black_box(&cards))));
    group.finish();
}

criterion_group!(benches, library);
criterion_main!(benches);
