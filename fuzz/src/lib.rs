//! The pipeline every fuzz target runs: read, validate, summarize, write back and convert both ways. Errors are
//! expected; a panic, a hang or running out of memory is a bug, and so is a file that URG writes from a valid
//! document but cannot read again, or a text format whose output keeps changing when it is read and written again.
//! The `judges` target plays charts with the key judges instead, where a result that depends on how often the judge
//! is updated, or a part that is judged twice or never, is a bug too. The `expressions` and `audio` targets check
//! easing expressions and the sound analysis and effects for values that stop being finite numbers. The `scores`
//! target reads score backups from other players, where importing the same backup twice must add nothing.

use std::collections::BTreeMap;

use urg_converter::{Strategy, Target, convert};
use urg_format_ma2::Ma2;
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::{ChartFormat, Document, ExportOptions};

/// Every format a converted document is written to.
const WRITERS: [&dyn ChartFormat; 6] = [&Simai, &Ma2, &Rpe, &Pec, &Pgr, &Pbc];

/// Reads `input` with `format` and runs the rest of the pipeline on whatever it reads.
pub fn exercise_format(format: &dyn ChartFormat, input: &[u8]) {
    let _ = format.detect(input);
    if let Ok(output) = format.import(input) {
        write_and_read(format, &output.document, "the document it read");
        exercise_document(&output.document);
    }
}

/// Validates, summarizes, analyzes and serializes a document, asks where auto play's fingers are, and converts it
/// with every strategy to both playfields. Each conversion is compared with the document and written to every
/// format; when the document is valid, every file written must read back.
pub fn exercise_document(document: &Document) {
    let is_valid = !urg_core::diagnostics::has_errors(&urg_urc::validate(document));
    let _ = urg_urc::package::document_to_json(document);
    let _ = urg_urc::summary::render(&urg_urc::summary::document_info(document, "fuzz"));
    let _ = urg_library::Card::of("fuzz", document, "fuzz", 0);
    for chart in &document.charts {
        let _ = urg_analyzer::render(&urg_analyzer::ChartAnalysis::of(chart));
        let _ = urg_analyzer::groups::groups(chart);
    }
    exercise_transforms(document, is_valid);
    exercise_fingers(document);
    for target in [Target::Ring, Target::Lines] {
        for strategy in [
            Strategy::BestEffort,
            Strategy::Strict,
            Strategy::Gameplay,
            Strategy::Presentation,
        ] {
            if let Ok((converted, _)) = convert(document, target, strategy) {
                let _ = urg_converter::diff::diff(document, &converted);
                exercise_drawing(&converted);
                for writer in WRITERS {
                    if is_valid {
                        write_and_read(writer, &converted, &format!("{target:?} with {strategy:?}"));
                    } else {
                        let _ = writer.export(&converted, &ExportOptions::default());
                    }
                }
            }
        }
    }
    let flicks = urg_converter::Options {
        breaks: urg_converter::BreakLayout::Flick,
        stars: urg_converter::StarLayout::Spin,
        slide_flicks: urg_converter::SlideFlickLayout::End,
        ..urg_converter::Options::default()
    };
    if is_valid && let Ok((converted, _)) = urg_converter::convert_with(document, Target::Lines, &flicks) {
        for writer in WRITERS {
            write_and_read(writer, &converted, "Lines with flicks for breaks");
        }
    }
}

/// Draws each chart at a few moments: every picture must hold finite numbers only (D341).
fn exercise_drawing(document: &Document) {
    const TIMES: [f64; 4] = [-1.0, 0.0, 2.0, 30.0];
    let is_finite = |svg: &str| !svg.contains("NaN") && !svg.contains("inf");
    for chart in &document.charts {
        if let Some(scene) = urg_renderer::lines::LineScene::new(chart) {
            for at in TIMES {
                let frame = scene.auto_frame(at);
                let effects = scene.auto_effects(at, 1.0);
                let svg = urg_renderer::svg::lines_svg(&frame, &effects, 800.0, 600.0, &[]);
                assert!(is_finite(&svg), "the judgment lines draw at {at}");
            }
        }
        if let Some(scene) = urg_renderer::ring::RingScene::new(chart, urg_renderer::ring::RingSettings::default()) {
            for at in TIMES {
                let svg = urg_renderer::svg::ring_svg(&scene, &scene.auto_frame(at), 800.0);
                assert!(is_finite(&svg), "the ring draws at {at}");
            }
        }
    }
}

