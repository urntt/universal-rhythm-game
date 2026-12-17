//! Note templates built from basic interactions (D206), as VISION's basic interactions and custom notes describe.
//!
//! A [`NoteTemplate`] is a new kind of note: the [`Step`]s the player does, each a basic [`Interaction`] at a beat
//! from the note's start, the constraints on them ([`Constraints`], [`Group`]s and triggers), and how its stages are
//! judged and scored as a `urg_gameplay::compound::Note`. A step that only gives the previous step a direction is
//! part of that step's stage, so a template of press, hold, follow and a flick to the right has four stages.
//!
//! [`NoteTemplate::check`] lists every problem at once, as the template panel shows them; a template with none can
//! be saved, shared and placed again without setting it up anew. Placing one in a chart and judging it with input
//! come later, with the editor and the player.
//!
//! ```
//! use urg_editor::notes::{Interaction, NoteTemplate, Step};
//!
//! let step = |at, interaction| Step { at, interaction, after: Vec::new() };
//! let mut template = NoteTemplate::new("Swipe out");
//! template.steps = vec![
//!     step(0.0, Interaction::Press),
//!     step(0.0, Interaction::Sustain { beats: 1.0 }),
//!     step(1.0, Interaction::Follow { beats: 2.0 }),
//!     step(3.0, Interaction::Flick),
//!     step(3.0, Interaction::Direction { angle: 0.0, tolerance: 45.0 }),
//! ];
//! template.scoring = urg_gameplay::compound::Note::new(template.stage_count());
//! assert_eq!(template.stage_count(), 4);
//! assert!(template.check().is_empty());
//! ```

use serde::{Deserialize, Serialize};
use urg_gameplay::compound;

/// The format version of saved note templates.
pub const FORMAT_VERSION: u32 = 1;

/// The most steps a template can have, as many as a compound note has stages.
pub const MAX_STEPS: usize = compound::MAX_STAGES;

/// The longest a template's name can be, in characters.
pub const MAX_NAME: usize = 64;

/// One basic interaction, as VISION's table lists them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Interaction {
    /// Start pressing at the step's beat.
    Press,
    /// Stop pressing at the step's beat.
    Release,
    /// Keep pressing for `beats`.
    Sustain {
        /// How long, in beats.
        beats: f64,
    },
    /// Touch the target at the step's beat; touching earlier and staying counts.
    Contact,
    /// Follow a moving target along its path for `beats`.
    Follow {
        /// How long, in beats.
        beats: f64,
    },
    /// Swipe quickly.
    Flick,
    /// Give the previous step, a flick or a follow, a direction.
    Direction {
        /// The direction in degrees, counterclockwise from the right.
        angle: f64,
        /// How far off the direction may be, in degrees, from more than 0 to 180.
        tolerance: f64,
    },
    /// Do the action `count` times within `beats`.
    Repeat {
        /// How many times, at least 2.
        count: u32,
        /// Within how long, in beats.
        beats: f64,
    },
    /// Keep away from the target for `beats`.
    Avoid {
        /// How long, in beats.
        beats: f64,
    },
    /// Move a knob, stick or other analog input from one value to another over `beats`.
    Analog {
        /// The value at the start, from -1 to 1.
        from: f64,
        /// The value at the end, from -1 to 1.
        to: f64,
        /// How long, in beats.
        beats: f64,
    },
    /// Move the device or the body as named, such as `shake`.
    Motion {
        /// The motion, as the input device names it.
        name: String,
    },
}

impl Interaction {
    /// How long the step lasts, in beats; 0 for one that happens at a moment.
    pub fn beats(&self) -> f64 {
        match self {
            Self::Sustain { beats }
            | Self::Follow { beats }
            | Self::Repeat { beats, .. }
            | Self::Avoid { beats }
            | Self::Analog { beats, .. } => *beats,
            _ => 0.0,
        }
    }

    /// Whether the step is judged as a stage of its own; a direction is part of the step before it.
    pub fn is_stage(&self) -> bool {
        !matches!(self, Self::Direction { .. })
    }
}

