//! `urg judge`: judges a run of a chart from its inputs, or auto play, and reports the result (D326).

use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, ValueEnum};
use serde_json::{Value, json};
use urg_gameplay::replay::{Input, KeyInput, humanize, play};
use urg_gameplay::{falling, ring};
use urg_urc::Chart;

use crate::load::is_stdio;

/// How a run of `urg judge` is played and judged.
#[derive(Debug, Args)]
pub struct JudgeArgs {
    /// A JSON file of the run's inputs, as the web library's `inputs()` gives them and `--record` writes, or `-` for
    /// standard input. Auto play is judged when this is left out.
    #[arg(long, value_name = "FILE")]
    pub inputs: Option<PathBuf>,
    /// Move each press of auto play, and its release, by a random offset of this normal spread in song seconds, so
    /// it plays like a person.
    #[arg(long, value_name = "SECONDS")]
    pub spread: Option<f64>,
    /// The seed that picks the offsets of `--spread`.
    #[arg(long, default_value_t = 0)]
    pub seed: u64,
    /// Write the inputs that were judged to this JSON file, to edit them or judge them again under other rules.
    #[arg(long, value_name = "FILE")]
    pub record: Option<PathBuf>,
    /// The playback rate.
    #[arg(long, default_value_t = 1.0)]
    pub rate: f64,
    /// Widen or narrow every judgment window to this many times its size.
    #[arg(long, default_value_t = 1.0)]
    pub windows: f64,
    /// For a ring chart, how Taps, Holds and slide heads are played: on their own keys, or on any key.
    #[arg(long, value_enum, default_value_t = ButtonsArg::Keys)]
    pub buttons: ButtonsArg,
    /// For a ring chart, how Touches are played.
    #[arg(long, value_enum, default_value_t = TouchArg::Auto)]
    pub touch: TouchArg,
    /// For a ring chart, how slide paths are played.
    #[arg(long, value_enum, default_value_t = SlideArg::Auto)]
    pub slide: SlideArg,
    /// For a ring chart, the judge mode.
    #[arg(long, value_enum, default_value_t = ModeArg::Modern)]
    pub mode: ModeArg,
    /// For a ring chart, the strict judgment preset, which turns the grades it does not keep down.
    #[arg(long, value_enum, default_value_t = StrictnessArg::Normal)]
    pub strictness: StrictnessArg,
}

/// How a ring chart's buttons are played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ButtonsArg {
    /// Each note on the key of its button.
    Keys,
    /// Any key hits the earliest note.
    Any,
}

/// How a ring chart's Touches are played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TouchArg {
    /// Touches play themselves.
    Auto,
    /// Any key hits a Touch.
    Any,
    /// The key numbered like the touch area.
    Keys,
}

/// How a ring chart's slide paths are played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SlideArg {
    /// Slide paths play themselves.
    Auto,
    /// Any key held while the star moves.
    Hold,
    /// The keys of the areas the path passes, one after another.
    Keys,
}

/// A ring chart's judge mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ModeArg {
    /// MajdataPlay's modern judgment.
    Modern,
    /// The classic judgment.
    Classic,
}

/// A ring chart's strict judgment preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum StrictnessArg {
    /// Every grade is kept.
    Normal,
    /// MAJI.
    Maji,
    /// GACHI.
    Gachi,
    /// GORI.
    Gori,
}

/// What a judged run came to.
pub struct Outcome {
    /// The result as `urg judge --json` prints it.
    pub json: Value,
    /// The result as `urg judge` prints it.
    pub text: String,
}

impl JudgeArgs {
    /// Checks the options before the chart at `input` is read.
    ///
    /// # Errors
    ///
    /// Returns an error for options out of range or in conflict.
    pub fn check(&self, input: &Path) -> Result<()> {
        if !(self.rate.is_finite() && self.rate > 0.0) || !(self.windows.is_finite() && self.windows > 0.0) {
            bail!("--rate and --windows must be numbers above zero");
        }
        if self.spread.is_some_and(|spread| !(spread.is_finite() && spread > 0.0)) {
            bail!("--spread must be a number of seconds above zero");
        }
        if self.spread.is_some() && self.inputs.is_some() {
            bail!("--spread moves auto play; leave it out when --inputs gives the run");
        }
        if let Some(inputs) = &self.inputs
            && is_stdio(inputs)
            && is_stdio(input)
        {
            bail!("the chart and --inputs cannot both come from standard input");
        }
        if self.record.as_deref().is_some_and(is_stdio) {
            bail!("--record writes a file; standard output holds the result");
        }
        Ok(())
    }

