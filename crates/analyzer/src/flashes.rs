//! Where a chart's judgment lines flash faster than is safe to look at, for VISION's "reduce visual stimulation"
//! setting: a detail page can warn before play, and with the setting on a host draws each such line with the
//! opacity and color it had just before the stretch, as [`steady_at`] says.
//!
//! The test follows the general flash threshold of WCAG 2.3.1: a flash is a pair of opposing changes in relative
//! luminance of at least a tenth, with the darker side below 0.8, and more than three flashes in any one second is
//! too many. A line's luminance is its opacity times the relative luminance of its color, sampled every
//! [`SAMPLE_BEATS`] of a beat. WCAG also counts only flashes over a large enough part of the screen; how much of
//! the screen a line covers depends on its texture, scale and the player's screen, so every line is checked and the
//! host decides how far to trust a warning for a thin line.
//!
//! ```
//! use urg_analyzer::flashes::flashes;
//! use urg_urc::ChartFormat;
//!
//! let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/samples/rpe/features/chart.json"));
//! let chart = urg_format_rpe::Rpe.import(&bytes.unwrap()).unwrap().document.charts.remove(0);
//! assert!(flashes(&chart).is_empty());
//! ```

use serde::Serialize;
use urg_core::Rational;
use urg_playback::Timeline;
use urg_urc::Chart;
use urg_urc::animation::Track;
use urg_urc::line::{Event, EventValue, JudgeLine};

/// How often a line is sampled, in beats: 1/64 of a beat is about 1/43 of a second at 90 BPM and finer at any
/// faster tempo.
pub const SAMPLE_BEATS: (i128, i128) = (1, 64);

/// The smallest change in relative luminance that counts toward a flash.
pub const LUMINANCE_STEP: f64 = 0.1;

/// The relative luminance the darker side of a flash must be below.
pub const DARK_BELOW: f64 = 0.8;

/// The most flashes allowed in any one second.
pub const MAX_FLASHES: usize = 3;

/// The most samples taken for the whole chart, so that a crafted chart cannot make the check run for long. A
/// line is sampled only while its alpha or color events run, so this covers about 360 lines that each change
/// through a whole three-minute song at 120 BPM; past it, the remaining lines are not checked.
pub const MAX_SAMPLES: usize = 1 << 23;

/// A stretch where one line flashes too often.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FlashStretch {
    /// The index of the line in the playfield.
    pub line: usize,
    /// The first change of the stretch, in song seconds.
    pub start: f64,
    /// The last change of the stretch, in song seconds.
    pub end: f64,
    /// The time of the last sample before the first change, in song seconds: the look to keep through the
    /// stretch when flashing is limited, as [`steady_at`] gives it.
    pub steady_at: f64,
    /// The most flashes in one second within the stretch.
    pub flashes: usize,
}

/// Every stretch of `chart` where a judgment line flashes more than [`MAX_FLASHES`] times a second, by line and
/// then by time. Empty for a chart with no judgment lines.
pub fn flashes(chart: &Chart) -> Vec<FlashStretch> {
    let Some(lines) = &chart.lines else {
        return Vec::new();
    };
    let timeline = Timeline::new(chart.timing.tempo.clone(), chart.timing.offset);
    let mut found = Vec::new();
    let mut budget = MAX_SAMPLES;
    for (index, line) in lines.lines.iter().enumerate() {
        let changes = changes(&samples(line, &timeline, &mut budget));
        found.extend(stretches(index, &changes));
    }
    found
}

