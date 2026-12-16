//! Reading and writing maimai MA2 charts (`.ma2`).
//!
//! MA2 is the tab-separated text format of the arcade game's chart files. A file starts with a header (`VERSION`,
//! `FES_MODE`, `BPM_DEF`, `MET_DEF`, `RESOLUTION`, `CLK_DEF`, `COMPATIBLE_CODE`), then lists tempo and meter
//! changes and one note a line, each placed by bar and tick, and ends with statistics such as `T_REC_TAP`. This
//! crate reads the 1.02 to 1.05 record names into a ring playfield and writes version 1.04 records back.
//! `docs/compatibility/ma2.md` lists what is supported.
//!
//! Bar 0 tick 0 is beat 0 of the chart, and every bar is four beats long: MA2 places notes by bars of
//! `RESOLUTION` ticks and its meter lines do not change the timing.
//!
//! # Examples
//!
//! ```
//! use urg_format_ma2::Ma2;
//! use urg_urc::ChartFormat;
//! use urg_urc::ring::RingNoteKind;
//!
//! let text = "VERSION\t0.00.00\t1.04.00\nRESOLUTION\t384\n\nBPM\t0\t0\t150.000\n\nNMTAP\t1\t0\t0\n";
//! let imported = Ma2.import(text.as_bytes())?;
//! let notes = &imported.document.charts[0].ring.as_ref().expect("a ring playfield").notes;
//! assert_eq!(notes[0].beat.to_string(), "4");
//! assert!(matches!(notes[0].kind, RingNoteKind::Tap { .. }));
//!
//! let exported = Ma2.export(&imported.document, &Default::default())?;
//! assert!(String::from_utf8_lossy(&exported.bytes).contains("NMTAP\t1\t0\t0\n"));
//! # Ok::<(), urg_urc::FormatError>(())
//! ```

mod read;
mod write;

use urg_core::Diagnostic;
use urg_urc::ring::{Key, SlideSegment, SlideShape};
use urg_urc::{ChartFormat, Document, ExportOptions, ExportOutput, FormatError, ImportOutput};

/// The format ID, also the namespace of the extensions this crate writes.
pub const FORMAT_ID: &str = "ma2";

/// The version of the `ma2` extension data.
pub const EXTENSION_VERSION: u32 = 1;

/// The ticks in a bar when the file gives no resolution, and the resolution [`Ma2::export`] writes by default.
pub const DEFAULT_RESOLUTION: i128 = 384;

/// The largest resolution the reader accepts.
const MAX_RESOLUTION: i128 = 1_000_000;

/// Every MA2 bar is four beats long, whatever the meter lines say.
const BEATS_PER_BAR: i128 = 4;

/// The record version [`Ma2::export`] writes when the document does not keep a newer one.
const WRITE_VERSION: &str = "1.04.00";

/// The MA2 chart format.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ma2;

/// The thirteen slide shapes of MA2, by record code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Straight,
    ArcCounterclockwise,
    ArcClockwise,
    LoopCounterclockwise,
    LoopClockwise,
    Zigzag,
    ZigzagMirrored,
    ThroughCenter,
    WideLoopCounterclockwise,
    WideLoopClockwise,
    BendCounterclockwise,
    BendClockwise,
    Fan,
}

const SHAPES: [(&str, Shape); 13] = [
    ("SI_", Shape::Straight),
    ("SCL", Shape::ArcCounterclockwise),
    ("SCR", Shape::ArcClockwise),
    ("SUL", Shape::LoopCounterclockwise),
    ("SUR", Shape::LoopClockwise),
    ("SSL", Shape::Zigzag),
    ("SSR", Shape::ZigzagMirrored),
    ("SV_", Shape::ThroughCenter),
    ("SXL", Shape::WideLoopCounterclockwise),
    ("SXR", Shape::WideLoopClockwise),
    ("SLL", Shape::BendCounterclockwise),
    ("SLR", Shape::BendClockwise),
    ("SF_", Shape::Fan),
];

/// How far the corner of a bent slide (`SLL`, `SLR`) is from its start, in keys clockwise.
const BEND_STEPS: i32 = 2;

impl Shape {
    fn from_code(code: &str) -> Option<Self> {
        SHAPES.iter().find(|(name, _)| *name == code).map(|(_, shape)| *shape)
    }