/// Asks where auto play's fingers are across each chart: every finger must be at a finite point.
fn exercise_fingers(document: &Document) {
    for chart in &document.charts {
        let fingers = urg_playback::AutoFingers::new(chart);
        let Some(end) = fingers.end() else {
            continue;
        };
        for step in 0..=16_u32 {
            let seconds = end * f64::from(step) / 16.0;
            for finger in fingers.at(seconds) {
                assert!(
                    finger.point.x.is_finite() && finger.point.y.is_finite(),
                    "fingers are on the playfield"
                );
            }
        }
        let most = fingers.most();
        assert!(
            fingers.crowded(most).is_empty(),
            "no stretch needs more than the most fingers"
        );
        for limit in [0, 1, 2] {
            let crowds = fingers.crowded(limit);
            assert_eq!(
                crowds.is_empty(),
                most <= limit,
                "a stretch needs more than {limit} fingers"
            );
            for pair in crowds.windows(2) {
                assert!(pair[0].end <= pair[1].start, "stretches come in time order");
            }
            for crowd in crowds {
                assert!(crowd.start <= crowd.end && crowd.fingers > limit && crowd.fingers <= most);
                assert!(!crowd.notes.is_empty(), "a stretch has notes");
            }
        }
    }
}

/// Mirrors and rotates every chart, and changes its notes: a valid document stays valid, and the opposite transform
/// gives it back.
fn exercise_transforms(document: &Document, is_valid: bool) {
    use urg_converter::transform::{NoteChange, Transform, apply, change_notes, random};
    let original = urg_urc::package::document_to_json(document).ok();
    for (transform, opposite) in [
        (Transform::MirrorLeftRight, Transform::MirrorLeftRight),
        (Transform::MirrorUpDown, Transform::MirrorUpDown),
        (Transform::Rotate { steps: 3 }, Transform::Rotate { steps: -3 }),
        (Transform::Rotate { steps: 4 }, Transform::Rotate { steps: -4 }),
    ] {
        let mut turned = document.clone();
        if turned.charts.iter_mut().any(|chart| apply(chart, transform).is_err()) {
            continue;
        }
        let turned_is_valid = !urg_core::diagnostics::has_errors(&urg_urc::validate(&turned));
        assert_eq!(
            turned_is_valid, is_valid,
            "{transform:?} keeps the document as valid as it was"
        );
        for chart in &mut turned.charts {
            apply(chart, opposite).expect("the opposite transform applies");
        }
        assert_eq!(
            urg_urc::package::document_to_json(&turned).ok(),
            original,
            "{opposite:?} undoes {transform:?}"
        );
    }
    for seed in 0..3 {
        let mut turned = document.clone();
        for chart in &mut turned.charts {
            for transform in random(chart, seed) {
                apply(chart, transform).expect("random picks a transform the chart takes");
            }
        }
        if is_valid {
            let diagnostics = urg_urc::validate(&turned);
            assert!(
                !urg_core::diagnostics::has_errors(&diagnostics),
                "random transforms keep the document valid"
            );
        }
    }
    for change in [
        NoteChange::AllBreak,
        NoteChange::AllEx,
        NoteChange::AllTouch,
        NoteChange::NoSlideHeads,
        NoteChange::TouchToTap,
        NoteChange::Simplify,
    ] {
        let mut changed = document.clone();
        for chart in &mut changed.charts {
            let _ = change_notes(chart, change);
        }
        if is_valid {
            let diagnostics = urg_urc::validate(&changed);
            assert!(
                !urg_core::diagnostics::has_errors(&diagnostics),
                "{change:?} keeps the document valid"
            );
        }
    }
}

/// Writes `document` with `format` and reads the file back, which must work whenever writing does.
///
/// Every format must also settle: the first write may round or normalize what it is given, but writing what was read
/// back, reading that and writing it again gives the same file. The official Phigros chart and PBC store
/// floating-point numbers, so they settle only since their readers stopped adding noise to them (D384, D385).
fn write_and_read(format: &dyn ChartFormat, document: &Document, what: &str) {
    let options = ExportOptions::default();
    let Ok(written) = format.export(document, &options) else {
        return;
    };
    let read = match format.import(&written.bytes) {
        Ok(read) => read,
        Err(error) => panic!("{} cannot read what it wrote for {what}: {error}", format.name()),
    };
    let Ok(second) = format.export(&read.document, &options) else {
        panic!("{} cannot write again what it read back for {what}", format.name());
    };
    let read = format
        .import(&second.bytes)
        .unwrap_or_else(|error| panic!("{} cannot read its second file for {what}: {error}", format.name()));
    let third = format
        .export(&read.document, &options)
        .unwrap_or_else(|error| panic!("{} cannot write a third time for {what}: {error}", format.name()));
    assert!(
        second.bytes == third.bytes,
        "{} does not settle for {what}:\n{}\n---\n{}",
        format.name(),
        String::from_utf8_lossy(&second.bytes),
        String::from_utf8_lossy(&third.bytes),
    );
}

/// The most inputs one run of [`exercise_judges`] plays.
const MAX_INPUTS: usize = 512;

