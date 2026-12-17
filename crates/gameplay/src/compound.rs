//! How the stages of a compound note make its result (D205), as VISION's judgment and scoring of compound notes
//! describes: a note made of steps such as press, hold, follow and flick, each judged on its own.
//!
//! Each stage's judge gives a [`Stage`]: how much of the stage's score it earned, from 0 to 1, and whether it was
//! hit. A [`Note`] sets how these combine ([`Method`]), which stages count for score and combo ([`StageRules`]),
//! whether a failed stage ends the note, and a bonus for hitting every stage perfectly. [`evaluate`] gives the
//! parts the score and combo count: one for each stage with [`Method::Independent`], one for the note otherwise.
//!
//! ```
//! use urg_gameplay::compound::{Method, Note, Stage, evaluate};
//!
//! // Press, hold and follow, then a flick that must be done.
//! let note = Note { method: Method::KeyNodes { keys: vec![3] }, ..Note::new(4) };
//! let hit = |value| Stage { value, is_hit: true };
//! let missed = Stage { value: 0.0, is_hit: false };
//! let result = evaluate(&note, &[hit(1.0), hit(0.8), hit(0.9), missed]).unwrap();
//! assert_eq!(result.parts.len(), 1);
//! assert!(!result.parts[0].is_hit, "the key flick was missed");
//!
//! // Scored stage by stage, the first three keep their score without the flick.
//! let note = Note { method: Method::Independent, ..Note::new(4) };
//! let result = evaluate(&note, &[hit(1.0), hit(0.8), hit(0.9), missed]).unwrap();
//! assert_eq!(result.parts.iter().filter(|part| part.is_hit).count(), 3);
//! ```

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The most stages a compound note can have.
pub const MAX_STAGES: usize = 64;

/// The most nested rules a custom method can have.
pub const MAX_DEPTH: usize = 16;

/// How one stage went.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    /// The share of the stage's score it earned, from 0 to 1, such as 1 for a perfect press.
    pub value: f64,
    /// Whether the stage was hit at all.
    pub is_hit: bool,
}

impl Stage {
    /// A stage that was not hit, or that a failure before it ended.
    pub const MISSED: Self = Self {
        value: 0.0,
        is_hit: false,
    };
}

/// What a stage counts toward.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageRules {
    /// The stage counts for score. A stage that does not still has to be hit when it is a key node.
    pub is_scored: bool,
    /// The stage counts for combo, when stages are scored on their own.
    pub is_combo: bool,
}

impl Default for StageRules {
    fn default() -> Self {
        Self {
            is_scored: true,
            is_combo: true,
        }
    }
}

/// How the stages make the note's result, as VISION's six methods.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Method {
    /// Each stage has its own result, score and combo.
    Independent,
    /// One result for the whole note once every stage is done: the mean of the stages.
    Whole,
    /// The worst stage is the note's result.
    Worst,
    /// The stages count by the charter's weights.
    Weighted {
        /// One weight for each stage, at least zero, not all zero among the scored stages.
        weights: Vec<f64>,
    },
    /// The note fails unless the key stages are hit; the other stages, with the keys, make the mean.
    KeyNodes {
        /// The stages that must be hit, by index.
        keys: Vec<usize>,
    },
    /// The charter's own combination.
    Custom {
        /// How the stages combine.
        rule: Rule,
    },
}

/// A combination of stages for [`Method::Custom`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Rule {
    /// The result of one stage.
    Stage {
        /// Its index.
        index: usize,
    },
    /// The worst of several.
    Worst {
        /// What to compare.
        of: Vec<Rule>,
    },
    /// The best of several, for a choice of actions where any one will do.
    Best {
        /// What to compare.
        of: Vec<Rule>,
    },
    /// The mean of several, by weight; equal weights when left out.
    Mean {
        /// What to average.
        of: Vec<Rule>,
        /// One weight for each, at least zero and not all zero.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weights: Option<Vec<f64>>,
    },
    /// A miss unless the stages listed are hit, and otherwise `then`.
    Require {
        /// The stages that must be hit.
        stages: Vec<usize>,
        /// The result when they are.
        then: Box<Rule>,
    },
}

