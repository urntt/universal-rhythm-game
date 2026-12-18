//! `urg judge`: judges a run of a chart from its inputs, or auto play, and reports the result (D326).

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, ValueEnum};
use serde_json::{Value, json};
use urg_gameplay::replay::{Input, KeyInput, humanize, play};
use urg_gameplay::{falling, ring};
use urg_renderer::Played;
use urg_renderer::lines::Hit;
use urg_urc::{Chart, ObjectId};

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

/// What a run had done to the notes by one moment, for drawing that moment of it (D327).
#[derive(Debug, Default)]
pub struct Moment {
    /// What had happened to each note played so far; the others are waiting.
    pub played: HashMap<ObjectId, Played>,
    /// The notes of a judgment-line chart hit Perfect or Good so far, for their hit effects.
    pub hits: Vec<Hit>,
    /// How far along each slide path of a ring chart the player had passed, by slide ID and track.
    pub passed: HashMap<(ObjectId, usize), f64>,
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

    /// Whether the options give a run to judge rather than leaving the notes to auto play: recorded inputs, or auto
    /// play moved by `--spread`.
    pub const fn is_run(&self) -> bool {
        self.inputs.is_some() || self.spread.is_some()
    }

    /// What the run had done to the notes of `chart` by each of `times`, which go up, judged on its judgment lines
    /// when `is_lines` and on its ring otherwise; the inputs judged are written to `--record`.
    ///
    /// # Errors
    ///
    /// The errors of [`JudgeArgs::judge`], and an error when the chart has no such playfield.
    pub fn moments(&self, chart: &Chart, times: &[f64], is_lines: bool) -> Result<Vec<Moment>> {
        let starts: HashMap<ObjectId, (f64, f64)> = urg_playback::NoteIndex::new(chart)
            .spans()
            .iter()
            .map(|span| (span.id, (span.start, span.end)))
            .collect();
        let mut moments = Vec::with_capacity(times.len());
        let inputs = if is_lines {
            if chart.lines.is_none() {
                bail!("chart `{}` has no judgment lines to judge", chart.id);
            }
            let limits = falling::Limits::PHIRA.scaled(self.windows);
            let mut judge = falling::KeyJudge::with_zones(chart, self.rate, limits, 1)?;
            let inputs = self.inputs_for(&judge, falling::KeyJudge::auto_inputs)?;
            let mut next = 0;
            for &at in times {
                step(&mut judge, &inputs, &mut next, at)?;
                moments.push(self.lines_moment(&judge, &starts));
            }
            inputs
        } else {
            if chart.ring.is_none() {
                bail!("chart `{}` has no ring notes to judge", chart.id);
            }
            let mut judge = ring::KeyJudge::with_rules(chart, self.rate, self.schemes(), self.rules())?;
            let inputs = self.inputs_for(&judge, ring::KeyJudge::auto_inputs)?;
            let mut next = 0;
            for &at in times {
                step(&mut judge, &inputs, &mut next, at)?;
                moments.push(ring_moment(&judge));
            }
            inputs
        };
        self.write_record(&inputs)?;
        Ok(moments)
    }

    fn lines_moment(&self, judge: &falling::KeyJudge, starts: &HashMap<ObjectId, (f64, f64)>) -> Moment {
        let mut moment = Moment::default();
        // A Hold's effects start at its press, which is its offset in real seconds from the note.
        let pressed = |id: ObjectId, offset: f64| starts.get(&id).map_or(0.0, |&(start, _)| start + offset * self.rate);
        for judgment in judge.judgments() {
            let is_missed = judgment.grade == falling::Grade::Miss;
            moment
                .played
                .insert(judgment.id, if is_missed { Played::Missed } else { Played::Hit });
            if matches!(judgment.grade, falling::Grade::Perfect | falling::Grade::Good) {
                let is_hold = starts.get(&judgment.id).is_some_and(|&(start, end)| end > start);
                let from = match judgment.offset {
                    Some(offset) if is_hold => pressed(judgment.id, offset),
                    _ => judgment.at,
                };
                moment.hits.push(Hit {
                    note: judgment.id,
                    is_perfect: judgment.grade == falling::Grade::Perfect,
                    from,
                    to: judgment.at,
                });
            }
        }
        for (id, is_perfect, offset) in judge.holding() {
            moment.played.insert(id, Played::Holding);
            moment.hits.push(Hit {
                note: id,
                is_perfect,
                from: pressed(id, offset),
                to: f64::INFINITY,
            });
        }
        moment
    }

    /// Gives the run's inputs, or auto play's on `judge`.
    fn inputs_for<J>(&self, judge: &J, auto: impl Fn(&J) -> Vec<Input>) -> Result<Vec<Input>> {
        Ok(match &self.inputs {
            Some(path) => read_inputs(path)?,
            None => {
                let inputs = auto(judge);
                match self.spread {
                    Some(spread) => humanize(&inputs, self.seed, spread),
                    None => inputs,
                }
            }
        })
    }

    /// Plays the run's inputs, or auto play's, on `judge`, and gives back the inputs played.
    fn run<J: KeyInput>(&self, judge: &mut J, auto: impl Fn(&J) -> Vec<Input>) -> Result<Vec<Input>> {
        let inputs = self.inputs_for(judge, auto)?;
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

/// Gives `judge` the inputs from `next` on up to song time `at`, and settles everything before it.
fn step<J: KeyInput>(judge: &mut J, inputs: &[Input], next: &mut usize, at: f64) -> Result<()> {
    while let Some(input) = inputs.get(*next)
        && input.at() <= at
    {
        judge
            .take(input)
            .with_context(|| format!("cannot judge input {} of the run", *next + 1))?;
        *next += 1;
    }
    judge.advance_to(at);
    Ok(())
}

fn ring_moment(judge: &ring::KeyJudge) -> Moment {
    let mut moment = Moment::default();
    for judgment in judge.judgments() {
        if matches!(judgment.part, ring::Part::Note | ring::Part::Head) {
            let is_missed = judgment.grade == ring::Grade::Miss;
            moment
                .played
                .insert(judgment.id, if is_missed { Played::Missed } else { Played::Hit });
        }
    }
    for id in judge.holding() {
        moment.played.insert(id, Played::Holding);
    }
    for path in judge.paths_passed() {
        moment.passed.insert((path.id, path.track), path.passed);
    }
    moment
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
