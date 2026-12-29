//! Typed controls for the desktop converter. Writers, mappings and validation stay in the shared Rust API.

use urg_client::exchange::{Inspection, Request};
use urg_converter::{
    BreakLayout, DragMapping, FireworkLayout, FlickMapping, LaneSource, Options, SlideFlickLayout, StarLayout,
    Strategy, Target, TouchLayout,
};
use urg_wasm::Format;

use crate::model::{cycle, next};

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
                    Target::Lines => controls.extend([Touches, Stars, Fireworks, Breaks, Slides]),
                }
            }
        }
        controls
    }

    pub fn change(&mut self, key: Choice, count: usize, reverse: bool) {
        let o = &mut self.rules;
        match key {
            Choice::Destination => self.dest = next(Destination::ALL, self.dest, reverse),
            Choice::Difficulty if count > 1 => {
                let multiple = self.dest.multiple();
                let current = if multiple && self.all { count } else { self.index };
                let index = cycle(current, count + usize::from(multiple), reverse);
                self.all = index == count;
                if !self.all {
                    self.index = index;
                }
            }
            Choice::Field => self.field = next(&[None, Some(Target::Ring), Some(Target::Lines)], self.field, reverse),
            Choice::Encoding => {
                self.encoding = next(
                    &[Format::Rpe, Format::Pec, Format::Pbc, Format::Pgr],
                    self.encoding,
                    reverse,
                )
            }
            Choice::Policy => {
                let policies = [
                    Strategy::BestEffort,
                    Strategy::Strict,
                    Strategy::Gameplay,
                    Strategy::Presentation,
                ];
                *o = Options::from(next(&policies, o.strategy, reverse));
                self.width.clear();
            }
            Choice::Original => self.keep = !self.keep,
            Choice::Advanced => self.advanced = !self.advanced,
            Choice::Lanes => o.lanes = next(&[LaneSource::Screen, LaneSource::Line], o.lanes, reverse),
            Choice::Width => {
                let width = next(
                    &[
                        None,
                        Some(100.0),
                        Some(125.0),
                        Some(urg_converter::LANE_SPACING),
                        Some(150.0),
                        Some(175.0),
                        Some(200.0),
                    ],
                    self.width.parse().ok(),
                    reverse,
                );
                self.width = width.map(|value| value.to_string()).unwrap_or_default();
            }
            Choice::Drags => o.drags = next(&[DragMapping::Slide, DragMapping::Tap], o.drags, reverse),
            Choice::Flicks => {
                o.flicks = next(
                    &[
                        FlickMapping::BreakEx,
                        FlickMapping::Break,
                        FlickMapping::Ex,
                        FlickMapping::Tap,
                    ],
                    o.flicks,
                    reverse,
                )
            }
            Choice::Touches => {
                o.touches = next(
                    &[TouchLayout::Hover, TouchLayout::Converge, TouchLayout::Line],
                    o.touches,
                    reverse,
                )
            }
            Choice::Stars => o.stars = next(&[StarLayout::Plain, StarLayout::Spin], o.stars, reverse),
            Choice::Fireworks => {
                o.fireworks = next(&[FireworkLayout::None, FireworkLayout::Lines], o.fireworks, reverse)
            }
            Choice::Breaks => o.breaks = next(&[BreakLayout::Marker, BreakLayout::Flick], o.breaks, reverse),
            Choice::Slides => {
                o.slide_flicks = next(
                    &[SlideFlickLayout::None, SlideFlickLayout::Head, SlideFlickLayout::End],
                    o.slide_flicks,
                    reverse,
                )
            }
            _ => {}
        }
    }
}