/// One step of a template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// When it happens, in beats from the note's start.
    pub at: f64,
    /// What the player does.
    #[serde(flatten)]
    pub interaction: Interaction,
    /// Earlier steps that must succeed before this one starts, by index.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<usize>,
}

/// Which fingers do the steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fingers {
    /// Any finger, and the player may change hands on the way.
    #[default]
    Any,
    /// One finger does every step.
    Same,
    /// Each step that overlaps another needs a finger of its own.
    Different,
}

/// Which hand does the steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hand {
    /// Either hand.
    #[default]
    Either,
    /// The left hand.
    Left,
    /// The right hand.
    Right,
}

/// Constraints on the whole note.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Constraints {
    /// Which fingers do the steps.
    pub fingers: Fingers,
    /// Which hand.
    pub hand: Hand,
    /// The input device the note is for, such as `touch` or `gamepad`, or any when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

/// How the steps of a group go together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combination {
    /// All at the same time.
    Together,
    /// One after another, in the order listed.
    InOrder,
    /// Any one of them is enough.
    AnyOne,
}

/// Steps that go together in a way of their own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// The steps, by index, at least two.
    pub steps: Vec<usize>,
    /// How they go together.
    pub combination: Combination,
}

/// A note kind of the charter's own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoteTemplate {
    /// The format version, [`FORMAT_VERSION`].
    #[serde(default = "format_version")]
    pub version: u32,
    /// The name, as the template list shows it.
    pub name: String,
    /// What the note is for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// What the player does, in order.
    pub steps: Vec<Step>,
    /// Groups of steps that go together.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    /// Constraints on the whole note.
    #[serde(default)]
    pub constraints: Constraints,
    /// How the stages are judged and scored, one stage for each step that is one.
    pub scoring: compound::Note,
}

fn format_version() -> u32 {
    FORMAT_VERSION
}

/// A problem with a template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Problem {
    /// The template is newer than this reads.
    #[error("note template version {version} is newer than this version reads")]
    Version {
        /// Its version.
        version: u32,
    },
    /// The name is empty or longer than [`MAX_NAME`].
    #[error("the note template has no name, or a name that is too long")]
    Name,
    /// No steps, or more than [`MAX_STEPS`].
    #[error("the note template has no steps, or too many")]
    StepCount,
    /// A step's beat or length is negative or not finite.
    #[error("step {step} has a beat or length that is negative or not finite")]
    Time {
        /// The step.
        step: usize,
    },
    /// A direction comes first, or after something other than a flick or a follow.
    #[error("step {step} gives a direction to nothing: it must follow a flick or a follow")]
    LoneDirection {
        /// The step.
        step: usize,
    },
    /// A direction's angle is not finite, or its tolerance is not above 0 and at most 180.
    #[error("step {step} has an angle that is not finite or a tolerance outside 0 to 180")]
    Angle {
        /// The step.
        step: usize,
    },
    /// A repeat asks for fewer than two actions, or an analog value is outside -1 to 1.
    #[error("step {step} repeats fewer than two times, or has an analog value outside -1 to 1")]
    Amount {
        /// The step.
        step: usize,
    },
    /// A motion has no name.
    #[error("step {step} is a motion with no name")]
    Motion {
        /// The step.
        step: usize,
    },
    /// A step waits for itself, a later step or one that does not exist.
    #[error("step {step} waits for itself, a later step or a step that does not exist")]
    Trigger {
        /// The step.
        step: usize,
    },
    /// A group has fewer than two steps, names one twice or one that does not exist.
    #[error("group {group} has fewer than two steps, or names a step twice or one that does not exist")]
    Group {
        /// The group.
        group: usize,
    },
    /// The scoring does not have one stage for each step that is one.
    #[error("the scoring has {got} stages, but the steps make {expected}")]
    Stages {
        /// The stages the steps make.
        expected: usize,
        /// The stages the scoring has.
        got: usize,
    },
    /// The scoring cannot be evaluated, such as weights that do not fit; the text says why.
    #[error("the scoring cannot be evaluated: {reason}")]
    Scoring {
        /// Why.
        reason: String,
    },
}