/// What happens to the rest of a note after a stage is missed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AfterMiss {
    /// The later stages are still judged.
    #[default]
    Continue,
    /// The later stages are missed too.
    End,
}

/// The judging and scoring of one compound note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    /// How the stages combine.
    pub method: Method,
    /// What each stage counts toward, one for each stage.
    pub stages: Vec<StageRules>,
    /// What a missed stage does to the rest.
    #[serde(default)]
    pub after_miss: AfterMiss,
    /// Extra score, as a share of one note, for hitting every stage with a value of 1.
    #[serde(default)]
    pub bonus: f64,
}

impl Note {
    /// A note of `stages` stages judged as a whole, each counting for score and combo, with no bonus.
    pub fn new(stages: usize) -> Self {
        Self {
            method: Method::Whole,
            stages: vec![StageRules::default(); stages],
            after_miss: AfterMiss::Continue,
            bonus: 0.0,
        }
    }
}

/// One result that counts for score and combo.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// The stage it is for with [`Method::Independent`], or `None` for the whole note.
    pub stage: Option<usize>,
    /// The share of one note's score it earned, from 0 to 1.
    pub value: f64,
    /// Whether it was hit; a part that was not breaks the combo when it counts for combo.
    pub is_hit: bool,
    /// Whether it counts for combo.
    pub is_combo: bool,
}

/// What a compound note comes to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    /// The parts that count, in stage order.
    pub parts: Vec<Part>,
    /// The bonus earned, as a share of one note's score.
    pub bonus: f64,
}

/// A note or its stages that cannot be evaluated.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum CompoundError {
    /// The note has no stages, or more than [`MAX_STAGES`].
    #[error("a compound note needs 1 to {MAX_STAGES} stages, not {0}")]
    StageCount(usize),
    /// The results do not match the note's stages.
    #[error("the note has {expected} stages but {got} results were given")]
    Results {
        /// The stages of the note.
        expected: usize,
        /// The results given.
        got: usize,
    },
    /// A stage's value is not a number from 0 to 1.
    #[error("stage {0} has a value outside 0 to 1")]
    Value(usize),
    /// A rule names a stage the note does not have.
    #[error("there is no stage {0}")]
    NoStage(usize),
    /// Weights do not match, are negative or not finite, or are all zero.
    #[error("invalid weights")]
    Weights,
    /// A combination of nothing, or rules nested more than [`MAX_DEPTH`] deep.
    #[error("invalid custom rule")]
    Rule,
    /// The bonus is not a finite number of at least zero.
    #[error("invalid bonus")]
    Bonus,
}

/// What the stages `results` of `note` come to.
///
/// # Errors
///
/// Returns [`CompoundError`] when the note's settings do not fit its stages or the results are not from 0 to 1.
pub fn evaluate(note: &Note, results: &[Stage]) -> Result<Outcome, CompoundError> {
    let count = note.stages.len();
    if count == 0 || count > MAX_STAGES {
        return Err(CompoundError::StageCount(count));
    }
    if results.len() != count {
        return Err(CompoundError::Results {
            expected: count,
            got: results.len(),
        });
    }
    if !note.bonus.is_finite() || note.bonus < 0.0 {
        return Err(CompoundError::Bonus);
    }
    let mut stages = Vec::with_capacity(count);
    let mut is_ended = false;
    for (index, stage) in results.iter().enumerate() {
        if !(0.0..=1.0).contains(&stage.value) {
            return Err(CompoundError::Value(index));
        }
        let stage = if is_ended { Stage::MISSED } else { *stage };
        if !stage.is_hit && note.after_miss == AfterMiss::End {
            is_ended = true;
        }
        stages.push(stage);
    }
    let scored: Vec<usize> = (0..count).filter(|&index| note.stages[index].is_scored).collect();
    let parts = match &note.method {
        Method::Independent => scored
            .iter()
            .map(|&index| Part {
                stage: Some(index),
                value: if stages[index].is_hit { stages[index].value } else { 0.0 },
                is_hit: stages[index].is_hit,
                is_combo: note.stages[index].is_combo,
            })
            .collect(),
        method => {
            let rule = rule_of(method, &scored, count)?;
            let stage = combine(&rule, &stages, 0)?;
            vec![Part {
                stage: None,
                value: stage.value,
                is_hit: stage.is_hit,
                is_combo: note.stages.iter().any(|rules| rules.is_combo),
            }]
        }
    };
    let is_perfect = stages.iter().all(|stage| stage.is_hit && stage.value >= 1.0);
    Ok(Outcome {
        parts,
        bonus: if is_perfect { note.bonus } else { 0.0 },
    })
}

