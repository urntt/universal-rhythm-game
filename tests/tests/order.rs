//! URC asks for notes, speed changes and events sorted by beat, but validation only warns when they are not, so a
//! hand-written or foreign chart may list them in any order. Everything that reads a chart must give the same
//! result for the same chart listed in another order (D351, D352): the same pictures and the same auto play.

use urg_converter::{Strategy, Target, convert};
use urg_format_ma2::Ma2;
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::{Chart, ChartFormat, Document, ExportOptions};

fn document(format: &dyn ChartFormat, path: &str) -> Document {
    let bytes = urg_tests::sample(path);
    format.import(&bytes).expect("the sample reads").document
}

/// `document` written in `format` and read back.
fn written(format: &dyn ChartFormat, document: &Document) -> Document {
    let bytes = format
        .export(document, &ExportOptions::default())
        .expect("it writes")
        .bytes;
    format.import(&bytes).expect("what was written reads").document
}

/// `items` in a shuffled order that keeps items with the same key in their order: the positions are shuffled, and
/// each group of equal keys then fills the positions it landed on in its own order. The order of equal keys means
/// something (of two events that start together, the later listed decides the value), so it stays.
fn shuffled<T: Clone, K: Ord>(items: &mut [T], key: impl Fn(&T) -> K, seed: &mut u64) {
    let mut order: Vec<usize> = (0..items.len()).collect();
    for index in (1..order.len()).rev() {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        let other = usize::try_from(*seed % (index as u64 + 1)).unwrap_or(0);
        order.swap(index, other);
    }
    let mut shuffled: Vec<T> = order.iter().map(|&index| items[index].clone()).collect();
    let mut groups: std::collections::BTreeMap<K, Vec<T>> = std::collections::BTreeMap::new();
    for item in items.iter() {
        groups.entry(key(item)).or_default().push(item.clone());
    }
    for groups in groups.values_mut() {
        groups.reverse();
    }
    for slot in &mut shuffled {
        *slot = groups
            .get_mut(&key(slot))
            .and_then(Vec::pop)
            .expect("each key fills its own slots");
    }
    items.clone_from_slice(&shuffled);
}

/// `chart` with every list that should be sorted by beat shuffled, as [`shuffled`] does.
fn reordered(chart: &Chart, seed: u64) -> Chart {
    let mut seed = seed.max(1);
    let mut chart = chart.clone();
    if let Some(ring) = &mut chart.ring {
        shuffled(&mut ring.notes, |note| note.beat, &mut seed);
        shuffled(&mut ring.speed_changes, |change| change.beat, &mut seed);
    }
    if let Some(lines) = &mut chart.lines {
        for line in &mut lines.lines {
            shuffled(&mut line.notes, |note| note.beat, &mut seed);
            let layers = line.layers.iter_mut().chain(line.judge_layers.iter_mut().flatten());
            for layer in layers {
                for events in [
                    &mut layer.move_x,
                    &mut layer.move_y,
                    &mut layer.rotate,
                    &mut layer.alpha,
                    &mut layer.speed,
                ] {
                    shuffled(events, |event| event.start, &mut seed);
                }
            }
            for events in [
                &mut line.extended.scale_x,
                &mut line.extended.scale_y,
                &mut line.extended.color,
                &mut line.extended.text,
                &mut line.extended.incline,
            ] {
                shuffled(events, |event| event.start, &mut seed);
            }
        }
    }
    chart
}

/// Debug lines of `items` without their object IDs, sorted, so that lists in another order compare equal. IDs go,
/// because a file without IDs is given them in the order it lists its notes.
fn sorted<T: std::fmt::Debug>(items: &[T]) -> Vec<String> {
    let mut lines: Vec<String> = items.iter().map(|item| without_ids(&format!("{item:?}"))).collect();
    lines.sort();
    lines
}

fn without_ids(text: &str) -> String {
    const ID: &str = "id: ObjectId(";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(ID) {
        out.push_str(&rest[..at]);
        let after = &rest[at + ID.len()..];
        let close = after.find(')').map_or(after.len(), |close| close + 1);
        rest = after[close..].strip_prefix(", ").unwrap_or(&after[close..]);
    }
    out.push_str(rest);
    out
}

/// Every half second of the first minute.
fn times() -> impl Iterator<Item = f64> {
    (0..120).map(|step| f64::from(step) * 0.5)
}