impl NoteTemplate {
    /// An empty template named `name`, to fill in.
    pub fn new(name: &str) -> Self {
        Self {
            version: FORMAT_VERSION,
            name: name.to_owned(),
            description: String::new(),
            steps: Vec::new(),
            groups: Vec::new(),
            constraints: Constraints::default(),
            scoring: compound::Note::new(0),
        }
    }

    /// How many stages the steps make: every step but the directions.
    pub fn stage_count(&self) -> usize {
        self.steps.iter().filter(|step| step.interaction.is_stage()).count()
    }

    /// The stage each step belongs to: its own, or for a direction the stage of the step before it.
    pub fn stage_of(&self, step: usize) -> Option<usize> {
        let mut stage = None;
        for (index, item) in self.steps.iter().enumerate().take(step + 1) {
            if item.interaction.is_stage() {
                stage = Some(stage.map_or(0, |stage| stage + 1));
            }
            if index == step {
                return stage;
            }
        }
        None
    }

    /// How long the note lasts, in beats: until its last step ends.
    pub fn beats(&self) -> f64 {
        self.steps
            .iter()
            .map(|step| step.at + step.interaction.beats())
            .fold(0.0, f64::max)
    }

    /// Every problem with the template, in the order of its fields; none for one that can be used.
    pub fn check(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        if self.version > FORMAT_VERSION {
            problems.push(Problem::Version { version: self.version });
        }
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME {
            problems.push(Problem::Name);
        }
        if self.steps.is_empty() || self.steps.len() > MAX_STEPS {
            problems.push(Problem::StepCount);
        }
        for (index, step) in self.steps.iter().enumerate() {
            check_step(&self.steps, index, step, &mut problems);
        }
        for (index, group) in self.groups.iter().enumerate() {
            let mut seen = std::collections::BTreeSet::new();
            let is_bad = group.steps.len() < 2
                || group
                    .steps
                    .iter()
                    .any(|&step| step >= self.steps.len() || !seen.insert(step));
            if is_bad {
                problems.push(Problem::Group { group: index });
            }
        }
        let expected = self.stage_count();
        if self.scoring.stages.len() != expected {
            problems.push(Problem::Stages {
                expected,
                got: self.scoring.stages.len(),
            });
        } else if expected > 0 {
            let perfect = vec![
                compound::Stage {
                    value: 1.0,
                    is_hit: true
                };
                expected
            ];
            if let Err(error) = compound::evaluate(&self.scoring, &perfect) {
                problems.push(Problem::Scoring {
                    reason: error.to_string(),
                });
            }
        }
        problems
    }
}

fn check_step(steps: &[Step], index: usize, step: &Step, problems: &mut Vec<Problem>) {
    let beats = step.interaction.beats();
    if !step.at.is_finite() || step.at < 0.0 || !beats.is_finite() || beats < 0.0 {
        problems.push(Problem::Time { step: index });
    }
    match &step.interaction {
        Interaction::Direction { angle, tolerance } => {
            let is_after_move = index > 0
                && matches!(
                    steps[index - 1].interaction,
                    Interaction::Flick | Interaction::Follow { .. }
                );
            if !is_after_move {
                problems.push(Problem::LoneDirection { step: index });
            }
            if !angle.is_finite() || !(*tolerance > 0.0 && *tolerance <= 180.0) {
                problems.push(Problem::Angle { step: index });
            }
        }
        Interaction::Repeat { count, .. } if *count < 2 => problems.push(Problem::Amount { step: index }),
        Interaction::Analog { from, to, .. } if !(-1.0..=1.0).contains(from) || !(-1.0..=1.0).contains(to) => {
            problems.push(Problem::Amount { step: index });
        }
        Interaction::Motion { name } if name.trim().is_empty() => problems.push(Problem::Motion { step: index }),
        _ => {}
    }
    if step.after.iter().any(|&earlier| earlier >= index) {
        problems.push(Problem::Trigger { step: index });
    }
}

#[cfg(test)]
mod tests;
