//! Typed controls for the desktop converter. Writers, mappings and validation stay in the shared Rust API.

use urg_client::exchange::{Inspection, Request};
use urg_converter::{
    BreakLayout, DragMapping, FireworkLayout, FlickMapping, LaneSource, MineLayout, Options, SlideFlickLayout,
    StarLayout, Strategy, Target, TouchLayout,
};
use urg_wasm::Format;

use crate::model::cycle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Reader,
    Level,
    Restore,
    Destination,
    Difficulty,
    Field,
    Encoding,
    Policy,
    Original,
    Advanced,
    Lanes,
    Width,
    Drags,
    Flicks,
    Touches,
    Stars,
    Fireworks,
    Breaks,
    Slides,
    Mines,
}

pub use urg_client::exchange::Destination;

pub const READERS: &[Option<Format>] = &[
    None,
    Some(Format::Urc),
    Some(Format::Adx),
    Some(Format::Pez),
    Some(Format::Simai),
    Some(Format::Ma2),
    Some(Format::Rpe),
    Some(Format::Pec),
    Some(Format::Pbc),
    Some(Format::Pgr),
];

#[derive(Debug, thiserror::Error)]
#[error("lane width must be a finite positive number")]
pub struct InvalidWidth;

#[derive(Clone)]
pub struct Form {
    pub dest: Destination,
    pub field: Option<Target>,
    pub encoding: Format,
    pub index: usize,
    pub all: bool,
    pub keep: bool,
    pub advanced: bool,
    pub rules: Options,
    // A partial exponent must survive blur and redraw without silently selecting automatic fitting.
    pub width: String,
}

impl Form {
    pub fn new(input: &Inspection, id: Option<&str>) -> Self {
        let charts = &input.info.charts;
        let index = charts.iter().position(|item| Some(item.id.as_str()) == id).unwrap_or(0);
        let ring = charts.get(index).is_some_and(|c| c.ring.is_some());
        Self {
            dest: Destination::File(if ring { Format::Pez } else { Format::Adx }),
            field: None,
            encoding: Format::Rpe,
            index,
            all: false,
            keep: false,
            advanced: false,
            rules: Options::default(),
            width: String::new(),
        }
    }

    pub fn target(&self) -> Option<Target> {
        self.dest.target(self.field)
    }

    pub fn lane_width(&self) -> Result<Option<f64>, InvalidWidth> {
        if self.width.is_empty() {
            return Ok(None);
        }
        self.width
            .parse::<f64>()
            .ok()
            .filter(|width| width.is_finite() && *width > 0.0)
            .map(Some)
            .ok_or(InvalidWidth)
    }

    pub fn request(&self, input: &Inspection) -> Result<Request, InvalidWidth> {
        let all = self.dest.multiple() && self.all;
        let chart = input.info.charts.get(self.index).filter(|_| !all).map(|c| c.id.clone());
        let field = self.target();
        let mut options = self.rules;
        if field == Some(Target::Ring) {
            options.lane_width = self.lane_width()?;
        }
        Ok(Request {
            to: self.dest.id().to_owned(),
            chart,
            field,
            options,
            keep_source: self.dest.keep_source() && self.keep,
            pez_format: (self.dest == Destination::File(Format::Pez)).then(|| self.encoding.name().to_owned()),
        })
    }

    pub fn controls(&self, count: usize) -> Vec<Choice> {
        use Choice::*;
        let mut controls = vec![Destination];
        if count > 1 {
            controls.push(Difficulty);
        }
        if self.dest.native() {
            controls.push(Field);
        }
        if self.dest == self::Destination::File(Format::Pez) {
            controls.push(Encoding);
        }
        let target = self.target();
        if target.is_some() {
            controls.push(Policy);
        }
        if self.dest.keep_source() {
            controls.push(Original);
        }
        if let Some(field) = target {
            controls.push(Advanced);
            if self.advanced {
                match field {
                    Target::Ring => controls.extend([Lanes, Width, Drags, Flicks]),
                    Target::Lines => controls.extend([Touches, Stars, Fireworks, Breaks, Slides, Mines]),
                }
            }
        }
        controls
    }

    pub fn change(&mut self, key: Choice, count: usize, reverse: bool) {
        if let Some((len, current)) = self.options(key, count) {
            self.set(key, count, cycle(current, len, reverse));
        }
    }

