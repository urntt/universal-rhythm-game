//! The moments of a chart that sound cues can follow (D225): each note and the start of each line animation, with
//! the tags [`urg_audio::cues`] matches.
//!
//! | Tag | Moment |
//! | --- | --- |
//! | `note.tap`, `note.hold`, `note.touch`, `note.touch_hold`, `note.slide`, `note.raw` | A ring note starts |
//! | `mine.tap`, `mine.hold`, `mine.touch`, `mine.touch_hold`, `mine.slide` | A ring mine, not to be hit, starts |
//! | `note.tap`, `note.hold`, `note.flick`, `note.drag` | A line note reaches its line |
//! | `note_end.hold` | A line Hold ends |
//! | `fake.tap`, `fake.hold`, `fake.flick`, `fake.drag` | A fake line note, drawn but not played, reaches its line |
//! | `event.move_x`, `event.move_y`, `event.rotate`, `event.alpha`, `event.speed` | A line's layer event starts |
//! | `event.scale_x`, `event.scale_y`, `event.color` | A line's extended event starts |
//! | `event.text`, `event.incline`, `event.gif`, `event.paint` | A line's extended event starts |
//!
//! A cue on `note` follows every played note, and one on `event` every animation.
//!
//! ```
//! use urg_core::Rational;
//! use urg_playback::moments::moments;
//! use urg_urc::Chart;
//! use urg_urc::line::LinePlayfield;
//!
//! let mut chart = Chart::new("main", Rational::from(120));
//! let line = serde_json::from_str(
//!     r#"{"id": 1, "notes": [{"id": 2, "kind": "hold", "beat": 4, "end_beat": 6, "position_x": 0, "speed": 1,
//!         "size": 1, "y_offset": 0, "visible_time": 999, "alpha": 1}]}"#,
//! )
//! .unwrap();
//! chart.lines = Some(LinePlayfield { lines: vec![line], ..LinePlayfield::default() });
//! let tags: Vec<(f64, String)> = moments(&chart).into_iter().map(|moment| (moment.beat, moment.tag)).collect();
//! assert_eq!(tags, [(4.0, "note.hold".to_owned()), (6.0, "note_end.hold".to_owned())]);
//! ```

use urg_audio::cues::Moment;
use urg_urc::Chart;
use urg_urc::line::{Event, LineNoteKind};
use urg_urc::ring::RingNoteKind;

fn ring_kind(kind: &RingNoteKind) -> &'static str {
    match kind {
        RingNoteKind::Tap { .. } => "tap",
        RingNoteKind::Hold { .. } => "hold",
        RingNoteKind::Touch { .. } => "touch",
        RingNoteKind::TouchHold { .. } => "touch_hold",
        RingNoteKind::Slide { .. } => "slide",
        RingNoteKind::Raw { .. } => "raw",
    }
}

fn line_kind(kind: LineNoteKind) -> &'static str {
    match kind {
        LineNoteKind::Tap => "tap",
        LineNoteKind::Hold => "hold",
        LineNoteKind::Flick => "flick",
        LineNoteKind::Drag => "drag",
    }
}

/// Every moment of `chart` from the table above, in order of beat. Moments at the same beat keep the order of the
/// table, and within a kind the order of the chart.
pub fn moments(chart: &Chart) -> Vec<Moment> {
    let mut moments = Vec::new();
    for note in chart.ring.iter().flat_map(|ring| &ring.notes) {
        // A mine is not to be hit, so a cue that follows every note leaves it out, as it does a fake line note.
        let prefix = if note.modifiers.is_mine { "mine" } else { "note" };
        moments.push(Moment::new(
            note.beat.to_f64(),
            format!("{prefix}.{}", ring_kind(&note.kind)),
        ));
    }
    for line in chart.lines.iter().flat_map(|playfield| &playfield.lines) {
        for note in &line.notes {
            let prefix = if note.is_fake { "fake" } else { "note" };
            moments.push(Moment::new(
                note.beat.to_f64(),
                format!("{prefix}.{}", line_kind(note.kind)),
            ));
            if note.kind == LineNoteKind::Hold && !note.is_fake {
                moments.push(Moment::new(note.end_beat.to_f64(), "note_end.hold"));
            }
        }
        let mut events = |name: &str, events: &[Event]| {
            for event in events {
                moments.push(Moment::new(event.start.to_f64(), format!("event.{name}")));
            }
        };
        for layer in &line.layers {
            events("move_x", &layer.move_x);
            events("move_y", &layer.move_y);
            events("rotate", &layer.rotate);
            events("alpha", &layer.alpha);
            events("speed", &layer.speed);
        }
        let extended = &line.extended;
        events("scale_x", &extended.scale_x);
        events("scale_y", &extended.scale_y);
        events("color", &extended.color);
        events("text", &extended.text);
        events("incline", &extended.incline);
        events("gif", extended.gif.as_deref().unwrap_or_default());
        events("paint", extended.paint.as_deref().unwrap_or_default());
    }
    moments.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    moments
}

#[cfg(test)]
mod tests;