fn same_pictures(chart: &Chart, listed: &Chart) {
    if let Some(scene) = urg_renderer::ring::RingScene::new(chart, Default::default()) {
        let other = urg_renderer::ring::RingScene::new(listed, Default::default()).expect("still a ring chart");
        for at in times() {
            assert_eq!(
                sorted(&scene.auto_frame(at).notes),
                sorted(&other.auto_frame(at).notes),
                "the ring of {} at {at}",
                chart.id
            );
        }
    }
    if let Some(scene) = urg_renderer::lines::LineScene::new(chart) {
        let other = urg_renderer::lines::LineScene::new(listed).expect("still a line chart");
        for at in times() {
            let (frame, other_frame) = (scene.auto_frame(at), other.auto_frame(at));
            assert_eq!(
                sorted(&frame.notes),
                sorted(&other_frame.notes),
                "the notes of {} at {at}",
                chart.id
            );
            assert_eq!(
                format!("{:?}", frame.lines),
                format!("{:?}", other_frame.lines),
                "the lines of {} at {at}",
                chart.id
            );
        }
    }
}

fn same_auto_play(chart: &Chart, listed: &Chart) {
    use urg_gameplay::{falling, replay, ring};
    if chart.lines.is_some()
        && let (Ok(mut judge), Ok(mut other)) =
            (falling::KeyJudge::new(chart, 1.0), falling::KeyJudge::new(listed, 1.0))
    {
        for judge in [&mut judge, &mut other] {
            let inputs = judge.auto_inputs();
            replay::play(judge, &inputs).expect("the judge takes auto play");
            judge.finish();
        }
        assert_eq!(
            sorted(judge.judgments()),
            sorted(other.judgments()),
            "auto play on {}",
            chart.id
        );
    }
    if chart.ring.is_some()
        && let (Ok(mut judge), Ok(mut other)) = (
            ring::KeyJudge::new(chart, 1.0, ring::Schemes::AUTO),
            ring::KeyJudge::new(listed, 1.0, ring::Schemes::AUTO),
        )
    {
        for judge in [&mut judge, &mut other] {
            let inputs = judge.auto_inputs();
            replay::play(judge, &inputs).expect("the judge takes auto play");
            judge.finish();
        }
        assert_eq!(
            sorted(judge.judgments()),
            sorted(other.judgments()),
            "auto play on {}",
            chart.id
        );
    }
}

/// Reads, draws, auto plays and writes the sample in shuffled orders: each must match the sample as it is, and what
/// the writer makes of it must match what the writer makes of the sample.
fn check(format: &dyn ChartFormat, path: &str) {
    let document = document(format, path);
    let sample_written = written(format, &document);
    for seed in 1..=8 {
        let mut listed = document.clone();
        for chart in &mut listed.charts {
            *chart = reordered(chart, seed);
        }
        for (chart, other) in document.charts.iter().zip(&listed.charts) {
            same_pictures(chart, other);
            same_auto_play(chart, other);
        }
        let listed_written = written(format, &listed);
        for (chart, other) in sample_written.charts.iter().zip(&listed_written.charts) {
            same_pictures(chart, other);
            same_auto_play(chart, other);
        }
        for target in [Target::Ring, Target::Lines] {
            // Either order converts, or neither does.
            let (converted, other) = match (
                convert(&document, target, Strategy::BestEffort),
                convert(&listed, target, Strategy::BestEffort),
            ) {
                (Ok((converted, _)), Ok((other, _))) => (converted, other),
                (Err(_), Err(_)) => continue,
                (first, second) => panic!(
                    "{path} to {target:?} converts in one order only: {:?} and {:?}",
                    first.err(),
                    second.err()
                ),
            };
            for (chart, other) in converted.charts.iter().zip(&other.charts) {
                same_pictures(chart, other);
                same_auto_play(chart, other);
            }
        }
    }
}

#[test]
fn ring_charts_read_the_same_in_any_order() {
    check(&Simai, "simai/features/maidata.txt");
    check(&Ma2, "ma2/features/chart.ma2");
}

#[test]
fn line_charts_read_the_same_in_any_order() {
    check(&Rpe, "rpe/features/chart.json");
    check(&Pec, "pec/features/chart.pec");
    check(&Pgr, "pgr/features/chart.json");
    check(&Pbc, "pbc/features/chart.pbc");
}