/// Reads a Simai chart from `input` up to its first zero byte and plays every chart in it, as it is and converted to
/// judgment lines, with the key inputs that the rest of `input` describes: two bytes each, the first giving the key
/// (its low three bits) and whether it goes down (bit 3), the second the time since the input before in 1/64 s.
/// The byte after the zero, which comes before the inputs, picks the rate, the button, Touch and Slide schemes and
/// the judge mode of the ring judge, and the number of zones of the line judge, each key playing a zone.
///
/// The touch judge of the judgment lines gets the same inputs as touches: each key is a touch across one of eight
/// strips of the canvas, going down where its key is pressed, moving one strip over when its key is pressed again
/// while it is down, and going up where its key is released.
///
/// Every part must be judged exactly once after the judge finishes, and the judgments must not change when the
/// judge is also updated between the inputs.
pub fn exercise_judges(input: &[u8]) {
    use urg_gameplay::ring::{ButtonScheme, JudgeMode, Rules, Schemes, SlideScheme, Strictness, TouchScheme};
    let (text, events) = match input.iter().position(|&byte| byte == 0) {
        Some(split) => (&input[..split], &input[split + 1..]),
        None => (input, &[][..]),
    };
    let Ok(output) = Simai.import(text) else {
        return;
    };
    let setting = events.first().copied().unwrap_or(0);
    let rate = [1.0, 0.5, 1.5, 2.0][usize::from(setting & 3)];
    let schemes = Schemes {
        buttons: if setting & 0x40 != 0 {
            ButtonScheme::AnyKey
        } else {
            ButtonScheme::Keys
        },
        touch: [TouchScheme::Auto, TouchScheme::AnyKey, TouchScheme::Keys][usize::from(setting >> 2) % 3],
        slide: [SlideScheme::Auto, SlideScheme::HoldAnyKey, SlideScheme::Keys][usize::from(setting >> 4) % 3],
    };
    let mode = if setting & 0x80 == 0 {
        JudgeMode::Modern
    } else {
        JudgeMode::Classic
    };
    // The setting byte is full, so the length of the events picks the window scale and the strictness.
    let rules = Rules {
        mode,
        strictness: [
            Strictness::Normal,
            Strictness::Maji,
            Strictness::Gachi,
            Strictness::Gori,
        ][(events.len() / 4) % 4],
        windows: [1.0, 0.5, 1.5, 2.0][events.len() % 4],
        is_slide_skipping: events.len() % 3 != 0,
    };
    let mut time = -1.0;
    let inputs: Vec<(u8, bool, f64)> = events
        .get(1..)
        .unwrap_or_default()
        .as_chunks::<2>()
        .0
        .iter()
        .take(MAX_INPUTS)
        .map(|pair| {
            time += f64::from(pair[1]) / 64.0;
            ((pair[0] & 7) + 1, pair[0] & 8 != 0, time)
        })
        .collect();
    for chart in &output.document.charts {
        play_ring(chart, rate, schemes, rules, &inputs);
    }
    if let Ok((lines, report)) = convert(&output.document, Target::Lines, Strategy::BestEffort) {
        for chart in &lines.charts {
            let limits = urg_gameplay::falling::Limits::PHIRA.scaled(rules.windows);
            play_lines(
                chart,
                rate,
                limits,
                LineZones::Strips(1 + ((setting >> 2) & 3)),
                &inputs,
            );
            play_lines(
                chart,
                rate,
                limits,
                LineZones::SourceKeys(&report.source_keys(chart)),
                &inputs,
            );
            play_touches(chart, rate, limits, &inputs);
        }
    }
}

/// The times at which a run that is updated between inputs also updates the judge: just before each input and
/// halfway to the next.
fn updates(inputs: &[(u8, bool, f64)]) -> Vec<f64> {
    let mut updates: Vec<f64> = inputs
        .windows(2)
        .flat_map(|pair| [pair[1].2 - 1e-3, f64::midpoint(pair[0].2, pair[1].2)])
        .collect();
    updates.sort_by(f64::total_cmp);
    updates
}