    /// Judges a run of `chart`, and writes the inputs it judged to `--record`.
    ///
    /// # Errors
    ///
    /// Returns an error for inputs that cannot be read or that the judge refuses, and a record that cannot be
    /// written.
    pub fn judge(&self, chart: &Chart) -> Result<Outcome> {
        if chart.lines.is_some() {
            let limits = falling::Limits::PHIRA.scaled(self.windows);
            let mut judge = falling::KeyJudge::with_zones(chart, self.rate, limits, 1)?;
            let inputs = self.run(&mut judge, |judge| judge.auto_inputs())?;
            judge.finish();
            self.write_record(&inputs)?;
            Ok(lines_outcome(chart, &judge))
        } else if chart.ring.is_some() {
            let mut judge = ring::KeyJudge::with_rules(chart, self.rate, self.schemes(), self.rules())?;
            let inputs = self.run(&mut judge, |judge| judge.auto_inputs())?;
            judge.finish();
            self.write_record(&inputs)?;
            Ok(ring_outcome(chart, &judge))
        } else {
            bail!("chart `{}` has no judgment lines or ring notes to judge", chart.id)
        }
    }

    /// Plays the run's inputs, or auto play's, on `judge`, and gives back the inputs played.
    fn run<J: KeyInput>(&self, judge: &mut J, auto: impl Fn(&J) -> Vec<Input>) -> Result<Vec<Input>> {
        let inputs = match &self.inputs {
            Some(path) => read_inputs(path)?,
            None => {
                let inputs = auto(judge);
                match self.spread {
                    Some(spread) => humanize(&inputs, self.seed, spread),
                    None => inputs,
                }
            }
        };
        play(judge, &inputs).context("cannot judge the run")?;
        Ok(inputs)
    }

    fn write_record(&self, inputs: &[Input]) -> Result<()> {
        let Some(path) = &self.record else {
            return Ok(());
        };
        let text = serde_json::to_string_pretty(inputs)? + "\n";
        std::fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))
    }

    const fn schemes(&self) -> ring::Schemes {
        ring::Schemes {
            buttons: match self.buttons {
                ButtonsArg::Keys => ring::ButtonScheme::Keys,
                ButtonsArg::Any => ring::ButtonScheme::AnyKey,
            },
            touch: match self.touch {
                TouchArg::Auto => ring::TouchScheme::Auto,
                TouchArg::Any => ring::TouchScheme::AnyKey,
                TouchArg::Keys => ring::TouchScheme::Keys,
            },
            slide: match self.slide {
                SlideArg::Auto => ring::SlideScheme::Auto,
                SlideArg::Hold => ring::SlideScheme::HoldAnyKey,
                SlideArg::Keys => ring::SlideScheme::Keys,
            },
        }
    }

    const fn rules(&self) -> ring::Rules {
        ring::Rules {
            mode: match self.mode {
                ModeArg::Modern => ring::JudgeMode::Modern,
                ModeArg::Classic => ring::JudgeMode::Classic,
            },
            strictness: match self.strictness {
                StrictnessArg::Normal => ring::Strictness::Normal,
                StrictnessArg::Maji => ring::Strictness::Maji,
                StrictnessArg::Gachi => ring::Strictness::Gachi,
                StrictnessArg::Gori => ring::Strictness::Gori,
            },
            windows: self.windows,
            is_slide_skipping: true,
        }
    }
}

/// Reads a JSON array of inputs from `path`, or from standard input for `-`.
fn read_inputs(path: &Path) -> Result<Vec<Input>> {
    let text = if is_stdio(path) {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .context("cannot read the inputs")?;
        text
    } else {
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?
    };
    serde_json::from_str(&text).with_context(|| format!("cannot read the inputs in {}", path.display()))
}

