//! Step through every difficulty of the charts given on the command line in both views, as a continuous playback
//! would draw them, and report what would show as a jump or a gap: frames that take long to prepare, notes that leave
//! the falling view before they reach their line, and notes that move much farther than usual between two frames,
//! in the falling view measured from their own line.
//!
//! ```text
//! cargo run --release -p urg-client --example sweep_frames -- path/to/chart.pez path/to/unpacked-folder
//! ```
//!
//! A folder is read as an unpacked Phira package. Each finding names the time, so it can be looked at with the
//! desktop player's `--at` and `--snapshot`.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use urg_client::{Picture, Player, Scene};
use urg_renderer::ring::RingPart;
use urg_urc::{ObjectId, PlayfieldKind};

/// Frames a second the sweep steps at, as a fast display would draw them.
const RATE: f64 = 120.0;
/// How far a note may move between two frames before it counts as a jump: a share of the canvas's longer side for
/// the falling view, and of the ring's radius for the ring.
const LINES_JUMP: f64 = 0.2;
const RING_JUMP: f64 = 0.35;
/// How far above its line a note last seen still was, as a share of the canvas height, for it to count as leaving
/// early, and how long before its time it has to go.
const EARLY_HEIGHT: f64 = 0.05;
const EARLY_SECONDS: f64 = 0.05;
/// How many findings of each kind to print for one view.
const SHOWN: usize = 4;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        return Err("give one or more chart files or unpacked Phira folders".into());
    }
    for path in paths {
        let path = Path::new(&path);
        let player = match open(path) {
            Ok(player) => player,
            Err(error) => {
                println!("{}: cannot open: {error}", path.display());
                continue;
            }
        };
        let ids: Vec<String> = player
            .source()
            .document()
            .charts
            .iter()
            .map(|chart| chart.id.clone())
            .collect();
        for id in ids {
            let mut player = player.for_difficulty(&id)?;
            for field in [PlayfieldKind::Ring, PlayfieldKind::Lines] {
                if player.view().field() != field && player.switch(field).is_err() {
                    continue;
                }
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?");
                println!("{name} [{id}] {field:?}: {}", sweep(&player));
            }
        }
    }
    Ok(())
}

fn open(path: &Path) -> Result<Player, Box<dyn std::error::Error>> {
    if path.is_dir() {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                files.push((
                    entry.file_name().to_string_lossy().into_owned(),
                    std::fs::read(entry.path())?,
                ));
            }
        }
        let packed = urg_client::exchange::pack_loose(files.iter().map(|(name, bytes)| (name.as_str(), &bytes[..])))?;
        return Ok(Player::read(&packed, None, None)?);
    }
    Ok(Player::read(&std::fs::read(path)?, None, None)?)
}

/// A drawn part, by its note and its place among the note's parts, with where it is, its opacity and how far above
/// its line it is.
type Point = ((ObjectId, u8), f64, f64, f64, f64);

#[derive(Default)]
struct Seen {
    last: f64,
    above: f64,
    position: Option<(f64, f64, f64)>,
    /// How far it moved between the two frames before, to tell a jump from a fast but steady movement.
    step: Option<f64>,
}