fn play_ring(
    chart: &urg_urc::Chart,
    rate: f64,
    schemes: urg_gameplay::ring::Schemes,
    rules: urg_gameplay::ring::Rules,
    inputs: &[(u8, bool, f64)],
) {
    use urg_gameplay::ring::KeyJudge;
    let judge = || KeyJudge::with_rules(chart, rate, schemes, rules).expect("a valid rate and window scale");
    let run = |updates: &[f64]| {
        let mut judge = judge();
        let mut next = 0;
        for &(key, is_press, at) in inputs {
            while next < updates.len() && updates[next] <= at {
                judge.advance(updates[next]);
                next += 1;
            }
            let played = if is_press {
                judge.press(key, at)
            } else {
                judge.release(key, at)
            };
            played.expect("inputs in time order");
        }
        judge.finish();
        judge
    };
    let plain = run(&[]);
    assert_eq!(
        plain.judgments().len(),
        plain.part_count(),
        "every ring part is judged once"
    );
    let updated = run(&updates(inputs));
    assert_eq!(
        plain.judgments(),
        updated.judgments(),
        "ring judgments do not depend on updates"
    );
    let mut replayed = judge();
    urg_gameplay::replay::play(&mut replayed, &replay_inputs(inputs, usize::from)).expect("a replay");
    replayed.finish();
    assert_eq!(
        plain.judgments(),
        replayed.judgments(),
        "a replay gives the ring judgments of the run"
    );
    let mut auto = judge();
    let auto_inputs = auto.auto_inputs();
    urg_gameplay::replay::play(&mut auto, &auto_inputs).expect("auto inputs are in time order on keys 1 to 8");
    auto.finish();
    assert_eq!(
        auto.judgments().len(),
        auto.part_count(),
        "auto play judges every ring part once"
    );
    // A stricter judge with the same windows lowers each grade the way the strictness says, and nothing else.
    let lenient = urg_gameplay::ring::Rules {
        strictness: urg_gameplay::ring::Strictness::Normal,
        ..rules
    };
    let mut normal = KeyJudge::with_rules(chart, rate, schemes, lenient).expect("a valid rate and window scale");
    urg_gameplay::replay::play(&mut normal, &replay_inputs(inputs, usize::from)).expect("a replay");
    normal.finish();
    assert_eq!(
        normal.judgments().len(),
        plain.judgments().len(),
        "strictness keeps every judgment"
    );
    for (lenient, strict) in normal.judgments().iter().zip(plain.judgments()) {
        let lowered = urg_gameplay::ring::Judgment {
            grade: lenient.grade.under(rules.strictness),
            ..*lenient
        };
        assert_eq!(&lowered, strict, "strictness only lowers grades");
    }
    let score = plain.score();
    assert!(
        (0.0..=101.0 + 1e-9).contains(&score.achievement()),
        "the achievement is a percentage"
    );
    assert!(
        score.dx_score() <= score.max_dx_score(),
        "the DX score stays below its highest"
    );
}

/// The fuzzed inputs as replay inputs, with keys numbered by `key_of`.
fn replay_inputs(inputs: &[(u8, bool, f64)], key_of: impl Fn(u8) -> usize) -> Vec<urg_gameplay::replay::Input> {
    use urg_gameplay::replay::Input;
    inputs
        .iter()
        .map(|&(key, is_press, at)| {
            let key = key_of(key);
            if is_press {
                Input::Press { key, at }
            } else {
                Input::Release { key, at }
            }
        })
        .collect()
}

/// How [`play_lines`] gives notes to keys.
enum LineZones<'a> {
    /// The screen is split into this many strips.
    Strips(u8),
    /// Each note takes the key of its source ring note, from the conversion report.
    SourceKeys(&'a std::collections::BTreeMap<urg_urc::ObjectId, Option<u8>>),
}

fn play_lines(
    chart: &urg_urc::Chart,
    rate: f64,
    limits: urg_gameplay::falling::Limits,
    zones: LineZones<'_>,
    inputs: &[(u8, bool, f64)],
) {
    use urg_gameplay::falling::KeyJudge;
    if chart.lines.is_none() {
        return;
    }
    let count = match zones {
        LineZones::Strips(count) => count,
        LineZones::SourceKeys(_) => 8,
    };
    let judge_of = |zones: &LineZones<'_>| {
        let judge = match zones {
            LineZones::Strips(count) => KeyJudge::with_zones(chart, rate, limits, *count),
            LineZones::SourceKeys(keys) => KeyJudge::with_custom_zones(chart, rate, limits, count, |_, note| {
                keys.get(&note.id).copied().flatten()
            }),
        };
        judge.expect("a valid rate and keys of the ring")
    };
    let run = |updates: &[f64]| {
        let mut judge = judge_of(&zones);
        let mut next = 0;
        for &(key, is_press, at) in inputs {
            let zone = usize::from((key - 1) % count);
            while next < updates.len() && updates[next] <= at {
                judge.advance(updates[next]);
                next += 1;
            }
            let played = if is_press {
                judge.press_zone(zone, at)
            } else {
                judge.release_zone(zone, at)
            };
            played.expect("inputs in time order");
        }
        judge.finish();
        judge
    };
    let plain = run(&[]);
    assert_eq!(
        plain.judgments().len(),
        plain.note_count(),
        "every line note is judged once"
    );
    let updated = run(&updates(inputs));
    assert_eq!(
        plain.judgments(),
        updated.judgments(),
        "line judgments do not depend on updates"
    );
    let mut replayed = judge_of(&zones);
    let zone_of = |key: u8| usize::from((key - 1) % count);
    urg_gameplay::replay::play(&mut replayed, &replay_inputs(inputs, zone_of)).expect("a replay");
    replayed.finish();
    assert_eq!(
        plain.judgments(),
        replayed.judgments(),
        "a replay gives the line judgments of the run"
    );
    let mut auto = judge_of(&zones);
    let auto_inputs = auto.auto_inputs();
    urg_gameplay::replay::play(&mut auto, &auto_inputs).expect("auto inputs are in time order in the zones");
    assert_eq!(auto.keys_down(), 0, "auto play lets go of every key");
    auto.finish();
    assert_eq!(
        auto.judgments().len(),
        auto.note_count(),
        "auto play judges every line note once"
    );
}