fn lines_outcome(chart: &Chart, judge: &falling::KeyJudge) -> Outcome {
    let score = judge.score();
    let (early, late) = score.early_late();
    let count = |grade| score.count(grade);
    let status = match score.status() {
        falling::Status::AllPerfect => "All Perfect",
        falling::Status::FullCombo => "Full Combo",
        falling::Status::Broken => "no full combo",
    };
    let text = format!(
        concat!(
            "Chart {id}: {score} points, accuracy {accuracy:.2}%, {status}\n",
            "  Perfect {perfect}, Good {good}, Bad {bad}, Miss {miss} (early {early}, late {late}), ",
            "max combo {max_combo}\n"
        ),
        id = chart.id,
        score = score.score(),
        accuracy = score.accuracy() * 100.0,
        status = status,
        perfect = count(falling::Grade::Perfect),
        good = count(falling::Grade::Good),
        bad = count(falling::Grade::Bad),
        miss = count(falling::Grade::Miss),
        early = early,
        late = late,
        max_combo = score.max_combo(),
    );
    let judgments: Vec<Value> = judge
        .judgments()
        .iter()
        .map(|judgment| {
            json!({
                "id": judgment.id,
                "line": judgment.line,
                "grade": judgment.grade.name(),
                "at": judgment.at,
                "offset": judgment.offset,
            })
        })
        .collect();
    let json = json!({
        "chart": chart.id,
        "playfield": "lines",
        "score": {
            "score": score.score(),
            "accuracy": score.accuracy(),
            "max_combo": score.max_combo(),
            "perfect": count(falling::Grade::Perfect),
            "good": count(falling::Grade::Good),
            "bad": count(falling::Grade::Bad),
            "miss": count(falling::Grade::Miss),
            "early": early,
            "late": late,
            "status": score.status(),
        },
        "judgments": judgments,
    });
    Outcome { json, text }
}

fn ring_outcome(chart: &Chart, judge: &ring::KeyJudge) -> Outcome {
    let score = judge.score();
    let (fast, late) = score.fast_late();
    let combo = score.full_combo().name().map_or("no full combo".to_owned(), title);
    let groups = [
        ("Critical Perfect", ring::Group::CriticalPerfect),
        ("Perfect", ring::Group::Perfect),
        ("Great", ring::Group::Great),
        ("Good", ring::Group::Good),
        ("Miss", ring::Group::Miss),
    ]
    .map(|(name, group)| format!("{name} {}", score.count_group(group)))
    .join(", ");
    let text = format!(
        concat!(
            "Chart {id}: {achievement:.4}% {rank}, {combo}\n",
            "  DX score {dx} / {max_dx}, max combo {max_combo}\n",
            "  {groups} (fast {fast}, late {late})\n"
        ),
        id = chart.id,
        achievement = score.achievement(),
        rank = score.rank().name().replace("_plus", "+").to_uppercase(),
        combo = combo,
        dx = score.dx_score(),
        max_dx = score.max_dx_score(),
        max_combo = score.max_combo(),
        groups = groups,
        fast = fast,
        late = late,
    );
    let counts: serde_json::Map<String, Value> = ring::Grade::ALL
        .iter()
        .map(|&grade| (grade.name().to_owned(), json!(score.count(grade))))
        .collect();
    let judgments: Vec<Value> = judge
        .judgments()
        .iter()
        .map(|judgment| {
            let (part, path) = match judgment.part {
                ring::Part::Note => ("note", None),
                ring::Part::Head => ("head", None),
                ring::Part::Path(index) => ("path", Some(index)),
            };
            json!({
                "id": judgment.id,
                "part": part,
                "path": path,
                "grade": judgment.grade.name(),
                "at": judgment.at,
                "offset": judgment.offset,
            })
        })
        .collect();
    let json = json!({
        "chart": chart.id,
        "playfield": "ring",
        "score": {
            "achievement": score.achievement(),
            "classic_achievement": score.classic_achievement(),
            "dx_score": score.dx_score(),
            "max_dx_score": score.max_dx_score(),
            "max_combo": score.max_combo(),
            "rank": score.rank().name(),
            "full_combo": score.full_combo().name(),
            "counts": counts,
            "fast": fast,
            "late": late,
        },
        "judgments": judgments,
    });
    Outcome { json, text }
}

/// `all_perfect_plus` as `All Perfect+`.
fn title(name: &str) -> String {
    name.replace("_plus", "+")
        .split('_')
        .map(|word| {
            let mut letters = word.chars();
            letters
                .next()
                .map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        })
        .collect::<Vec<_>>()
        .join(" ")
}