fn sweep(player: &Player) -> String {
    let (start, end) = (player.start(), player.end());
    let frames = ((end - start) * RATE).ceil().max(1.0) as usize;
    let starts: HashMap<ObjectId, (f64, bool)> = player
        .view()
        .notes()
        .spans()
        .iter()
        .map(|span| (span.id, (span.start, span.is_judged)))
        .collect();
    let (canvas, ring) = match player.view().scene() {
        Scene::Lines(scene) => (scene.canvas_size(), false),
        Scene::Ring { .. } => ((2.0, 2.0), true),
    };
    let mut seen: HashMap<(ObjectId, u8), Seen> = HashMap::new();
    let mut jumps = Vec::new();
    let mut invalid = Vec::new();
    let mut slow = Vec::new();
    let mut times = Vec::with_capacity(frames);
    for index in 0..=frames {
        let at = start + index as f64 / RATE;
        let began = Instant::now();
        let frame = player.frame_at(at);
        let took = began.elapsed();
        times.push(took);
        if took > Duration::from_millis(8) {
            slow.push((at, took));
        }
        // A ring note can be drawn as more than one part, as a Slide's star and its path are, and a fan-shaped Slide
        // has three stars; each part is followed on its own, by its kind and its place among the note's parts of that
        // kind. A path, drawn along its whole length, has no place to follow.
        let mut count: HashMap<(ObjectId, u8), u8> = HashMap::new();
        let mut nth = |id: ObjectId, kind: u8| {
            let n = count.entry((id, kind)).or_default();
            *n += 1;
            (id, kind * 16 + *n)
        };
        let points: Vec<Point> = match &frame.picture {
            Picture::Ring { notes, .. } => notes
                .notes
                .iter()
                .filter_map(|note| {
                    let part = match note.part {
                        RingPart::SlidePath { .. } => return None,
                        RingPart::SlideStar { .. } => 1,
                        RingPart::Hold { .. } => 2,
                        RingPart::Touch { .. } => 3,
                        _ => 0,
                    };
                    Some((nth(note.id, part), note.x, note.y, note.opacity, f64::INFINITY))
                })
                .collect(),
            Picture::Lines { field, .. } => field
                .notes
                .iter()
                .filter(|note| note.hold.is_none())
                // Measured along and across its own line, so a line that jumps, as charts often make it, is not a
                // jump of its notes.
                .map(|note| (nth(note.id, 0), note.along, note.above, note.opacity, note.above))
                .collect(),
        };
        for (id, x, y, opacity, above) in points {
            if !(x.is_finite() && y.is_finite()) {
                invalid.push(at);
                continue;
            }
            let entry = seen.entry(id).or_default();
            if opacity > 0.05 {
                entry.last = at;
                entry.above = above;
            }
            if let Some((px, py, then)) = entry.position
                && (at - then - 1.0 / RATE).abs() < 1e-9
            {
                let moved = (x - px).hypot(y - py);
                let limit = if ring {
                    RING_JUMP
                } else {
                    LINES_JUMP * canvas.0.max(canvas.1)
                };
                // A star on a fast Slide moves far on every frame; only a step much longer than the one before is
                // a jump.
                let sudden = entry.step.is_none_or(|step| moved > 4.0 * step);
                if moved > limit && sudden && opacity > 0.05 {
                    jumps.push((at, moved / limit));
                }
                entry.step = Some(moved);
            } else {
                entry.step = None;
            }
            entry.position = Some((x, y, at));
        }
    }
    let early: Vec<(f64, f64)> = if ring {
        Vec::new()
    } else {
        seen.iter()
            .filter_map(|((id, _), seen)| {
                let (time, judged) = *starts.get(id)?;
                let gone = time - seen.last;
                (judged && gone > EARLY_SECONDS && seen.above > EARLY_HEIGHT * canvas.1 && seen.last < end - 1.0)
                    .then_some((seen.last, gone))
            })
            .collect()
    };
    times.sort_unstable();
    let p99 = times[times.len() * 99 / 100].as_secs_f64() * 1e3;
    let max = times.last().map_or(0.0, |t| t.as_secs_f64() * 1e3);
    let mut out = format!(
        "{} frames, p99 {p99:.2} ms, max {max:.2} ms; {} slow, {} jumps, {} left early, {} invalid",
        times.len(),
        slow.len(),
        jumps.len(),
        early.len(),
        invalid.len()
    );
    let mut early = early;
    early.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (at, gone) in early.iter().take(SHOWN) {
        out += &format!("\n    left early at {at:.3} s, {gone:.3} s before its time");
    }
    for (at, ratio) in jumps.iter().take(SHOWN) {
        out += &format!("\n    jump at {at:.3} s, {ratio:.1} times the limit");
    }
    for (at, took) in slow.iter().take(SHOWN) {
        out += &format!("\n    slow frame at {at:.3} s, {:.2} ms", took.as_secs_f64() * 1e3);
    }
    out
}