/// Plays the judgment lines of `chart` with the touch judge, the key inputs being touches as [`exercise_judges`]
/// says.
fn play_touches(chart: &urg_urc::Chart, rate: f64, limits: urg_gameplay::falling::Limits, inputs: &[(u8, bool, f64)]) {
    use urg_gameplay::falling::TouchJudge;
    use urg_gameplay::replay::Touch;
    let Some(lines) = &chart.lines else {
        return;
    };
    let strip = |strip: u8| (f64::from(strip % 8) + 0.5) / 8.0 - 0.5;
    let mut down = std::collections::BTreeMap::new();
    let touches: Vec<Touch> = inputs
        .iter()
        .filter_map(|&(key, is_press, at)| {
            let id = u64::from(key);
            let place = |strip_index: u8| strip(strip_index) * lines.canvas_width;
            match (is_press, down.get(&key).copied()) {
                (true, None) => {
                    down.insert(key, key);
                    Some(Touch::Down {
                        id,
                        at,
                        x: place(key),
                        y: 0.0,
                    })
                }
                (true, Some(on)) => {
                    let next = on.wrapping_add(1);
                    down.insert(key, next);
                    Some(Touch::Move {
                        id,
                        at,
                        x: place(next),
                        y: 0.0,
                    })
                }
                (false, Some(_)) => {
                    down.remove(&key);
                    Some(Touch::Up { id, at })
                }
                (false, None) => None,
            }
        })
        .collect();
    let initial = match TouchJudge::with_limits(chart, rate, limits) {
        Ok(judge) => judge,
        Err(urg_gameplay::JudgeError::HoldCheckLimit { .. }) => return,
        Err(error) => panic!("a valid rate and windows: {error}"),
    };
    let judge = || initial.clone();
    let run = |updates: &[f64]| {
        let mut judge = judge();
        let mut next = 0;
        for touch in &touches {
            while next < updates.len() && updates[next] <= touch.at() {
                judge.advance(updates[next]);
                next += 1;
            }
            judge.take(touch).expect("touches in time order");
        }
        judge.finish();
        judge
    };
    let plain = run(&[]);
    assert_eq!(
        plain.judgments().len(),
        plain.note_count(),
        "every line note is judged once by touch"
    );
    let updated = run(&updates(inputs));
    assert_eq!(
        plain.judgments(),
        updated.judgments(),
        "touch judgments do not depend on updates"
    );
    let mut auto = judge();
    let auto_touches = match auto.auto_touches() {
        Ok(touches) => touches,
        Err(urg_gameplay::JudgeError::AutoTouchLimit { .. } | urg_gameplay::JudgeError::TouchResolution) => return,
        Err(error) => panic!("auto touches must be finite: {error}"),
    };
    urg_gameplay::replay::play_touches(&mut auto, &auto_touches).expect("auto touches are in time order");
    assert_eq!(auto.touches_down(), 0, "auto play lifts every touch");
    auto.finish();
    assert_eq!(
        auto.judgments().len(),
        auto.note_count(),
        "auto play judges every line note once by touch"
    );
    let human = urg_gameplay::replay::humanize_touches(&auto_touches, 1, 0.05);
    let mut humanized = judge();
    urg_gameplay::replay::play_touches(&mut humanized, &human).expect("humanized touches are in time order");
    humanized.finish();
    assert_eq!(
        humanized.judgments().len(),
        humanized.note_count(),
        "humanized auto play judges every line note once by touch"
    );
}

