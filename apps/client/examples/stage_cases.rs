//! Emit one native view per JSON line for comparison with the browser player before rasterization.

use std::io::{BufWriter, Write};
use std::path::Path;

use serde_json::{Value, json};
use urg_client::Player;
use urg_client::exchange::Request;
use urg_client::stage::{Layers, NoteCounter, Stage};
use urg_gameplay::demo::Value as Score;
use urg_urc::PlayfieldKind::{Lines, Ring};
use urg_urc::ring::{RingNoteKind, SlideDuration};
use urg_wasm::Chart;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const SOURCES: [&str; 10] = [
    "assets/songs/unary/Unary.pez",
    "assets/songs/unary/Unary.adx",
    "tests/samples/simai/features/maidata.txt",
    "tests/samples/simai/tempo/maidata.txt",
    "tests/samples/majsimai/features/maidata.txt",
    "tests/samples/ma2/features/chart.ma2",
    "tests/samples/rpe/features/chart.json",
    "tests/samples/pgr/features/chart.json",
    "tests/samples/pec/features/chart.pec",
    "tests/samples/pbc/features/chart.pbc",
];

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut out = BufWriter::new(std::io::stdout().lock());
    for file in SOURCES {
        let source = Chart::read_as_written(&std::fs::read(root.join(file))?, None, None, true)?;
        for to in ["urc", "urc-archive"] {
            // Each host writes its own copy. Reopen the bytes through the normal auto-detection path.
            let request: Request = serde_json::from_value(json!({"to":to}))?;
            let output = request.write(&source)?;
            output.readback?;
            let chart = Chart::read_as_written(&output.bytes, None, None, true)?;
            write_views(&mut out, file, Some(to), chart)?;
        }
        write_views(&mut out, file, None, source)?;
    }
    out.flush()?;
    Ok(())
}

fn write_views(out: &mut impl Write, file: &str, to: Option<&str>, chart: Chart) -> Result<()> {
    let ids: Vec<_> = chart.document().charts.iter().map(|level| level.id.clone()).collect();
    let mut player = Player::open(chart, Some(ids.first().ok_or("empty sample")?))?;
    for id in ids {
        player.select(&id)?;
        let joints = slide_joints(&player)?;
        let start = player.start();
        let end = player.end();
        let tempo: Vec<_> = player
            .timeline()
            .tempo_marks(f64::MIN, end)
            .iter()
            .map(|mark| [mark.at, mark.bpm.to_f64()])
            .collect();
        for (field, layout) in [(Ring, "ring"), (Lines, "lines")] {
            player.switch(field)?;
            let view = player.view();
            let cues = view.cues();
            let sounds: Vec<_> = cues
                .iter()
                .map(|cue| [cue.start, cue.judged, f64::from(u8::from(cue.is_path))])
                .collect();
            let mapping = view.report().map(|report| &report.summary);
            let document = player.source().document();
            let mut case = json!({
                "file":file, "to":to, "format":player.source().format().name(),
                "title":document.metadata.title, "artist":document.metadata.artist,
                "id":id, "field":layout, "mapping":mapping, "start":start, "end":end,
                "tempo":tempo, "bars":player.timeline().measure_lines(start, end), "sounds":sounds,
            });
            // Retain the original Unary regression positions. Use relative samples for shorter pieces.
            let [a, b, c, d] = if end > 120.0 {
                [5.25, 31.125, 68.25, 120.0]
            } else {
                [0.125, 0.375, 0.5, 0.75].map(|part| start + (end - start) * part)
            };
            let cue = cues
                .iter()
                .find(|cue| cue.judged > cue.start)
                .or(cues.first())
                .ok_or("no cues")?;
            let hit = cue.judged;
            let middle = cue.start.midpoint(hit);
            let mut positions = vec![
                start,
                a,
                b,
                c,
                d,
                end,
                middle,
                (hit - 0.001).max(start),
                hit,
                (hit + 0.001).min(end),
            ];
            positions.extend(&joints);
            for &[at, _] in tempo.iter().skip(1) {
                if start < at && at < end {
                    positions.extend([at - 0.001, at, at + 0.001]);
                }
            }
            case["frames"] = frames(&mut player, &positions)?.into();
            serde_json::to_writer(&mut *out, &case)?;
            writeln!(out)?;
        }
    }
    Ok(())
}

fn slide_joints(player: &Player) -> Result<Vec<f64>> {
    let chart = player.source().chart(Some(player.id()))?;
    let mut times = Vec::new();
    for note in chart.ring.iter().flat_map(|ring| &ring.notes) {
        let RingNoteKind::Slide { key, tracks, .. } = &note.kind else {
            continue;
        };
        for track in tracks {
            if matches!(&track.duration, SlideDuration::PerSegment(spans) if spans.len() > 1) {
                let paths = player.timeline().slide_paths(*key, &track.segments, track, note.beat);
                for pair in paths.windows(2) {
                    let at = pair[0].0;
                    times.extend([at - 0.001, at, at + 0.001]);
                }
            }
        }
    }
    Ok(times)
}

fn frames(player: &mut Player, positions: &[f64]) -> Result<Vec<Value>> {
    let mut stage = Stage::default();
    let mut notes = NoteCounter::default();
    let mut frames = Vec::new();
    for (size, rate, scroll) in [([1280.0, 720.0], 1.0, 1.0), ([390.0, 844.0], 0.75, 1.5)] {
        player.set_rate(0.0, rate)?;
        player.set_scroll_rate(scroll)?;
        for &at in positions {
            player.seek(0.0, at)?;
            let at = player.sample(0.0, None, 0.0).visual;
            let location = player.timeline().locate(at);
            let state = stage
                .draw_with_notes(player, at, size, Layers::default(), Some(&mut notes))
                .ok_or("missing demo")?;
            let score = match state.score {
                Score::Points(score) => f64::from(score),
                Score::Achievement(score) => score,
            };
            let labels: Vec<_> = stage
                .labels
                .iter()
                .map(|l| {
                    json!([
                        l.text, l.center.0, l.center.1, l.angle, l.size, l.scale, l.color, l.opacity
                    ])
                })
                .collect();
            frames.push(json!({
                "at":at, "size":size, "measure":location.measure, "beat":location.beat_in_measure,
                "rate":rate, "scroll":scroll, "combo":state.combo, "score":score, "last":state.last.map(|hit| hit.at),
                "labels":labels, "data":stage.batch.data(), "truncated":stage.batch.is_truncated(),
                "visibleNotes":notes.count(),
            }));
        }
    }
    Ok(frames)
}
