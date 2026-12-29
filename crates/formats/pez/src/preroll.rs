//! Keep a converted chart's lead-in outside Phira's frozen clock (D743, D744).

use std::borrow::Cow;

use super::ChartEncoding;
use urg_core::{Diagnostic, Rational};
use urg_urc::animation::{IntroPolicy, line_intro};
use urg_urc::line::{Easing, Event};
use urg_urc::{Chart, Document, FormatError};

/// Project only the selected chart. In particular, keep the source used by the editor and by
/// `urg-source.json` on its own beat grid, even when writing a different origin for Phira.
pub(super) fn project<'a>(
    document: &'a Document,
    chart: &Chart,
    encoding: ChartEncoding,
) -> Result<(Cow<'a, Document>, Option<Diagnostic>), FormatError> {
    let (selected, notice) = line_intro(chart, super::FORMAT_ID, IntroPolicy::FrozenClock)?;
    let Cow::Owned(mut written) = selected else {
        return Ok((Cow::Borrowed(document), notice));
    };
    if encoding == ChartEncoding::Rpe {
        anchor_speed(&mut written);
    }
    Ok((Cow::Owned(document.with_chart(written)), notice))
}

// Phira's legacy RPE integrator can extrapolate the initial ramp backwards
// through the new intro. Make the URC starting speed explicit on that interval.
fn anchor_speed(chart: &mut Chart) {
    for line in chart.lines.iter_mut().flat_map(|field| &mut field.lines) {
        for layer in &mut line.layers {
            if let Some(first) = layer.speed.iter().min_by_key(|event| event.start)
                && first.start.is_positive()
            {
                let intro = Event {
                    start: Rational::ZERO,
                    end: first.start,
                    from: first.from.clone(),
                    to: first.from.clone(),
                    easing: Easing::LINEAR,
                    extensions: Default::default(),
                };
                layer.speed.insert(0, intro);
            }
        }
    }
}