/// Redacts and filters a log line. The input is text; its first line, when there is another after it, is a name to
/// hide.
///
/// Redacting must not panic, must hide the name, and must give the same text when run again on its own result. A
/// filter by the text of the line must show the entry.
pub fn exercise_logs(input: &[u8]) {
    let text = String::from_utf8_lossy(input);
    let (name, line) = text.split_once('\n').unwrap_or(("", &text));
    let mut redactor = urg_logging::Redactor::new();
    redactor.hide(name, "account");
    let redacted = redactor.redact(line);
    assert_eq!(redactor.redact(&redacted), redacted, "redacting again changes nothing");
    let in_label = ["<user>", "<email>", "<redacted>", "<account>"]
        .iter()
        .any(|label| label.contains(name));
    if name.chars().count() >= 3 && !name.contains(['<', '>']) && !in_label {
        assert!(!redacted.contains(name), "the hidden name is gone");
    }
    let entry = urg_logging::Entry {
        at: 0,
        level: urg_logging::Level::Info,
        module: "fuzz".to_owned(),
        message: redacted.clone(),
    };
    let filter = urg_logging::Filter {
        text: Some(redacted),
        ..urg_logging::Filter::default()
    };
    assert!(filter.matches(&entry), "an entry matches its own text");
}

/// Reads `input` as rich text and as LRC lyrics. Text escaped for markup must read back unchanged and with no tags,
/// lyrics come out sorted, and the characters lit at any moment stay within the line.
pub fn exercise_text(input: &[u8]) {
    let text = String::from_utf8_lossy(input);
    let (pieces, diagnostics) = urg_ui::markup::parse(&text);
    for diagnostic in &diagnostics {
        assert!(text.is_char_boundary(diagnostic.at), "a problem starts on a character");
    }
    for piece in &pieces {
        let (urg_ui::markup::Piece::Text { style, .. } | urg_ui::markup::Piece::Icon { style, .. }) = piece;
        let (smallest, largest) = urg_ui::markup::SIZE_RANGE;
        assert!((smallest..=largest).contains(&style.size), "sizes stay in range");
    }
    let escaped = urg_ui::markup::escape(&text);
    let (_, problems) = urg_ui::markup::parse(&escaped);
    assert!(problems.is_empty(), "escaped text has no tags");
    assert_eq!(
        urg_ui::markup::plain(&escaped),
        text,
        "escaped text reads back unchanged"
    );

    let (lyrics, _) = urg_ui::lyrics::parse_lrc(&text);
    assert!(lyrics.lines.is_sorted_by(|a, b| a.start <= b.start), "lines are sorted");
    for line in &lyrics.lines {
        for seconds in [line.start, line.start + 0.25, line.end.unwrap_or(line.start) - 0.001] {
            if let Some(now) = lyrics.at(seconds) {
                let sung = &lyrics.lines[now.line];
                let most = sung.text().chars().count() as f64;
                assert!(
                    (0.0..=most + 1e-9).contains(&now.lit),
                    "lit characters stay within the line"
                );
            }
        }
    }
    let json = serde_json::to_string(&lyrics).expect("lyrics are JSON");
    let back: urg_ui::lyrics::Lyrics = serde_json::from_str(&json).expect("lyrics read back");
    assert_eq!(back.lines.len(), lyrics.lines.len(), "every line reads back");
}

/// Tighter than the default limits, so a small input cannot expand past the fuzzer's memory limit.
const BUNDLE_FILES: usize = 256;
/// The most bytes a fuzzed bundle may unpack to.
const BUNDLE_SIZE: u64 = 8 << 20;

/// Reads `input` as a plugin package, a `.urs` resource pack and a `.urt` template package and checks them. A pack
/// or template description that was read must also write out again and read back. It also tells what kind of
/// media file `input` is, which must not depend on bytes past the part that is looked at.
pub fn exercise_bundles(input: &[u8]) {
    for name in ["a", "a.wgsl", "a.model3.json"] {
        let format = urg_urc::media::sniff(input, name);
        if input.len() >= urg_urc::media::SNIFF_LENGTH {
            let mut longer = input.to_vec();
            longer.push(b'x');
            assert_eq!(
                urg_urc::media::sniff(&longer, name),
                format,
                "only the start is looked at"
            );
        }
    }
    let template_limits = urg_urc::package::UnpackLimits {
        max_entries: BUNDLE_FILES,
        max_entry_size: BUNDLE_SIZE,
        max_total_size: BUNDLE_SIZE,
    };
    if let Ok(contents) = urg_editor::urt::read_archive(std::io::Cursor::new(input), template_limits) {
        let _ = contents.check();
        let mut written = std::io::Cursor::new(Vec::new());
        urg_editor::urt::write_archive(&contents.description, std::iter::empty::<(&str, &[u8])>(), &mut written)
            .expect("a template description that was read writes out again");
        written.set_position(0);
        let back = urg_editor::urt::read_archive(written, template_limits).expect("a written template reads back");
        assert_eq!(
            back.description.id, contents.description.id,
            "the template keeps its ID"
        );
    }
    let plugin_limits = urg_plugin::package::Limits {
        max_files: BUNDLE_FILES,
        max_total_size: BUNDLE_SIZE,
    };
    if let Ok(contents) = urg_plugin::package::read_archive(std::io::Cursor::new(input), plugin_limits) {
        let _ = contents.check();
        let _ = contents.entries_for("linux-x86_64", true);
        let _ = contents.entries_for("web", false);
    }
    let pack_limits = urg_resources::urs::Limits {
        max_files: BUNDLE_FILES,
        max_total_size: BUNDLE_SIZE,
    };
    let Ok(contents) = urg_resources::urs::read_archive(std::io::Cursor::new(input), pack_limits) else {
        return;
    };
    let _ = contents.check();
    for placement in contents.description.hud.values() {
        let _ = placement.position(1920.0, 1080.0);
    }
    let mut written = std::io::Cursor::new(Vec::new());
    urg_resources::urs::write_archive(&contents.description, std::iter::empty::<(&str, &[u8])>(), &mut written)
        .expect("a pack description that was read writes out again");
    written.set_position(0);
    let back = urg_resources::urs::read_archive(written, pack_limits).expect("a written pack reads back");
    assert_eq!(back.description.id, contents.description.id, "the pack keeps its ID");
    assert_eq!(
        back.description.name, contents.description.name,
        "the pack keeps its name"
    );
}