    fn code(self) -> &'static str {
        SHAPES
            .iter()
            .find(|(_, shape)| *shape == self)
            .map_or("SI_", |(name, _)| name)
    }

    /// The model segment of a slide from `start` to `end` with this shape.
    fn segment(self, start: Key, end: Key) -> SlideSegment {
        let (shape, via) = match self {
            Self::Straight => (SlideShape::Straight, None),
            Self::ArcCounterclockwise => (SlideShape::Arc { clockwise: false }, None),
            Self::ArcClockwise => (SlideShape::Arc { clockwise: true }, None),
            Self::LoopCounterclockwise => (SlideShape::CenterLoop { clockwise: false }, None),
            Self::LoopClockwise => (SlideShape::CenterLoop { clockwise: true }, None),
            Self::Zigzag => (SlideShape::Zigzag { mirrored: false }, None),
            Self::ZigzagMirrored => (SlideShape::Zigzag { mirrored: true }, None),
            Self::ThroughCenter => (SlideShape::ThroughCenter, None),
            Self::WideLoopCounterclockwise => (SlideShape::WideLoop { clockwise: false }, None),
            Self::WideLoopClockwise => (SlideShape::WideLoop { clockwise: true }, None),
            Self::BendCounterclockwise => (SlideShape::ViaKey, Some(start.rotate(-BEND_STEPS))),
            Self::BendClockwise => (SlideShape::ViaKey, Some(start.rotate(BEND_STEPS))),
            Self::Fan => (SlideShape::Fan, None),
        };
        SlideSegment { shape, end, via }
    }

    /// The shape of a model segment, or `None` for a bent slide whose corner MA2 cannot place.
    fn of(start: Key, segment: &SlideSegment) -> Option<Self> {
        Some(match segment.shape {
            SlideShape::Straight => Self::Straight,
            SlideShape::Arc { clockwise: false } => Self::ArcCounterclockwise,
            SlideShape::Arc { clockwise: true } => Self::ArcClockwise,
            SlideShape::CenterLoop { clockwise: false } => Self::LoopCounterclockwise,
            SlideShape::CenterLoop { clockwise: true } => Self::LoopClockwise,
            SlideShape::Zigzag { mirrored: false } => Self::Zigzag,
            SlideShape::Zigzag { mirrored: true } => Self::ZigzagMirrored,
            SlideShape::ThroughCenter => Self::ThroughCenter,
            SlideShape::WideLoop { clockwise: false } => Self::WideLoopCounterclockwise,
            SlideShape::WideLoop { clockwise: true } => Self::WideLoopClockwise,
            SlideShape::Fan => Self::Fan,
            SlideShape::ViaKey => match segment.via {
                Some(via) if via == start.rotate(-BEND_STEPS) => Self::BendCounterclockwise,
                Some(via) if via == start.rotate(BEND_STEPS) => Self::BendClockwise,
                _ => return None,
            },
            SlideShape::Code { .. } => return None,
        })
    }
}

fn decode(bytes: &[u8], diagnostics: &mut Vec<Diagnostic>) -> String {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(error) => {
            diagnostics.push(Diagnostic::warning(
                "ma2.invalid_utf8",
                format!("the file is not valid UTF-8 ({error}); invalid bytes were replaced"),
            ));
            String::from_utf8_lossy(bytes).into_owned()
        }
    }
}

impl ChartFormat for Ma2 {
    fn id(&self) -> &'static str {
        FORMAT_ID
    }

    fn name(&self) -> &'static str {
        "maimai MA2 chart"
    }

    fn file_extensions(&self) -> &'static [&'static str] {
        &["ma2"]
    }

    /// Accepts text whose first line is a `VERSION` record.
    fn detect(&self, bytes: &[u8]) -> bool {
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1 << 12)]);
        read::looks_like_ma2(&head)
    }

    fn import(&self, bytes: &[u8]) -> Result<ImportOutput, FormatError> {
        let mut diagnostics = Vec::new();
        let text = decode(bytes, &mut diagnostics);
        read::read(&text, diagnostics)
    }

    fn export(&self, document: &Document, options: &ExportOptions) -> Result<ExportOutput, FormatError> {
        write::write(document, options)
    }
}

#[cfg(test)]
mod tests;
