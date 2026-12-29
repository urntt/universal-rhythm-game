//! Samples PEZ fixtures through URG's real scene and scroll calculations.
//!
//! Pass a PEZ path followed by chart-relative times in milliseconds.
//! Prefix with `--sprites` to sample unjudged notes instead of judgment lines. Used by the optional
//! external player checks. Use only the trusted kit packages and the built-in Unary exports.
//! Use `--sprites --before` for the pose one nanosecond before each requested boundary.
//! With `--autoplay`, pass a PEZ and update rates in Hz to sample scores in song time.

use std::fs::File;
use std::{env, error::Error};

use serde_json::json;
use urg_core::Rational;
use urg_gameplay::demo::{Demo, Target, Value};
use urg_renderer::lines::{LineScene, Played};
use urg_urc::package::{ArchiveFiles, UnpackLimits};
use urg_urc::scroll::Scroll;
use urg_urc::source::SourcePolicy;
use urg_urc::{Chart, PlayfieldKind};

fn autoplay(chart: &Chart, rates: impl Iterator<Item = std::ffi::OsString>) -> Result<(), Box<dyn Error>> {
    let field = chart.lines.as_ref().ok_or("expected judgment lines")?;
    let demo = Demo::new(chart, PlayfieldKind::Lines).ok_or("missing automatic demonstration")?;
    let fake = field
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .filter(|note| note.is_fake)
        .count();
    let mut hits = Vec::new();
    for hit in demo.hits() {
        let Target::Line { line, kind } = hit.target else {
            return Err("unexpected ring hit".into());
        };
        hits.push(json!([line, kind, hit.start, hit.at]));
    }
    let last = demo.hits().last().ok_or("no hits")?.at;
    if !(0.0..=3600.0).contains(&last) {
        return Err("expected a short fixture or Unary".into());
    }
    let mut runs = Vec::new();
    for rate in rates {
        let hz = rate.to_str().ok_or("invalid rate")?.parse::<u32>()?;
        if !(1..=240).contains(&hz) {
            return Err("expected 1 to 240 Hz".into());
        }
        let ticks = (last * f64::from(hz)).ceil() as u32;
        let mut scores = Vec::new();
        let mut combo = 0;
        for tick in 0..=ticks {
            // Sample the player's actual lookup, including every hit in a chord.
            let state = demo.at(f64::from(tick) / f64::from(hz));
            if state.combo != combo {
                let Value::Points(score) = state.score else {
                    return Err("unexpected ring score".into());
                };
                combo = state.combo;
                scores.push(json!([tick, combo, score]));
            }
        }
        runs.push(json!({"hz": hz, "scores": scores}));
    }
    if runs.is_empty() {
        return Err("missing autoplay update rate".into());
    }
    let result = json!({"offset": chart.timing.offset.to_f64(), "fake": fake, "hits": hits, "runs": runs});
    println!("{result}");
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1).peekable();
    let play = args.next_if(|arg| arg == "--autoplay").is_some();
    let sprites = !play && args.next_if(|arg| arg == "--sprites").is_some();
    let before = sprites && args.next_if(|arg| arg == "--before").is_some();
    let path = args.next().ok_or("expected a PEZ path")?;
    let mut archive = ArchiveFiles::open(File::open(path)?, UnpackLimits::default())?;
    let names = archive.names();
    let mut read_error = None;
    let mut read = |name: &str| match archive.read(name) {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            read_error.get_or_insert(error);
            None
        }
    };
    let imported = urg_format_pez::import_with_policy(&names, &mut read, SourcePolicy::AsWritten);
    if let Some(error) = read_error {
        return Err(error.into());
    }
    let document = imported?.output.document;
    let chart = document.charts.first().ok_or("expected a chart")?;
    if play {
        return autoplay(chart, args);
    }
    let field = chart.lines.as_ref().ok_or("expected judgment lines")?;
    let scene = LineScene::new(chart)
        .ok_or("expected a line scene")?
        .with_alpha_codes(urg_format_pbc::has_alpha_codes(chart))
        .with_partial_hold_cover(urg_format_pez::has_partial_hold_cover(&document, chart))
        .with_uniform_note_scale(urg_format_pez::has_uniform_note_scale(&document));
    let scrolls: Vec<_> = field
        .lines
        .iter()
        .map(|line| Scroll::new(&line.layers, &chart.timing.tempo))
        .collect();
    let mut samples = Vec::new();
    for at in args {
        let millis = at.to_str().ok_or("invalid time")?.parse::<u32>()?;
        let seconds = Rational::new(i128::from(millis), 1000)?;
        let beat = chart.timing.tempo.beat_at(seconds)?;
        let audio = chart.timing.offset.checked_add(seconds)?;
        if sprites {
            // The external renderer has no judge or input device, so do not auto-hit notes here.
            // One representable step can land exactly on a different edge after
            // subtracting a visible duration. Clear that rounding noise while
            // remaining well inside the same interval of the test chart.
            let time = audio.to_f64() - if before { 1e-9 } else { 0.0 };
            let frame = scene.frame(time, |_| Played::Waiting);
            let notes: Vec<_> = frame
                .notes
                .iter()
                .map(|note| {
                    json!({
                        "kind": note.kind, "x": note.x, "y": note.y,
                        "rotation": note.rotation, "width": note.width, "opacity": note.opacity,
                        "height": note.height_scale * urg_urc::line::NOTE_WIDTH * field.canvas_width,
                        "mirrored": note.is_mirrored, "hold": note.hold.as_ref().map(|hold| json!({
                            "length": (hold.top - note.above).abs(), "head": hold.has_head
                        })),
                    })
                })
                .collect();
            samples.push(json!({"ms": millis, "notes":notes}));
            continue;
        }
        let mut frame = scene.auto_frame(audio.to_f64());
        frame.lines.sort_by_key(|line| line.line);
        let mut lines = Vec::new();
        for line in frame.lines {
            lines.push(json!({
                "x": line.pose.x, "y": line.pose.y, "rotation": line.pose.rotation,
                "opacity": line.opacity, "distance": scrolls[line.line].distance(beat),
            }));
        }
        samples.push(json!({"ms": millis, "lines": lines}));
    }
    println!("{}", serde_json::to_string(&samples)?);
    Ok(())
}