/// Reads `input` as an easing expression (D220, D223). Its value is a finite number or nothing for any variables,
/// one that doesn't react to play gives the same value whatever play is like, it reads back from JSON as the same
/// text, and baking an event shaped by it leaves only linear events.
pub fn exercise_expressions(input: &[u8]) {
    use urg_urc::expression::{Expression, Inputs, Variables};

    let text = String::from_utf8_lossy(input);
    let expression = Expression::parse(text.as_ref());
    assert_eq!(expression.source(), text, "the expression keeps its text");
    let json = serde_json::to_string(&expression).expect("an expression is JSON");
    let back: Expression = serde_json::from_str(&json).expect("an expression reads back");
    assert_eq!(back.source(), expression.source(), "the text reads back");
    assert_eq!(back.error(), expression.error(), "the same text parses the same way");
    let edges = [0.0, 0.5, 1.0, -3.0, 1.0e9, f64::MIN_POSITIVE, Inputs::NEVER];
    let busy = Inputs {
        beat: 8.0,
        combo: 120.0,
        hit: 0.0,
        miss: 0.25,
        level: 1.0,
        low: 0.5,
        mid: 0.25,
        high: 0.75,
        onset: 1.0,
    };
    for (index, &p) in edges.iter().enumerate() {
        let quiet = Variables {
            p,
            t: edges[(index + 1) % edges.len()],
            d: edges[(index + 2) % edges.len()],
            inputs: Inputs {
                beat: busy.beat,
                ..Inputs::default()
            },
        };
        let value = expression.eval(quiet);
        assert!(value.is_none_or(f64::is_finite), "a value is a finite number");
        if expression.error().is_some() {
            assert_eq!(value, None, "an expression that didn't parse has no value");
        }
        let played = expression.eval(Variables { inputs: busy, ..quiet });
        if !expression.is_reactive() {
            let same = match (value, played) {
                (Some(a), Some(b)) => a == b || (a - b).abs() <= 1e-12 * a.abs().max(b.abs()),
                (a, b) => a == b,
            };
            assert!(same, "only play makes an expression react to play");
        }
    }

    let mut chart = urg_urc::Chart::new("main", urg_core::Rational::from(120));
    let line = serde_json::json!({
        "id": 1,
        "layers": [{"move_x": [{"start": 0, "end": 2, "from": 0.0, "to": 1.0,
            "easing": {"curve": "linear", "expression": expression.source()}}]}],
    });
    let line = serde_json::from_value(line).expect("a line with any expression reads");
    chart.lines = Some(urg_urc::line::LinePlayfield {
        lines: vec![line],
        ..urg_urc::line::LinePlayfield::default()
    });
    let reactive = urg_urc::animation::reactive_events(&chart);
    assert_eq!(
        reactive,
        usize::from(expression.is_reactive()),
        "reactive events are counted"
    );
    let (baked, count) = urg_urc::animation::bake_expressions(&chart, urg_urc::animation::BAKE_STEPS_PER_BEAT);
    assert_eq!(count, 1, "the one expression event is baked");
    let playfield = baked.lines.as_ref().expect("the playfield stays");
    for event in playfield.lines.iter().flat_map(urg_urc::line::JudgeLine::events) {
        assert!(event.easing.expression.is_none(), "no expression is left");
        if let urg_urc::line::EventValue::Number(value) = event.to {
            assert!(value.is_finite(), "baked values are finite");
        }
    }
}