/// The rule a named method stands for, over the scored stages.
fn rule_of(method: &Method, scored: &[usize], count: usize) -> Result<Rule, CompoundError> {
    let each = || scored.iter().map(|&index| Rule::Stage { index }).collect::<Vec<_>>();
    Ok(match method {
        Method::Independent | Method::Whole => Rule::Mean {
            of: each(),
            weights: None,
        },
        Method::Worst => Rule::Worst { of: each() },
        Method::Weighted { weights } => {
            if weights.len() != count {
                return Err(CompoundError::Weights);
            }
            Rule::Mean {
                of: each(),
                weights: Some(scored.iter().map(|&index| weights[index]).collect()),
            }
        }
        Method::KeyNodes { keys } => Rule::Require {
            stages: keys.clone(),
            then: Box::new(Rule::Mean {
                of: each(),
                weights: None,
            }),
        },
        Method::Custom { rule } => rule.clone(),
    })
}

fn combine(rule: &Rule, stages: &[Stage], depth: usize) -> Result<Stage, CompoundError> {
    if depth > MAX_DEPTH {
        return Err(CompoundError::Rule);
    }
    let all = |of: &[Rule]| -> Result<Vec<Stage>, CompoundError> {
        if of.is_empty() {
            return Err(CompoundError::Rule);
        }
        of.iter().map(|rule| combine(rule, stages, depth + 1)).collect()
    };
    Ok(match rule {
        Rule::Stage { index } => {
            let stage = *stages.get(*index).ok_or(CompoundError::NoStage(*index))?;
            if stage.is_hit { stage } else { Stage::MISSED }
        }
        Rule::Worst { of } => {
            let results = all(of)?;
            if results.iter().all(|stage| stage.is_hit) {
                results
                    .into_iter()
                    .min_by(|a, b| a.value.total_cmp(&b.value))
                    .unwrap_or(Stage::MISSED)
            } else {
                Stage::MISSED
            }
        }
        Rule::Best { of } => all(of)?
            .into_iter()
            .filter(|stage| stage.is_hit)
            .max_by(|a, b| a.value.total_cmp(&b.value))
            .unwrap_or(Stage::MISSED),
        Rule::Mean { of, weights } => {
            let results = all(of)?;
            let weights = match weights {
                Some(weights) if weights.len() == results.len() => weights.clone(),
                Some(_) => return Err(CompoundError::Weights),
                None => vec![1.0; results.len()],
            };
            if weights.iter().any(|weight| !weight.is_finite() || *weight < 0.0) {
                return Err(CompoundError::Weights);
            }
            let total: f64 = weights.iter().sum();
            if total <= 0.0 {
                return Err(CompoundError::Weights);
            }
            let value = results
                .iter()
                .zip(&weights)
                .map(|(stage, weight)| stage.value * weight)
                .sum::<f64>()
                / total;
            Stage {
                value: value.clamp(0.0, 1.0),
                is_hit: results
                    .iter()
                    .zip(&weights)
                    .any(|(stage, weight)| stage.is_hit && *weight > 0.0),
            }
        }
        Rule::Require { stages: keys, then } => {
            let then = combine(then, stages, depth + 1)?;
            let mut is_done = true;
            for &index in keys {
                is_done &= stages.get(index).ok_or(CompoundError::NoStage(index))?.is_hit;
            }
            if is_done { then } else { Stage::MISSED }
        }
    })
}

#[cfg(test)]
mod tests;