    /// How many choices `key` has among `count` difficulties and which is current, or `None` when the form
    /// does not choose it (D794).
    pub fn options(&self, key: Choice, count: usize) -> Option<(usize, usize)> {
        let o = &self.rules;
        fn at<T: PartialEq>(items: &[T], current: &T) -> (usize, usize) {
            (items.len(), items.iter().position(|item| item == current).unwrap_or(0))
        }
        Some(match key {
            Choice::Destination => at(Destination::ALL, &self.dest),
            Choice::Difficulty if count > 1 => {
                let multiple = self.dest.multiple();
                let current = if multiple && self.all { count } else { self.index };
                (count + usize::from(multiple), current)
            }
            Choice::Field => at(&FIELDS, &self.field),
            Choice::Encoding => at(&ENCODINGS, &self.encoding),
            Choice::Policy => at(&POLICIES, &o.strategy),
            Choice::Original => at(&[false, true], &self.keep),
            Choice::Advanced => at(&[false, true], &self.advanced),
            Choice::Lanes => at(&LANES, &o.lanes),
            Choice::Width => at(&widths(), &self.width.parse().ok()),
            Choice::Drags => at(&DRAGS, &o.drags),
            Choice::Flicks => at(&FLICKS, &o.flicks),
            Choice::Touches => at(&TOUCHES, &o.touches),
            Choice::Stars => at(&STARS, &o.stars),
            Choice::Fireworks => at(&FIREWORKS, &o.fireworks),
            Choice::Breaks => at(&BREAKS, &o.breaks),
            Choice::Slides => at(&SLIDES, &o.slide_flicks),
            Choice::Mines => at(&MINES, &o.mines),
            _ => return None,
        })
    }

    /// Choose the `index`th of `key`'s choices, in the order of [`Form::options`].
    pub fn set(&mut self, key: Choice, count: usize, index: usize) {
        let o = &mut self.rules;
        match key {
            Choice::Destination => self.dest = pick(Destination::ALL, self.dest, index),
            Choice::Difficulty if count > 1 => {
                self.all = self.dest.multiple() && index == count;
                if !self.all && index < count {
                    self.index = index;
                }
            }
            Choice::Field => self.field = pick(&FIELDS, self.field, index),
            Choice::Encoding => self.encoding = pick(&ENCODINGS, self.encoding, index),
            Choice::Policy => {
                *o = Options::from(pick(&POLICIES, o.strategy, index));
                self.width.clear();
            }
            Choice::Original => self.keep = pick(&[false, true], self.keep, index),
            Choice::Advanced => self.advanced = pick(&[false, true], self.advanced, index),
            Choice::Lanes => o.lanes = pick(&LANES, o.lanes, index),
            Choice::Width => {
                let width = widths().get(index).copied().flatten();
                self.width = width.map(|value| value.to_string()).unwrap_or_default();
            }
            Choice::Drags => o.drags = pick(&DRAGS, o.drags, index),
            Choice::Flicks => o.flicks = pick(&FLICKS, o.flicks, index),
            Choice::Touches => o.touches = pick(&TOUCHES, o.touches, index),
            Choice::Stars => o.stars = pick(&STARS, o.stars, index),
            Choice::Fireworks => o.fireworks = pick(&FIREWORKS, o.fireworks, index),
            Choice::Breaks => o.breaks = pick(&BREAKS, o.breaks, index),
            Choice::Slides => o.slide_flicks = pick(&SLIDES, o.slide_flicks, index),
            Choice::Mines => o.mines = pick(&MINES, o.mines, index),
            _ => {}
        }
    }
}

const FIELDS: [Option<Target>; 3] = [None, Some(Target::Ring), Some(Target::Lines)];
const ENCODINGS: [Format; 4] = [Format::Rpe, Format::Pec, Format::Pbc, Format::Pgr];
const POLICIES: [Strategy; 4] = [
    Strategy::BestEffort,
    Strategy::Strict,
    Strategy::Gameplay,
    Strategy::Presentation,
];
const LANES: [LaneSource; 2] = [LaneSource::Screen, LaneSource::Line];
const DRAGS: [DragMapping; 2] = [DragMapping::Slide, DragMapping::Tap];
const FLICKS: [FlickMapping; 4] = [
    FlickMapping::BreakEx,
    FlickMapping::Break,
    FlickMapping::Ex,
    FlickMapping::Tap,
];
const TOUCHES: [TouchLayout; 3] = [TouchLayout::Hover, TouchLayout::Converge, TouchLayout::Line];
const STARS: [StarLayout; 2] = [StarLayout::Plain, StarLayout::Spin];
const FIREWORKS: [FireworkLayout; 2] = [FireworkLayout::None, FireworkLayout::Lines];
const BREAKS: [BreakLayout; 2] = [BreakLayout::Marker, BreakLayout::Flick];
const SLIDES: [SlideFlickLayout; 3] = [SlideFlickLayout::None, SlideFlickLayout::Head, SlideFlickLayout::End];
/// Gray fake mines are only for the player's preview (D828); an exported chart drops them or covers them (D830).
const MINES: [MineLayout; 2] = [MineLayout::Drop, MineLayout::Block];

fn pick<T: Copy>(items: &[T], current: T, index: usize) -> T {
    items.get(index).copied().unwrap_or(current)
}

/// The common lane widths, automatic first. A width typed in that is not one of them counts as automatic.
fn widths() -> [Option<f64>; 7] {
    [
        None,
        Some(100.0),
        Some(125.0),
        Some(urg_converter::LANE_SPACING),
        Some(150.0),
        Some(175.0),
        Some(200.0),
    ]
}