/// Reads `input` as sound: the first two bytes give the channel count, the next four the sample rate, and the rest
/// are samples as 32-bit floats, which may not be numbers at all. The waveform and the features must stay finite
/// and in range. The same bytes then pick a chain of effects; a chain that starts runs over samples from -1 to 1
/// and must give finite samples back.
pub fn exercise_audio(input: &[u8]) {
    use urg_audio::analysis::{FLOOR_DB, Features, Waveform};
    use urg_audio::effects::{Chain, Effect};

    let Some((head, rest)) = input.split_first_chunk::<6>() else {
        return;
    };
    let channels = u16::from_le_bytes([head[0], head[1]]) % 9;
    let rate = u32::from_le_bytes([head[2], head[3], head[4], head[5]]);
    let samples: Vec<f32> = rest
        .chunks_exact(4)
        .map(|bytes| f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        .collect();

    let waveform = Waveform::new(&samples, channels, rate);
    let duration = waveform.duration();
    assert!(
        duration.is_finite() && duration >= 0.0,
        "the length is a finite number of seconds"
    );
    for peak in waveform.columns(-1.0, duration + 1.0, 17) {
        assert!(
            peak.min.is_finite() && peak.max.is_finite() && peak.rms.is_finite(),
            "peaks are finite"
        );
        assert!(peak.min <= peak.max, "the lowest sample is no higher than the highest");
    }
    let features = Features::new(&samples, channels, rate);
    for step in 0..8 {
        let frame = features.at(duration * f64::from(step) / 7.0);
        for decibels in [frame.loudness, frame.low, frame.mid, frame.high] {
            assert!(
                decibels.is_finite() && decibels >= FLOOR_DB,
                "levels are finite and above the floor"
            );
        }
        assert!((0.0..=1.0).contains(&frame.onset), "onsets run from 0 to 1");
    }
    let onsets = features.onsets(0.3);
    assert!(onsets.is_sorted(), "onsets come in order");

    let pick = |index: usize| f64::from(*rest.get(index).unwrap_or(&0)) / 255.0;
    let effects: Vec<Effect> = (0..usize::from(head[0] % 4))
        .map(|slot| {
            let at = slot * 4;
            let (a, b, c) = (pick(at + 1), pick(at + 2), pick(at + 3));
            match rest.get(at).copied().unwrap_or(0) % 4 {
                0 => Effect::LowPass {
                    cutoff: 5.0 + a * 24_000.0,
                    resonance: b * 21.0,
                },
                1 => Effect::HighPass {
                    cutoff: 5.0 + a * 24_000.0,
                    resonance: b * 21.0,
                },
                2 => Effect::Echo {
                    delay: a * 4.1,
                    feedback: b,
                    mix: c,
                },
                _ => Effect::Reverb {
                    size: a * 1.1,
                    damping: b,
                    mix: c,
                },
            }
        })
        .collect();
    let rate = rate % 200_000;
    let Ok(mut chain) = Chain::new(&effects, rate, channels) else {
        assert!(
            effects.iter().any(|effect| effect.check().is_err()),
            "a chain of valid effects starts"
        );
        return;
    };
    let mut block: Vec<f32> = rest
        .chunks_exact(2)
        .map(|bytes| f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32_768.0)
        .collect();
    for _ in 0..2 {
        chain.process(&mut block);
        assert!(
            block.iter().all(|sample| sample.is_finite()),
            "effects give finite samples"
        );
    }
}

/// Reads `input` as a MajdataPlay score backup, the first byte giving the local offset for times without one.
/// Every score taken has a finite score and a chart the host matched, and importing the same backup again over
/// what it added adds nothing.
pub fn exercise_scores(input: &[u8]) {
    let (offset, json) = input.split_first().map_or((0, &[][..]), |(first, rest)| (*first, rest));
    let json = String::from_utf8_lossy(json);
    let local_offset_minutes = (i32::from(offset) - 128) * 15;
    let matches: BTreeMap<String, String> = ["a", "b", "0", ""]
        .iter()
        .map(|hash| ((*hash).to_owned(), format!("chart-{hash}")))
        .collect();
    let history = urg_gameplay::history::History::new();
    let Ok(first) = urg_gameplay::migrate::majdataplay(&json, &matches, &history, local_offset_minutes) else {
        return;
    };
    for imported in &first.scores {
        assert!(imported.record.score.is_finite(), "scores are finite");
        assert!(
            matches.values().any(|chart| *chart == imported.record.chart),
            "scores go to matched charts"
        );
    }
    let records = first.scores.iter().map(|imported| imported.record.clone()).collect();
    let history = urg_gameplay::history::History::from_records(records);
    let again = urg_gameplay::migrate::majdataplay(&json, &matches, &history, local_offset_minutes)
        .expect("a backup read once reads again");
    assert!(again.scores.is_empty(), "importing again adds nothing");
}
