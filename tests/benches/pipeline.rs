//! Timing of the steps every conversion runs: reading and writing Simai and the judgment line formats (RPE, PEC,
//! official Phigros JSON and PBC), converting between the two playfields and storing URC JSON, and of playing a
//! chart through the key judges, stretching stereo audio, drawing and editing every note at once. Generated
//! inputs let us compare commits on one machine. Real charts and target devices need separate measurements.
//!
//! Run with `cargo bench -p urg-tests --bench pipeline`; add `-- simai` to run only the benchmarks whose name has
//! `simai` in it.

#![allow(missing_docs)]

use std::fmt::Write as _;
use std::hint::black_box;
use std::num::NonZeroU32;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use urg_audio::speed::{Pitch, Speed};
use urg_audio::stretch::Stretch;
use urg_converter::{BreakLayout, Options, StarLayout, Strategy, Target, convert, convert_with};
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::geometry::{judgment_areas, slide_path};
use urg_urc::ring::{Key, SlideSegment, SlideShape};
use urg_urc::{ChartFormat, Document, ExportOptions};

/// The judgment line formats, each read from what it writes for the converted chart.
const LINE_FORMATS: [(&str, &dyn ChartFormat); 4] = [("rpe", &Rpe), ("pec", &Pec), ("pgr", &Pgr), ("pbc", &Pbc)];

/// Chart sizes in measures of sixteenth notes. 200 measures is about a long song at 180 BPM with every slot filled.
const MEASURES: [usize; 2] = [20, 200];

/// The notes one measure cycles through: taps, a double, a hold, slides of several shapes, a break, Touch and EX.
const PATTERN: [&str; 16] = [
    "1", "2", "3/7", "4h[8:1]", "5", "6-2[8:1]", "7", "8b", "B1", "C", "1>5[8:1]", "2x", "3", "4^7[8:1]", "E2", "5",
];

/// A Simai chart with `measures` measures of sixteenth notes, a BPM change every eight measures.
fn simai_chart(measures: usize) -> String {
    let mut text = String::from("&title=Benchmark\n&inote_5=(180){16}");
    for measure in 0..measures {
        if measure % 8 == 7 {
            let bpm = if measure % 16 == 7 { 200 } else { 180 };
            let _ = write!(text, "({bpm})");
        }
        for note in PATTERN {
            text.push_str(note);
            text.push(',');
        }
        text.push('\n');
    }
    text.push_str("E\n");
    text
}

fn simai_document(measures: usize) -> Document {
    Simai
        .import(simai_chart(measures).as_bytes())
        .unwrap_or_else(|error| panic!("the generated Simai chart does not read: {error}"))
        .document
}

fn lines_document(measures: usize) -> Document {
    convert(&simai_document(measures), Target::Lines, Strategy::BestEffort)
        .unwrap_or_else(|error| panic!("the generated chart does not convert: {error}"))
        .0
}

fn line_chart(format: &dyn ChartFormat, measures: usize) -> Vec<u8> {
    format
        .export(&lines_document(measures), &ExportOptions::default())
        .unwrap_or_else(|error| panic!("the converted chart does not write as {}: {error}", format.name()))
        .bytes
}