/// The line's luminance at each sample, with the sample's song time, using up at most `budget` samples.
///
/// Between events every value stays put, so a line is sampled only while one of its alpha or color events runs,
/// and once where each starts; a jump between two events shows up between the last sample of one and the first of
/// the next.
fn samples(line: &JudgeLine, timeline: &Timeline, budget: &mut usize) -> Vec<(f64, f64)> {
    let alpha: Vec<Track<'_>> = line.layers.iter().map(|layer| Track::new(&layer.alpha)).collect();
    let has_alpha = line.layers.iter().any(|layer| !layer.alpha.is_empty());
    let mut colors: Vec<&Event> = line
        .extended
        .color
        .iter()
        .filter(|event| matches!((&event.from, &event.to), (EventValue::Color(_), EventValue::Color(_))))
        .collect();
    colors.sort_by_key(|event| event.start);
    let mut spans: Vec<(Rational, Rational)> = line
        .layers
        .iter()
        .flat_map(|layer| &layer.alpha)
        .chain(colors.iter().copied())
        .map(|event| (event.start, event.end.max(event.start)))
        .collect();
    spans.sort_unstable();
    let step = Rational::new(SAMPLE_BEATS.0, SAMPLE_BEATS.1).expect("the step is a fraction");
    let mut out: Vec<(f64, f64)> = Vec::new();
    let sample = |beat: Rational, out: &mut Vec<(f64, f64)>| {
        let opacity = if has_alpha {
            (alpha.iter().filter_map(|track| track.value(beat, false)).sum::<f64>() / 255.0).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let luminance = color_at(&colors, beat).map_or(1.0, relative_luminance);
        out.push((timeline.seconds_at(beat), opacity * luminance));
    };
    // The last beat sampled, so that overlapping events are not sampled twice.
    let mut done: Option<Rational> = None;
    for (from, to) in spans {
        let mut beat = match done {
            Some(last) if last >= to => continue,
            Some(last) if last >= from => match last.checked_add(step) {
                Ok(next) => next.min(to),
                Err(_) => break,
            },
            _ => from,
        };
        loop {
            if *budget == 0 {
                return out;
            }
            *budget -= 1;
            sample(beat, &mut out);
            done = Some(beat);
            if beat >= to {
                break;
            }
            let Ok(next) = beat.checked_add(step) else {
                break;
            };
            beat = next.min(to);
        }
    }
    out
}

/// The color at `beat` from color events sorted by start, or `None` without any.
fn color_at(events: &[&Event], beat: Rational) -> Option<[f64; 3]> {
    let started = events.partition_point(|event| event.start <= beat);
    let event = events.get(started.saturating_sub(1))?;
    let (EventValue::Color(from), EventValue::Color(to)) = (&event.from, &event.to) else {
        return None;
    };
    let progress = if beat <= event.start {
        0.0
    } else if beat >= event.end {
        1.0
    } else {
        beat.checked_sub(event.start)
            .and_then(|elapsed| {
                event
                    .end
                    .checked_sub(event.start)
                    .and_then(|length| elapsed.checked_div(length))
            })
            .map_or(1.0, Rational::to_f64)
    };
    let length = event.end.checked_sub(event.start).map_or(1.0, Rational::to_f64);
    let eased = event.easing.apply_over(progress, length);
    let mix = |channel: usize| {
        let (a, b) = (f64::from(from[channel]), f64::from(to[channel]));
        (a + (b - a) * eased).clamp(0.0, 255.0) / 255.0
    };
    Some([mix(0), mix(1), mix(2)])
}

/// The relative luminance of an sRGB color with channels from 0 to 1, as WCAG defines it.
fn relative_luminance(color: [f64; 3]) -> f64 {
    let linear = |channel: f64| {
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color[0]) + 0.7152 * linear(color[1]) + 0.0722 * linear(color[2])
}

/// The changes in luminance that count toward a flash, each as the time of the sample before it and its own time:
/// each moves at least [`LUMINANCE_STEP`] the other way from the extreme reached since the last, with the darker
/// side below [`DARK_BELOW`].
fn changes(samples: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let Some(&(_, first)) = samples.first() else {
        return Vec::new();
    };
    let mut times = Vec::new();
    // Before the first change, the lowest and highest values so far; after it, the extreme since the last change
    // and whether that change went up.
    let (mut low, mut high) = (first, first);
    let mut last: Option<(bool, f64)> = None;
    let mut before = samples[0].0;
    for &(at, value) in samples {
        let next = match last {
            None => {
                low = low.min(value);
                high = high.max(value);
                if value - low >= LUMINANCE_STEP && low < DARK_BELOW {
                    Some((true, value))
                } else if high - value >= LUMINANCE_STEP && value < DARK_BELOW {
                    Some((false, value))
                } else {
                    None
                }
            }
            Some((true, extreme)) if value > extreme => {
                last = Some((true, value));
                None
            }
            Some((false, extreme)) if value < extreme => {
                last = Some((false, value));
                None
            }
            Some((true, extreme)) if extreme - value >= LUMINANCE_STEP && value < DARK_BELOW => Some((false, value)),
            Some((false, extreme)) if value - extreme >= LUMINANCE_STEP && extreme < DARK_BELOW => Some((true, value)),
            Some(_) => None,
        };
        if let Some(change) = next {
            times.push((before, at));
            last = Some(change);
        }
        before = at;
    }
    times
}

/// The stretches of `line` where more than [`MAX_FLASHES`] flashes, two changes each, fall within one second.
fn stretches(line: usize, changes: &[(f64, f64)]) -> Vec<FlashStretch> {
    let limit = MAX_FLASHES * 2;
    let mut found: Vec<FlashStretch> = Vec::new();
    let mut start = 0;
    for end in 0..changes.len() {
        while changes[end].1 - changes[start].1 >= 1.0 {
            start += 1;
        }
        let count = end + 1 - start;
        if count <= limit {
            continue;
        }
        let flashes = count / 2;
        match found.last_mut() {
            Some(last) if changes[start].1 <= last.end => {
                last.end = changes[end].1;
                last.flashes = last.flashes.max(flashes);
            }
            _ => found.push(FlashStretch {
                line,
                start: changes[start].1,
                end: changes[end].1,
                steady_at: changes[start].0,
                flashes,
            }),
        }
    }
    found
}

/// The song time whose opacity and color line `line` should keep at `seconds` when the player has asked for less
/// visual stimulation: [`FlashStretch::steady_at`] of the stretch that covers `seconds`, or `None` outside every
/// stretch, where the line is drawn as the chart says. `stretches` is what [`flashes`] found for the chart.
///
/// Holding one look for a whole stretch keeps the time stateless, so seeking needs nothing extra, and keeps the
/// line's position, rotation and notes as they are.
pub fn steady_at(stretches: &[FlashStretch], line: usize, seconds: f64) -> Option<f64> {
    stretches
        .iter()
        .find(|stretch| stretch.line == line && stretch.start <= seconds && seconds <= stretch.end)
        .map(|stretch| stretch.steady_at)
}

#[cfg(test)]
mod tests {
    use urg_urc::ChartFormat;

    use super::*;

    fn wave(period: f64, seconds: f64, low: f64, high: f64) -> Vec<(f64, f64)> {
        let count = (seconds * 120.0) as usize;
        (0..count)
            .map(|index| {
                let at = index as f64 / 120.0;
                let phase = (at / period).floor() as i64 % 2 == 0;
                (at, if phase { high } else { low })
            })
            .collect()
    }

    #[test]
    fn slow_changes_are_no_flashes() {
        let changes = changes(&wave(0.5, 10.0, 0.0, 1.0));
        assert!(changes.len() > 10);
        assert!(stretches(0, &changes).is_empty());
    }

    #[test]
    fn five_flashes_a_second_are_found() {
        // On for 0.1 s and off for 0.1 s: five flashes a second, for 3 s.
        let changes = changes(&wave(0.1, 3.0, 0.0, 1.0));
        let found = stretches(2, &changes);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line, 2);
        assert!(found[0].flashes >= 4);
        assert!(found[0].start < 0.2 && found[0].end > 2.7);
        assert!(found[0].steady_at < found[0].start);
        assert_eq!(steady_at(&found, 2, 1.0), Some(found[0].steady_at));
        assert_eq!(steady_at(&found, 1, 1.0), None);
        assert_eq!(steady_at(&found, 2, 3.5), None);
    }

    #[test]
    fn small_or_bright_changes_do_not_count() {
        assert!(changes(&wave(0.1, 3.0, 0.5, 0.55)).is_empty());
        assert!(changes(&wave(0.1, 3.0, 0.85, 1.0)).is_empty());
    }

    #[test]
    fn lines_are_sampled_only_while_events_run() {
        let event = |at: i64, value: f64| Event {
            start: Rational::from_integer(at),
            end: Rational::from_integer(at),
            from: EventValue::Number(value),
            to: EventValue::Number(value),
            easing: urg_urc::line::Easing::LINEAR,
            extensions: urg_urc::Extensions::default(),
        };
        let mut line: JudgeLine = serde_json::from_value(serde_json::json!({"id": 1})).unwrap();
        line.layers = vec![urg_urc::line::EventLayer::default()];
        line.layers[0].alpha = vec![event(0, 255.0), event(1_000_000, 0.0)];
        let timeline = Timeline::new(
            urg_core::TempoMap::constant(Rational::from_integer(120)).unwrap(),
            Rational::from_integer(0),
        );
        let mut budget = 10;
        let found = samples(&line, &timeline, &mut budget);
        assert_eq!(found.len(), 2);
        assert_eq!(budget, 8);
        assert_eq!(found[1], (500_000.0, 0.0));
        let mut empty = 0;
        assert!(samples(&line, &timeline, &mut empty).is_empty());
    }

    #[test]
    fn luminance_follows_wcag() {
        assert!((relative_luminance([1.0, 1.0, 1.0]) - 1.0).abs() < 1e-9);
        assert_eq!(relative_luminance([0.0, 0.0, 0.0]), 0.0);
        let red = relative_luminance([1.0, 0.0, 0.0]);
        assert!((red - 0.2126).abs() < 1e-9);
    }

    #[test]
    fn a_flashing_line_in_a_chart_is_found() {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/samples/rpe/features/chart.json"
        ));
        let mut chart = urg_format_rpe::Rpe
            .import(&bytes.unwrap())
            .unwrap()
            .document
            .charts
            .remove(0);
        chart.timing.tempo = urg_core::TempoMap::constant(Rational::from_integer(120)).unwrap();
        let lines = chart.lines.as_mut().unwrap();
        let line = &mut lines.lines[0];
        line.extended.color.clear();
        line.layers.truncate(1);
        let layer = &mut line.layers[0];
        layer.alpha = (0..32)
            .map(|step| {
                let value = if step % 2 == 0 { 255.0 } else { 0.0 };
                Event {
                    start: Rational::new(step, 4).unwrap(),
                    end: Rational::new(step + 1, 4).unwrap(),
                    from: EventValue::Number(value),
                    to: EventValue::Number(value),
                    easing: urg_urc::line::Easing::LINEAR,
                    extensions: urg_urc::Extensions::default(),
                }
            })
            .collect();
        // A quarter beat at 120 BPM is 1/8 s: four flashes a second.
        let found: Vec<_> = flashes(&chart)
            .into_iter()
            .filter(|stretch| stretch.line == 0)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].flashes, 4);
        assert!(flashes(&Chart::new("empty", Rational::from_integer(120))).is_empty());
    }
}
