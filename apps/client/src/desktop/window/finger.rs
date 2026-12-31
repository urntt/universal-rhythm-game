//! Interpret one pointer in logical pixels. Hit targets may change during a background operation.

use winit::event::TouchPhase;

use crate::calibrate::Command as Calibrate;
use crate::model::{Action, Page};
use crate::ui::Hit;

const SLOP: f32 = 8.0;

#[derive(Clone, Copy)]
enum Motion {
    Pending,
    Sliding(Hit),
    Scrolling,
    Cancelled,
}

pub(super) enum Event {
    Activate(Action, Option<f64>),
    BlankTap,
    Scroll(f32),
    None,
}

pub(super) struct Finger {
    pub id: u64,
    pub page: Page,
    origin: [f32; 2],
    last: [f32; 2],
    target: Option<Hit>,
    motion: Motion,
}

impl Finger {
    pub fn start(id: u64, page: Page, origin: [f32; 2], target: Option<Hit>) -> Self {
        // Scrubbing the time axis gives instant feedback. On the settings page, wait until the gesture is
        // distinguishable from a vertical swipe before moving a slider.
        let motion = match target {
            Some(hit) if hit.action == Action::Seek => Motion::Sliding(hit),
            _ => Motion::Pending,
        };
        Self {
            id,
            page,
            origin,
            last: origin,
            target,
            motion,
        }
    }

    pub fn pending(&self) -> bool {
        matches!(self.motion, Motion::Pending)
    }

    pub fn seeking(&self) -> bool {
        matches!(self.motion, Motion::Sliding(hit) if hit.action == Action::Seek)
    }

    pub fn update(&mut self, phase: TouchPhase, pos: [f32; 2], over: Option<Hit>, scrollable: bool) -> Event {
        if phase == TouchPhase::Cancelled {
            return Event::None;
        }
        let dx = (pos[0] - self.origin[0]).abs();
        let dy = (pos[1] - self.origin[1]).abs();
        let mut previous = self.last;
        self.last = pos;
        if self.pending() && dx.hypot(dy) >= SLOP {
            previous = self.origin;
            self.motion = match self.target {
                _ if scrollable && dy >= dx => Motion::Scrolling,
                Some(hit) if dx > dy && hit.fraction(pos[0]).is_some() => Motion::Sliding(hit),
                _ => Motion::Cancelled,
            };
        }
        match self.motion {
            Motion::Scrolling if previous[1] != pos[1] => Event::Scroll(previous[1] - pos[1]),
            Motion::Sliding(hit) if phase == TouchPhase::Started || previous[0] != pos[0] => {
                Event::Activate(hit.action, hit.fraction(pos[0]))
            }
            // Match keyboard and mouse press timestamps. Waiting for release adds the finger's hold time.
            Motion::Pending
                if phase == TouchPhase::Started
                    && self
                        .target
                        .is_some_and(|hit| hit.action == Action::Calibrate(Calibrate::Tap)) =>
            {
                self.motion = Motion::Cancelled;
                Event::Activate(Action::Calibrate(Calibrate::Tap), None)
            }
            Motion::Pending if phase == TouchPhase::Ended => match (self.target, over) {
                (None, None) => Event::BlankTap,
                (Some(initial), Some(current)) if current.action == initial.action && initial.area.contains(pos) => {
                    Event::Activate(current.action, current.fraction(pos[0]))
                }
                _ => Event::None,
            },
            _ => Event::None,
        }
    }
}