/// An RPE chart with two lines that move, turn and change speed every beat, the second following the first, and
/// `measures`
/// measures of sixteenth notes that alternate between taps, drags, holds and flicks across both lines.
fn rpe_motion_chart(measures: usize) -> Vec<u8> {
    let beats = measures * 4;
    let time = |sixteenths: usize| format!("[{}, {}, 4]", sixteenths / 4, sixteenths % 4);
    let events = |amplitude: f64| {
        (0..beats)
            .map(|beat| {
                let value = |at: usize| amplitude * if at.is_multiple_of(2) { 1.0 } else { -1.0 };
                format!(
                    r#"{{"easingType": 2, "start": {}, "end": {}, "startTime": [{beat}, 0, 1],
                    "endTime": [{}, 0, 1]}}"#,
                    value(beat),
                    value(beat + 1),
                    beat + 1
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let notes = |line: usize| {
        (0..measures * 16)
            .filter(|slot| slot % 2 == line)
            .map(|slot| {
                let kind = [1, 4, 2, 3][slot / 2 % 4];
                let end = if kind == 2 { slot + 2 } else { slot };
                let x = (slot % 9) as f64 * 75.0 - 300.0;
                format!(
                    r#"{{"type": {kind}, "startTime": {}, "endTime": {}, "positionX": {x}, "above": 1}}"#,
                    time(slot),
                    time(end)
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    // Speed changes every beat, so note heights depend on every earlier speed event.
    let speeds = || {
        (0..beats)
            .map(|beat| {
                let speed = if beat % 3 == 0 { 12.0 } else { 7.0 };
                format!(
                    r#"{{"start": {speed}, "end": {speed}, "startTime": [{beat}, 0, 1], "endTime": [{}, 0, 1]}}"#,
                    beat + 1
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let line = |father: i32, notes: String| {
        format!(
            r#"{{"father": {father}, "eventLayers": [{{"moveXEvents": [{}], "moveYEvents": [{}], "rotateEvents": [{}],
            "alphaEvents": [], "speedEvents": [{}]}}], "notes": [{notes}]}}"#,
            events(200.0),
            events(50.0),
            events(15.0),
            speeds()
        )
    };
    format!(
        r#"{{"BPMList": [{{"bpm": 180.0, "startTime": [0, 0, 1]}}], "META": {{"RPEVersion": 150, "offset": 0}},
        "judgeLineList": [{}, {}]}}"#,
        line(-1, notes(0)),
        line(0, notes(1))
    )
    .into_bytes()
}

fn read(c: &mut Criterion) {
    let mut group = c.benchmark_group("read");
    for measures in MEASURES {
        let simai = simai_chart(measures);
        group.throughput(Throughput::Bytes(simai.len() as u64));
        group.bench_with_input(BenchmarkId::new("simai", measures), simai.as_bytes(), |b, input| {
            b.iter(|| Simai.import(black_box(input)));
        });
        let moving = rpe_motion_chart(measures);
        group.throughput(Throughput::Bytes(moving.len() as u64));
        group.bench_with_input(
            BenchmarkId::new("moving_rpe", measures),
            moving.as_slice(),
            |b, input| {
                b.iter(|| Rpe.import(black_box(input)));
            },
        );
        for (name, format) in LINE_FORMATS {
            let bytes = line_chart(format, measures);
            group.throughput(Throughput::Bytes(bytes.len() as u64));
            group.bench_with_input(BenchmarkId::new(name, measures), bytes.as_slice(), |b, input| {
                b.iter(|| format.import(black_box(input)));
            });
        }
    }
    group.finish();
}

/// Compare one revolution with a tenfold increase in both vertices and samples, keeping the same corner angles.
fn slide_areas(c: &mut Criterion) {
    let mut group = c.benchmark_group("slide_areas");
    let key = Key::new(1).expect("the first key");
    let arc = SlideSegment {
        shape: SlideShape::Arc { clockwise: true },
        end: key,
        via: None,
    };
    for turns in [1, 10] {
        let path = slide_path(key, &vec![arc.clone(); turns]);
        group.bench_with_input(BenchmarkId::from_parameter(turns), &path, |b, path| {
            b.iter(|| judgment_areas(black_box(path)));
        });
    }
    group.finish();
}

fn conversion(c: &mut Criterion) {
    let mut group = c.benchmark_group("convert");
    for measures in MEASURES {
        let ring = simai_document(measures);
        group.bench_with_input(BenchmarkId::new("ring_to_lines", measures), &ring, |b, document| {
            b.iter(|| convert(black_box(document), Target::Lines, Strategy::BestEffort));
        });
        // Read back from RPE, so the conversion cannot restore the ring playfield kept from the Simai chart.
        let lines = Rpe
            .import(&line_chart(&Rpe, measures))
            .unwrap_or_else(|error| panic!("the written RPE chart does not read back: {error}"))
            .document;
        group.bench_with_input(BenchmarkId::new("lines_to_ring", measures), &lines, |b, document| {
            b.iter(|| convert(black_box(document), Target::Ring, Strategy::BestEffort));
        });
        let moving = Rpe
            .import(&rpe_motion_chart(measures))
            .unwrap_or_else(|error| panic!("the generated RPE chart does not read: {error}"))
            .document;
        group.bench_with_input(
            BenchmarkId::new("moving_lines_to_ring", measures),
            &moving,
            |b, document| {
                b.iter(|| convert(black_box(document), Target::Ring, Strategy::BestEffort));
            },
        );
    }
    group.finish();
}

/// Isolate lookups on the judgment line and on sets of simultaneous spinning star lines.
/// The stacked case deliberately stresses the maximum number of busy helpers, not a playable rhythm.
fn effect_conversion(c: &mut Criterion) {
    let mut group = c.benchmark_group("effects");
    for count in [512, 8_192] {
        for (name, pattern) in [
            ("break_flick", "1b,3b,5b,7b,"),
            ("spaced_stars", "1$,3$,5$,7$,"),
            ("stacked_stars", "1$,3$,5$,7$,"),
        ] {
            let text = format!("&inote_5=(180){{16}}{}E\n", pattern.repeat(count / 4));
            let mut chart = Simai
                .import(text.as_bytes())
                .expect("the generated effects read")
                .document;
            let ring = chart.charts[0].ring.as_mut().expect("a ring chart");
            assert_eq!(ring.notes.len(), count);
            if name == "stacked_stars" {
                for note in &mut ring.notes {
                    note.beat = urg_core::Rational::ONE;
                }
            }
            let options = Options {
                breaks: BreakLayout::Flick,
                stars: StarLayout::Spin,
                ..Options::default()
            };
            let (output, _) = convert_with(&chart, Target::Lines, &options).expect("effects convert");
            let lines = &output.charts[0].lines.as_ref().expect("judgment lines").lines;
            if name == "stacked_stars" {
                assert_eq!(lines.len(), 1 + count);
            } else if name == "spaced_stars" {
                assert!((2..count).contains(&lines.len()));
                assert_eq!(lines.iter().map(|line| line.notes.len()).sum::<usize>(), count);
            } else {
                assert_eq!(lines[0].notes.len(), count);
                assert!(
                    lines[0]
                        .notes
                        .iter()
                        .all(|note| note.kind == urg_urc::line::LineNoteKind::Flick)
                );
            }
            group.throughput(Throughput::Elements(count as u64));
            group.bench_with_input(BenchmarkId::new(name, count), &chart, |b, doc| {
                b.iter(|| convert_with(black_box(doc), Target::Lines, &options));
            });
        }
    }
    group.finish();
}

fn write(c: &mut Criterion) {
    let mut group = c.benchmark_group("write");
    for measures in MEASURES {
        let ring = simai_document(measures);
        group.bench_with_input(BenchmarkId::new("simai", measures), &ring, |b, document| {
            b.iter(|| Simai.export(black_box(document), &ExportOptions::default()));
        });
        let lines = lines_document(measures);
        let moving = Rpe
            .import(&rpe_motion_chart(measures))
            .unwrap_or_else(|error| panic!("the generated RPE chart does not read: {error}"))
            .document;
        for (name, format) in LINE_FORMATS {
            group.bench_with_input(BenchmarkId::new(name, measures), &lines, |b, document| {
                b.iter(|| format.export(black_box(document), &ExportOptions::default()));
            });
            group.bench_with_input(
                BenchmarkId::new(format!("moving_{name}"), measures),
                &moving,
                |b, document| {
                    b.iter(|| format.export(black_box(document), &ExportOptions::default()));
                },
            );
        }
    }
    group.finish();
}

fn urc(c: &mut Criterion) {
    let mut group = c.benchmark_group("urc");
    for measures in MEASURES {
        let document = lines_document(measures);
        let json = urg_urc::package::document_to_json(&document)
            .unwrap_or_else(|error| panic!("the document does not serialize: {error}"));
        group.bench_with_input(BenchmarkId::new("to_json", measures), &document, |b, document| {
            b.iter(|| urg_urc::package::document_to_json(black_box(document)));
        });
        group.throughput(Throughput::Bytes(json.len() as u64));
        group.bench_with_input(BenchmarkId::new("parse", measures), json.as_slice(), |b, input| {
            b.iter(|| urg_urc::package::parse_document(black_box(input)));
        });
        group.bench_with_input(
            BenchmarkId::new("parse_diagnostics", measures),
            json.as_slice(),
            |b, input| {
                b.iter(|| urg_urc::package::parse_document_with_diagnostics(black_box(input)));
            },
        );
        let mut newer = serde_json::to_value(&document).expect("the document serializes");
        newer["charts"][0]["ring"]["notes"][0]["trail"] = serde_json::json!({"enabled": true});
        let newer = serde_json::to_vec_pretty(&newer).expect("the newer document serializes");
        group.throughput(Throughput::Bytes(newer.len() as u64));
        group.bench_with_input(
            BenchmarkId::new("parse_unknown", measures),
            newer.as_slice(),
            |b, input| {
                b.iter(|| urg_urc::package::parse_document_with_diagnostics(black_box(input)));
            },
        );
        group.throughput(Throughput::Bytes(json.len() as u64));
        group.bench_with_input(BenchmarkId::new("validate", measures), &document, |b, document| {
            b.iter(|| urg_urc::validate(black_box(document)));
        });
    }
    group.finish();
}

/// Key inputs for a song of `measures` measures at 180 BPM: one press a frame, cycling through the eight keys, each
/// let go a frame later.
fn key_inputs(measures: usize) -> Vec<(u8, bool, f64)> {
    let frames = measures * 4 * 60 * 60 / 180;
    (0..frames)
        .flat_map(|frame| {
            let key = (frame % 8) as u8 + 1;
            let at = frame as f64 / 60.0;
            [(key, true, at), (key, false, at + 1.0 / 60.0)]
        })
        .collect()
}

fn judge(c: &mut Criterion) {
    use urg_gameplay::ring::{ButtonScheme, Schemes, SlideScheme, TouchScheme};
    let mut group = c.benchmark_group("judge");
    let schemes = Schemes {
        buttons: ButtonScheme::Keys,
        touch: TouchScheme::Keys,
        slide: SlideScheme::Keys,
    };
    for measures in MEASURES {
        let mut inputs = key_inputs(measures);
        inputs.sort_by(|a, b| a.2.total_cmp(&b.2));
        group.throughput(Throughput::Elements(inputs.len() as u64));
        let ring = simai_document(measures);
        group.bench_with_input(BenchmarkId::new("ring_keys", measures), &ring.charts[0], |b, chart| {
            b.iter(|| {
                let mut judge = urg_gameplay::ring::KeyJudge::new(chart, 1.0, schemes).expect("a valid rate");
                for &(key, is_press, at) in &inputs {
                    let played = if is_press {
                        judge.press(key, at)
                    } else {
                        judge.release(key, at)
                    };
                    played.expect("inputs in time order");
                }
                judge.finish();
                black_box(judge.score())
            });
        });
        let lines = lines_document(measures);
        group.bench_with_input(
            BenchmarkId::new("lines_keys", measures),
            &lines.charts[0],
            |b, chart| {
                b.iter(|| {
                    let mut judge = urg_gameplay::falling::KeyJudge::new(chart, 1.0).expect("a valid rate");
                    for &(_, is_press, at) in &inputs {
                        let played = if is_press { judge.press(at) } else { judge.release(at) };
                        played.expect("inputs in time order");
                    }
                    judge.finish();
                    black_box(judge.score())
                });
            },
        );
    }
    group.finish();
}

/// Working out what a judgment-line chart draws (D293): getting the chart ready, and 60 frames and 60 sets of hit
/// effects (D317) spread over the song, on the chart whose lines move, turn and change speed every beat; and 60
/// frames of the generated ring chart (D297).
fn render(c: &mut Criterion) {
    use urg_renderer::lines::LineScene;
    use urg_renderer::ring::{RingScene, RingSettings};
    let mut group = c.benchmark_group("render");
    for measures in MEASURES {
        let document = Rpe
            .import(&rpe_motion_chart(measures))
            .unwrap_or_else(|error| panic!("the motion chart does not read: {error}"))
            .document;
        let chart = &document.charts[0];
        group.bench_with_input(BenchmarkId::new("scene", measures), chart, |b, chart| {
            b.iter(|| LineScene::new(black_box(chart)));
        });
        let scene = LineScene::new(chart).expect("the chart has lines");
        // 180 BPM: four beats a measure take 4/3 seconds.
        let length = measures as f64 * 4.0 / 3.0;
        group.throughput(Throughput::Elements(60));
        group.bench_with_input(BenchmarkId::new("frames", measures), &scene, |b, scene| {
            b.iter(|| {
                (0..60)
                    .map(|frame| {
                        black_box(scene.auto_frame(length * f64::from(frame) / 60.0))
                            .notes
                            .len()
                    })
                    .sum::<usize>()
            });
        });
        group.bench_with_input(BenchmarkId::new("effects", measures), &scene, |b, scene| {
            b.iter(|| {
                (0..60)
                    .map(|frame| black_box(scene.auto_effects(length * f64::from(frame) / 60.0, 1.0)).len())
                    .sum::<usize>()
            });
        });
        let ring = simai_document(measures);
        let ring = RingScene::new(&ring.charts[0], RingSettings::default()).expect("the chart has ring notes");
        group.bench_with_input(BenchmarkId::new("ring_frames", measures), &ring, |b, scene| {
            b.iter(|| {
                (0..60)
                    .map(|frame| {
                        black_box(scene.auto_frame(length * f64::from(frame) / 60.0))
                            .notes
                            .len()
                    })
                    .sum::<usize>()
            });
        });
    }
    group.finish();
}

/// Every note of `chart`, as a selection.
fn every_note(chart: &urg_urc::Chart) -> urg_editor::clipboard::Selection {
    urg_editor::clipboard::Selection {
        ring_notes: chart
            .ring
            .iter()
            .flat_map(|ring| &ring.notes)
            .map(|note| note.id)
            .collect(),
        line_notes: chart
            .lines
            .iter()
            .flat_map(|lines| &lines.lines)
            .flat_map(|line| &line.notes)
            .map(|note| note.id)
            .collect(),
        ..Default::default()
    }
}

/// Editing every note at once (D340): moving the whole selection a beat later, and deleting it, each as one step
/// that is then undone, on the generated ring chart and on that chart converted to judgment lines.
fn edit(c: &mut Criterion) {
    use criterion::BatchSize;
    use urg_editor::Project;
    use urg_editor::delete::{Followers, delete};
    use urg_editor::nudge::move_by;
    let mut group = c.benchmark_group("edit");
    for measures in MEASURES {
        for (name, document) in [("ring", simai_document(measures)), ("lines", lines_document(measures))] {
            let selection = every_note(&document.charts[0]);
            let moved = move_by(&document.charts[0], &selection, urg_core::Rational::ONE).expect("notes move later");
            let deleted = delete(&document.charts[0], &selection, Followers::Remove).expect("the notes are there");
            for (action, edits) in [("move", moved), ("delete", deleted)] {
                group.bench_with_input(
                    BenchmarkId::new(format!("{name}_{action}"), measures),
                    &edits,
                    |b, edits| {
                        b.iter_batched(
                            || (Project::new(document.clone()), edits.clone()),
                            |(mut project, edits)| {
                                project.apply(action, edits).expect("the edits apply");
                                project.undo();
                                project
                            },
                            BatchSize::LargeInput,
                        );
                    },
                );
            }
        }
    }
    group.finish();
}

// One second of output in each case, excluding setup and decoding. Use different
// stereo signals so a search based on only one channel cannot reproduce a match.
fn stretch(c: &mut Criterion) {
    let mut group = c.benchmark_group("stretch");
    let output = NonZeroU32::new(48000).expect("positive sample rate");
    group.throughput(Throughput::Elements(u64::from(output.get())));
    for (input, rate) in [(48000, 0.5), (48000, 1.5), (44100, 0.75)] {
        let input = NonZeroU32::new(input).expect("positive sample rate");
        let samples: Vec<_> = (0..input.get() * 2)
            .map(|index| {
                let time = f64::from(index) * std::f64::consts::TAU / f64::from(input.get());
                [(440.0 * time).sin() as f32, (613.0 * time).cos() as f32]
            })
            .collect();
        let speed = Speed {
            rate,
            pitch: Pitch::Keep,
        };
        let mut sampler = Stretch::new(input, output, speed).expect("valid speed");
        group.bench_function(format!("{input}_{rate}"), |b| {
            b.iter(|| {
                sampler.reset();
                for frame in 0..output.get() {
                    let time = f64::from(frame) * rate / f64::from(output.get());
                    black_box(sampler.frame(&samples, time));
                }
            });
        });
        group.bench_function(format!("render_{input}_{rate}"), |b| {
            b.iter(|| {
                sampler.render(&samples, output.get() as usize, |_, sample| {
                    black_box(sample);
                });
            });
        });
    }
    group.finish();
}

criterion_group!(
    benches,
    read,
    slide_areas,
    conversion,
    effect_conversion,
    write,
    urc,
    judge,
    render,
    edit,
    stretch
);
criterion_main!(benches);
