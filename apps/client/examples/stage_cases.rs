//! Emit one native view per JSON line for comparison with the browser player before rasterization.

use std::io::{BufWriter, Write};
use std::path::Path;

use serde_json::{Value, json};
use urg_client::Player;
use urg_client::exchange::Request;
use urg_client::stage::{Layers, NoteCounter, Stage};
use urg_gameplay::demo::{State, Value as Score};
use urg_library::local::{RingDrags, RingFlicks};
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
        let mut layouts = vec![(Ring, "ring", None), (Lines, "lines", None)];
        if file.ends_with("Unary.pez") {
            layouts.push((Ring, "ring", Some((RingFlicks::Line, RingDrags::Key))));
            layouts.push((Ring, "ring", Some((RingFlicks::Key, RingDrags::Line))));
        }
        for (field, layout, gestures) in layouts {
            let mut options = urg_converter::Options::default();
            let (flicks, drags) = gestures.unzip();
            player.set_ring_gestures(urg_client::map_ring_gestures(&mut options, flicks, drags));
            player.set_mapping(options);
            player.switch(field)?;
            let view = player.view();
            let cues = view.cues();
            let sounds: Vec<_> = cues
                .iter()
                .map(|cue| {
                    let custom = cue.custom.map_or(-1.0, |index| index as f64);
                    [
                        cue.start,
                        cue.judged,
                        f64::from(cue.sound.code()),
                        custom,
                        f64::from(cue.group as u8),
                    ]
                })
                .collect();
            let mapping = view.report().map(|report| &report.summary);
            let document = player.source().document();
            let mut case = json!({
                "file":file, "to":to, "format":player.source().format().name(),
                "title":document.metadata.title, "artist":document.metadata.artist,
                "id":id, "field":layout, "mapping":mapping, "start":start, "end":end,
                "options": { "flicks": flicks, "drags": drags },
                "tempo":tempo, "bars":player.timeline().measure_lines(start, end), "sounds":sounds,
                "fireworkTimes":view.firework_times(),
                "touchHolds":&*view.touch_holds(),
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
            if gestures.is_some() {
                // Check both sides of the Tap / Flick pair and the independent Drag at 22¾.
                for quarter in [91, 214] {
                    let at = player.timeline().seconds_at(urg_core::Rational::new(quarter, 4)?);
                    positions.extend([at - 0.032, at, at + 0.04]);
                }
            }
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
            let loop_seconds = check_loop(player, &stage, state, size, at)?;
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
                "visibleNotes":notes.count(), "inset":stage.inset, "loopSeconds":loop_seconds,
            }));
        }
    }
    Ok(frames)
}

// Compare both hosts to a paused seek at the same speed. Flashes and contact trails
// use real-time durations, so the two rates can legitimately produce different geometry.
fn check_loop(player: &mut Player, direct: &Stage, state: State, size: [f64; 2], at: f64) -> Result<Option<f64>> {
    const INTERVAL: f64 = 0.125;
    let rate = player.transport().rate();
    // Form B with the same arithmetic as playback, even for hits off the binary grid.
    let end = at + INTERVAL * rate;
    if end <= at || end > player.end() {
        return Ok(None);
    }
    let middle = at.midpoint(end);
    let layers = Layers::default();
    let mut faster = Stage::default();
    player.set_rate(0.0, 2.0 * rate)?;
    if faster.draw(player, at, size, layers) != Some(state) {
        return Err(format!("demo changed with speed at {at}").into());
    }
    player.set_rate(0.0, rate)?;
    player.begin_loop(0.0, end, at)?;
    player.play(0.0);
    let mut live = Stage::default();
    live.draw(player, player.sample(INTERVAL * 0.5, None, 0.0).visual, size, layers);
    let stale = player.sample(INTERVAL, Some((0, middle)), 0.0);
    if !stale.resync
        || player.transport().position(INTERVAL).laps != 1
        || (stale.at, stale.visual) != (at, at)
        || live.draw(player, stale.visual, size, layers) != Some(state)
        || &live != direct
    {
        return Err(format!("loop return differs from direct seek at {at}, rate {rate}").into());
    }

    // The same cursor on the new lap is usable after the lead-in, still within the drift window.
    let current = player.sample(INTERVAL, Some((1, middle)), 0.0);
    let expected = if at < 0.0 { at } else { middle };
    if current.resync != (at < 0.0) || (current.at, current.visual) != (expected, expected) {
        return Err(format!("unexpected audio position after wrapping at {at}, rate {rate}").into());
    }
    player.seek(INTERVAL, middle)?;
    live.draw(player, player.sample(INTERVAL, None, 0.0).visual, size, layers);
    player.seek(INTERVAL, at)?;
    player.set_rate(INTERVAL, 2.0 * rate)?;
    let next = INTERVAL + INTERVAL * 0.5;
    let sample = player.sample(next, None, 0.0);
    if player.transport().position(next).laps != 1
        || (sample.at, sample.visual) != (at, at)
        || live.draw(player, sample.visual, size, layers) != Some(state)
        || live != faster
    {
        return Err(format!("loop return differs after rewind at {at}, rate {}", 2.0 * rate).into());
    }
    player.pause(next);
    player.set_loop(next, None)?;
    player.set_rate(next, rate)?;
    Ok(Some(INTERVAL))
}
