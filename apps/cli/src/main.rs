//! `urg`, the command-line chart tool of Universal Rhythm Game.
//!
//! It reads URC, Simai and RPE charts, checks them, converts between them and packs URC archives. Problems are
//! printed to standard error; `--json` prints machine-readable results to standard output. An input of `-` is read
//! from standard input, and an output of `-` is written to standard output.

mod batch;
mod config;
mod diff;
mod inspect;
mod judge;
mod load;
mod naming;
mod output;
mod song;
mod update;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use urg_converter::{Options, Report, Target};
use urg_core::{Diagnostic, Severity};
use urg_urc::{FormatError, package, source::SourcePolicy};

use crate::load::{Destination, Format, Loaded, describe_path, is_stdio, load, load_level, save};
use crate::naming::NameTemplate;

#[derive(Debug, Parser)]
#[command(
    name = "urg",
    version,
    about = "Inspect, validate, convert, pack and unpack rhythm game charts."
)]
struct Cli {
    /// Print results as JSON on standard output.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum StrategyArg {
    /// Stop at the first change that affects play.
    Strict,
    /// Convert what can be converted and report the rest.
    BestEffort,
    /// Like best-effort, with defaults that favor how the target plays.
    Gameplay,
    /// Like best-effort, with defaults that recreate how the source looks.
    Presentation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum PlayfieldArg {
    /// The ring of eight keys and touch areas (Simai).
    Ring,
    /// Judgment lines (RPE).
    Lines,
}

impl From<PlayfieldArg> for Target {
    fn from(value: PlayfieldArg) -> Self {
        match value {
            PlayfieldArg::Ring => Self::Ring,
            PlayfieldArg::Lines => Self::Lines,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum LanesArg {
    /// Where a note is on screen when it is judged.
    Screen,
    /// Where a note is along its own line, as if the line never moved.
    Line,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum DragsArg {
    /// Drags that trail one another become slides; a lone drag becomes an EX tap.
    Slide,
    /// Every drag becomes an EX tap.
    Tap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum FlicksArg {
    /// Break EX taps.
    BreakEx,
    /// Break taps.
    Break,
    /// EX taps.
    Ex,
    /// Plain taps.
    Tap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum TouchesArg {
    /// Above the lane of their area.
    Hover,
    /// Four pieces that close in on the touch's position.
    Converge,
    /// Plain notes on the line.
    Line,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum StarsArg {
    /// Plain taps.
    Plain,
    /// Taps that spin as they fall.
    Spin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum BreaksArg {
    /// A tap with a fake drag just above it.
    Marker,
    /// A flick.
    Flick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum SlideFlicksArg {
    /// No flick: a tap for the head and drags along the path.
    None,
    /// The head tap.
    Head,
    /// The last drag of each track.
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum FireworksArg {
    /// Nothing.
    None,
    /// Six rainbow lines that flash through the touch.
    Lines,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum MirrorArg {
    /// Swap left and right.
    LeftRight,
    /// Swap top and bottom; line notes fall from the other side of their line.
    UpDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum NotesArg {
    /// Every ring note, slide head and slide path becomes a break.
    AllBreak,
    /// Every ring note and slide head becomes an EX note.
    AllEx,
    /// Taps, holds and slide heads become touches in the A area of their key.
    AllTouch,
    /// Every slide loses its head and fades in.
    NoSlideHeads,
    /// Touches become taps and holds on the key of the same number; C touches stay.
    TouchToTap,
    /// Slides keep only their first path, and fans become straight lines.
    Simplify,
}

/// Mirrors, rotations and note changes made to the converted chart before it is written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Mods {
    mirror: Option<MirrorArg>,
    rotate: Option<i32>,
    random: Option<u64>,
    shuffle: Option<u64>,
    phrase_shuffle: Option<u64>,
    notes: Option<NotesArg>,
    random_types: Option<u64>,
    line_sway: Option<u64>,
    dynamic_speed: Option<u64>,
}

impl Mods {
    /// Applies the mods to every chart of `document`, mirror first, then the rotation, the random mirror or rotation,
    /// the S-Random shuffle, the phrase shuffle, the note change, the random note types, the line sway and the dynamic
    /// speed, and returns warnings for notes they left as they were or removed, for note changes when the output,
    /// written as `to`, keeps no ring notes, and for the line sway when it keeps no judgment lines.
    pub(crate) fn apply(self, document: &mut urg_urc::Document, to: Format) -> Result<Vec<Diagnostic>> {
        use urg_converter::transform::{
            DEFAULT_PHRASE_GAP, NoteChange, Transform, apply, change_notes, dynamic_speed, phrase_shuffle, random,
            random_types, shuffle, sway_lines,
        };
        let transforms = [
            self.mirror.map(|mirror| match mirror {
                MirrorArg::LeftRight => Transform::MirrorLeftRight,
                MirrorArg::UpDown => Transform::MirrorUpDown,
            }),
            self.rotate.map(|steps| Transform::Rotate { steps }),
        ];
        let change = self.notes.map(|notes| match notes {
            NotesArg::AllBreak => NoteChange::AllBreak,
            NotesArg::AllEx => NoteChange::AllEx,
            NotesArg::AllTouch => NoteChange::AllTouch,
            NotesArg::NoSlideHeads => NoteChange::NoSlideHeads,
            NotesArg::TouchToTap => NoteChange::TouchToTap,
            NotesArg::Simplify => NoteChange::Simplify,
        });
        let mut diagnostics = Vec::new();
        for chart in &mut document.charts {
            let mut raw_notes = 0;
            let picked = self.random.map(|seed| random(chart, seed)).unwrap_or_default();
            for transform in transforms.into_iter().flatten().chain(picked) {
                raw_notes = apply(chart, transform)
                    .with_context(|| format!("chart `{}`", chart.id))?
                    .raw_notes;
            }
            if let Some(seed) = self.shuffle {
                let applied = shuffle(chart, seed);
                raw_notes = raw_notes.max(applied.raw_notes);
                if applied.skipped > 0 {
                    diagnostics.push(Diagnostic::warning(
                        "cli.mods.unshuffled_notes",
                        format!(
                            "chart `{}`: {} notes found every key taken and stayed where they were",
                            chart.id, applied.skipped
                        ),
                    ));
                }
            }
            if let Some(seed) = self.phrase_shuffle {
                raw_notes = raw_notes.max(phrase_shuffle(chart, seed, DEFAULT_PHRASE_GAP).raw_notes);
            }
            if let Some(change) = change {
                if !to.writes_ring() || chart.ring.as_ref().is_none_or(|ring| ring.notes.is_empty()) {
                    diagnostics.push(Diagnostic::warning(
                        "cli.mods.no_ring_notes",
                        format!(
                            "chart `{}`: --notes only changes ring notes, and the output keeps none",
                            chart.id
                        ),
                    ));
                }
                let applied = change_notes(chart, change)?;
                raw_notes = applied.raw_notes;
                if !applied.removed.is_empty() {
                    diagnostics.push(Diagnostic::warning(
                        "cli.mods.removed_notes",
                        format!(
                            "chart `{}`: {} touches landed on keys already taken and were removed",
                            chart.id,
                            applied.removed.len()
                        ),
                    ));
                }
                if applied.skipped > 0 {
                    diagnostics.push(Diagnostic::warning(
                        "cli.mods.skipped_notes",
                        format!(
                            "chart `{}`: {} touches in the C area have no key and stayed touches",
                            chart.id, applied.skipped
                        ),
                    ));
                }
                if applied.tracks_removed > 0 {
                    diagnostics.push(Diagnostic::info(
                        "cli.mods.tracks_removed",
                        format!(
                            "chart `{}`: {} extra slide paths were removed to simplify the slides",
                            chart.id, applied.tracks_removed
                        ),
                    ));
                }
            }
            if let Some(seed) = self.random_types {
                raw_notes = raw_notes.max(random_types(chart, seed).raw_notes);
            }
            if let Some(seed) = self.line_sway {
                let writes_lines = to == Format::Urc || !to.writes_ring();
                if !writes_lines || chart.lines.as_ref().is_none_or(|lines| lines.lines.is_empty()) {
                    diagnostics.push(Diagnostic::warning(
                        "cli.mods.no_lines",
                        format!(
                            "chart `{}`: --line-sway only moves judgment lines, and the output keeps none",
                            chart.id
                        ),
                    ));
                }
                sway_lines(chart, seed);
            }
            if let Some(seed) = self.dynamic_speed {
                dynamic_speed(chart, seed);
            }
            if raw_notes > 0 {
                diagnostics.push(Diagnostic::warning(
                    "cli.mods.raw_notes",
                    format!(
                        "chart `{}`: {raw_notes} notes kept as source text were left as they were",
                        chart.id
                    ),
                ));
            }
        }
        Ok(diagnostics)
    }
}

/// How to convert, from flags, a config file and a preset.
#[derive(Debug, Clone, clap::Args)]
struct ConversionArgs {
    /// What to do with content the target cannot hold exactly. Default: best-effort.
    #[arg(long, value_enum)]
    strategy: Option<StrategyArg>,
    /// Lines to ring: which position of a note decides its key. Default: screen.
    #[arg(long, value_enum)]
    lanes: Option<LanesArg>,
    /// Lines to ring: the width of one lane in canvas units, instead of fitting the lanes to the chart.
    #[arg(long, value_parser = parse_lane_width)]
    lane_width: Option<f64>,
    /// Lines to ring: what drags become. Default: slide.
    #[arg(long, value_enum)]
    drags: Option<DragsArg>,
    /// Lines to ring: what flicks become. Default: break-ex.
    #[arg(long, value_enum)]
    flicks: Option<FlicksArg>,
    /// Ring to lines: where touch notes go. Default: converge with presentation, line with gameplay, else hover.
    #[arg(long, value_enum)]
    touches: Option<TouchesArg>,
    /// Ring to lines: how star-shaped taps look. Default: spin with presentation, else plain.
    #[arg(long, value_enum)]
    stars: Option<StarsArg>,
    /// Ring to lines: what touches with fireworks add. Default: lines with presentation, else none.
    #[arg(long, value_enum)]
    fireworks: Option<FireworksArg>,
    /// Ring to lines: what break taps and break slide heads become. Default: marker.
    #[arg(long, value_enum)]
    breaks: Option<BreaksArg>,
    /// Ring to lines: which part of each slide becomes a flick. Default: none.
    #[arg(long, value_enum)]
    slide_flicks: Option<SlideFlicksArg>,
    /// A TOML file with default settings in `[convert]` and named presets in `[presets.<name>]`.
    #[arg(long, env = "URG_CONFIG")]
    config: Option<PathBuf>,
    /// Use the settings of this preset from the config file. Flags given on the command line still win.
    #[arg(long)]
    preset: Option<String>,
    /// Mirror the converted chart.
    #[arg(long, value_enum)]
    mirror: Option<MirrorArg>,
    /// Turn the converted chart clockwise by this many eighths of a circle, one key on the ring; negative turns the
    /// other way. Line charts only turn by half circles (4).
    #[arg(long, allow_negative_numbers = true)]
    rotate: Option<i32>,
    /// Mirror or turn the converted chart in a way picked from this seed; the same seed picks the same way.
    #[arg(long, value_name = "SEED")]
    random: Option<u64>,
    /// Move each ring note of the converted chart on its own, as S-Random, in a way picked from this seed.
    #[arg(long, value_name = "SEED")]
    shuffle: Option<u64>,
    /// Turn each phrase of the converted chart its own way, picked from this seed, so every pattern stays as playable
    /// as before: a mirror or turn on a ring, a mirror or none on lines. A phrase ends at a rest of half a second or
    /// more with nothing held.
    #[arg(long, value_name = "SEED")]
    phrase_shuffle: Option<u64>,
    /// Change every ring note of the converted chart.
    #[arg(long, value_enum)]
    notes: Option<NotesArg>,
    /// Give each note of the converted chart a kind picked from this seed: a break or EX note or neither on the
    /// ring, a Tap, Drag or Flick on judgment lines. Holds keep their kind.
    #[arg(long, value_name = "SEED")]
    random_types: Option<u64>,
    /// Sway the judgment lines of the converted chart about together, picked from this seed: every bar they glide to
    /// a new place and angle near their own, and after the last note they glide back.
    #[arg(long, value_name = "SEED")]
    line_sway: Option<u64>,
    /// Change the note speed of the converted chart every bar of four beats by a factor between about 0.7 and 1.4
    /// picked from this seed, on top of the written speed changes; after the last note the written speed comes back.
    #[arg(long, value_name = "SEED")]
    dynamic_speed: Option<u64>,
}

impl ConversionArgs {
    /// Layers the flags over the preset and the config file.
    fn settings(&self, existing: Option<batch::Existing>, name: Option<NameTemplate>) -> Result<config::Settings> {
        let flags = config::Settings {
            strategy: self.strategy,
            lanes: self.lanes,
            lane_width: self.lane_width,
            drags: self.drags,
            flicks: self.flicks,
            touches: self.touches,
            stars: self.stars,
            fireworks: self.fireworks,
            breaks: self.breaks,
            slide_flicks: self.slide_flicks,
            existing,
            name,
            mirror: self.mirror,
            rotate: self.rotate,
            random: self.random,
            shuffle: self.shuffle,
            phrase_shuffle: self.phrase_shuffle,
            notes: self.notes,
            random_types: self.random_types,
            line_sway: self.line_sway,
            dynamic_speed: self.dynamic_speed,
        };
        config::settings(self.config.as_deref(), self.preset.as_deref(), flags)
    }
}

fn parse_lane_width(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(width) if width.is_finite() && width > 0.0 => Ok(width),
        _ => Err(format!("`{text}` is not a positive number")),
    }
}

#[derive(Debug, clap::Args)]
struct PackageArgs {
    /// Read the chart written for the target player, ignoring URG's saved source in .pez and .adx packages.
    #[arg(long)]
    as_written: bool,
}

impl PackageArgs {
    fn policy(&self) -> SourcePolicy {
        if self.as_written {
            SourcePolicy::AsWritten
        } else {
            SourcePolicy::Restore
        }
    }
}

#[derive(Debug, clap::Args)]
struct ReadArgs {
    /// The input format, when it cannot be detected.
    #[arg(long)]
    format: Option<Format>,
    /// The level folder to read from an AstroDX package that holds several, such as `Song`, or `.` for the top
    /// level. `urg info` lists them.
    #[arg(long)]
    level: Option<String>,
    #[command(flatten)]
    package: PackageArgs,
}

impl ReadArgs {
    fn load(&self, path: &Path) -> Result<Loaded> {
        load_level(path, self.format, self.level.as_deref(), self.package.policy())
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Show what a chart contains.
    Info {
        /// A chart file or folder, or `-` for standard input.
        input: PathBuf,
        #[command(flatten)]
        read: ReadArgs,
    },
    /// Print the credits of the chart data and each resource, with their licences, and list possible licensing
    /// problems for the use given. The problems are only hints and do not change the exit status.
    Credits {
        /// A chart file or folder, or `-` for standard input.
        input: PathBuf,
        #[command(flatten)]
        read: ReadArgs,
        /// Check for a use that earns money.
        #[arg(long)]
        commercial: bool,
        /// Check for passing the files on to others, as sharing a package does.
        #[arg(long)]
        redistribute: bool,
    },
    /// Measure what makes each chart hard: note density, chords, long notes, rhythm and tempo, with a difficulty
    /// radar, and list where a judgment line flashes too fast or one hand has to cross it too fast.
    Analyze {
        /// A chart file or folder, or `-` for standard input.
        input: PathBuf,
        #[command(flatten)]
        read: ReadArgs,
        /// Analyse only the chart with this ID.
        #[arg(long)]
        chart: Option<String>,
    },
    /// Check a chart and list every problem. Exits with status 1 when there are errors.
    Validate {
        /// A chart file or folder, or `-` for standard input.
        input: PathBuf,
        #[command(flatten)]
        read: ReadArgs,
        /// Also warn about each stretch of a ring chart that needs more than this many fingers at once: a tap,
        /// slide head or touch needs one at its time, and a hold or moving slide path from its start to its end.
        #[arg(long, value_name = "COUNT")]
        fingers: Option<usize>,
    },
    /// Draw what a chart shows at a moment of auto play as a plain SVG picture, with flat shapes instead of a skin:
    /// for a judgment-line chart, lines, notes and hit effects where Phira draws them; for a ring chart, notes, slide
    /// paths and stars where MajdataPlay draws them at its default speeds.
    Frame {
        /// A chart file or folder, or `-` for standard input.
        input: PathBuf,
        /// The moment of the song, in seconds.
        #[arg(long, allow_negative_numbers = true)]
        at: f64,
        /// Draw an animation from `--at` to this moment, in seconds, that plays in a browser and starts over.
        #[arg(long, allow_negative_numbers = true)]
        until: Option<f64>,
        /// How many frames each second an animation has.
        #[arg(long, default_value_t = 30.0)]
        fps: f64,
        /// The SVG file to write, or `-` for standard output.
        #[arg(short, long)]
        output: PathBuf,
        #[command(flatten)]
        read: ReadArgs,
        /// Draw the chart with this ID instead of the first one with judgment lines or ring notes.
        #[arg(long)]
        chart: Option<String>,
        /// The visual mods to draw with, as the web library takes them: a JSON array such as
        /// `[{"mod": "hidden"}, {"mod": "note_size", "scale": 1.5}]`. Only Hidden, Sudden, Fade Out, Fade In, the note
        /// size and hiding slide tracks or lines change the picture.
        #[arg(long, value_name = "JSON")]
        mods: Option<String>,
        /// The tap speed to draw a ring chart at, as MajdataPlay's setting.
        #[arg(long, default_value_t = 7.5, allow_negative_numbers = true)]
        tap_speed: f64,
        /// The touch speed to draw a ring chart at, as MajdataPlay's setting.
        #[arg(long, default_value_t = 7.5)]
        touch_speed: f64,
        /// The gameplay style to draw. A chart without it is converted first, as `urg convert` would with the same
        /// settings; the chart's own style is drawn when this is left out, judgment lines first.
        #[arg(long, value_enum)]
        playfield: Option<PlayfieldArg>,
        #[command(flatten)]
        conversion: ConversionArgs,
        /// Draw a run instead of auto play, judged as `urg judge` judges it: with `--inputs` or `--spread`, notes
        /// show as hit, missed or held as the run played them.
        #[command(flatten)]
        run: judge::JudgeArgs,
    },
    /// Judge a run of a chart, from its recorded inputs or from auto play, and print the score: Phira's full-screen
    /// key judgment for a judgment-line chart and MajdataPlay's key judgment for a ring chart. `--json` also lists
    /// each judgment, for comparing a run under other rules or after a change to the chart. With `--playfield` on a
    /// chart of the other style, the run is played on the converted chart and scored by the source notes as well.
    Judge {
        /// A chart file or folder, or `-` for standard input.
        input: PathBuf,
        #[command(flatten)]
        read: ReadArgs,
        /// Judge the chart with this ID instead of the first one with judgment lines or ring notes.
        #[arg(long)]
        chart: Option<String>,
        /// The gameplay style to play. A chart without it is converted first, as `urg convert` would with the same
        /// settings, and the run is also scored by the notes of the source; the chart's own style is played when
        /// this is left out, judgment lines first.
        #[arg(long, value_enum)]
        playfield: Option<PlayfieldArg>,
        /// Score a ring chart played on judgment lines in the mixed way: each Drag of a slide path counts in the
        /// combo on its own, the two ends of a path weighing this much and every other Drag 1.
        #[arg(long, value_name = "WEIGHT", value_parser = clap::value_parser!(u32).range(1..))]
        end_weight: Option<u32>,
        #[command(flatten)]
        conversion: ConversionArgs,
        #[command(flatten)]
        run: judge::JudgeArgs,
    },
    /// List what differs between two charts, ignoring object IDs. Exits with status 1 when they differ.
    Diff(diff::DiffArgs),
    /// Read a chart in any format and save it as URC.
    Import {
        /// A chart file or folder, or `-` for standard input.
        input: PathBuf,
        /// A `.urc` archive, a `.json` file, a folder, or `-` for `urc.json` text on standard output.
        #[arg(short, long)]
        output: PathBuf,
        #[command(flatten)]
        read: ReadArgs,
    },
    /// Write a URC document in another format, without changing its gameplay style.
    Export {
        /// A URC archive, folder or `urc.json` file, or `-` for standard input.
        input: PathBuf,
        #[command(flatten)]
        destination: Destination,
        /// The output file, a folder that also receives the resources, or `-` for standard output.
        #[arg(short, long)]
        output: PathBuf,
        /// The chart to write, for formats that hold one chart per file.
        #[arg(long)]
        chart: Option<String>,
    },
    /// Convert a chart to another format, changing its gameplay style when the target needs it.
    Convert {
        /// A chart file or folder, or `-` for standard input.
        input: PathBuf,
        #[command(flatten)]
        destination: Destination,
        /// The output file, a folder that also receives the resources, or `-` for standard output.
        #[arg(short, long)]
        output: PathBuf,
        #[command(flatten)]
        read: ReadArgs,
        /// The chart to write, for formats that hold one chart per file.
        #[arg(long)]
        chart: Option<String>,
        /// Also write the conversion report to this file: as a web page if the name ends in .html or .htm, and as
        /// JSON otherwise. Use a path distinct from the input, output and resources.
        #[arg(long)]
        report: Option<PathBuf>,
        /// The gameplay style to add. Simai and RPE outputs pick it themselves; for URC output the converted
        /// playfield is stored next to the original one.
        #[arg(long, value_enum)]
        playfield: Option<PlayfieldArg>,
        /// Store the original chart as URC data in a `.pez` or `.adx` output, so that reading the package back
        /// restores what the target format cannot hold, as long as no other tool has changed the package's chart.
        #[arg(long)]
        keep_source: bool,
        #[command(flatten)]
        conversion: ConversionArgs,
    },
    /// Pack a URC folder into a `.urc` archive.
    Pack {
        /// A folder with `urc.json`.
        input: PathBuf,
        /// The `.urc` file to write.
        #[arg(short, long)]
        output: PathBuf,
        /// Keep the resource with this ID out of the archive, so it is opened from next to the package; repeatable.
        #[arg(long = "reference", value_name = "ID")]
        references: Vec<String>,
        /// Carry the resource with this ID even when `--keep-out` would leave it out; repeatable.
        #[arg(long = "embed", value_name = "ID")]
        embeds: Vec<String>,
        /// Keep resources that may not be passed on as their rights stand out of the archive.
        #[arg(long)]
        keep_out: bool,
    },
    /// Unpack a `.urc` archive into a folder.
    Unpack {
        /// The `.urc` file.
        input: PathBuf,
        /// A folder that does not exist yet or is empty.
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Make a stress-test chart to measure how a device copes: notes at an even rate, in chords, with holds and
    /// moving judgment lines as asked. The same settings give the same chart everywhere. It has no music.
    Stress {
        /// A `.urc` archive, a `.json` file, a folder, or `-` for `urc.json` text on standard output.
        #[arg(short, long)]
        output: PathBuf,
        /// The playfield.
        #[arg(long, value_enum, default_value = "ring")]
        playfield: PlayfieldArg,
        /// The length in seconds.
        #[arg(long, default_value_t = 60)]
        seconds: u32,
        /// The tempo the notes are placed on.
        #[arg(long, default_value_t = 120)]
        bpm: u32,
        /// Notes each second, counting each note of a chord.
        #[arg(long, default_value_t = 10)]
        notes_per_second: u32,
        /// Notes on each moment, from 1; at most 8 on the ring.
        #[arg(long, default_value_t = 1)]
        chord: u32,
        /// The share of notes that are holds, from 0 to 1.
        #[arg(long, default_value_t = 0.0)]
        holds: f64,
        /// Judgment lines in a line chart.
        #[arg(long, default_value_t = 1)]
        lines: u32,
        /// Moves, turns and opacity changes each line makes each beat. 0 keeps them still.
        #[arg(long, default_value_t = 0)]
        moves_per_beat: u32,
        /// The seed for keys, positions and movements.
        #[arg(long, default_value_t = 0)]
        seed: u64,
    },
    /// Validate, convert, pack or unpack every chart found in files and folders.
    Batch {
        #[command(subcommand)]
        command: BatchCommand,
    },
    /// Print a shell completion script, for example
    /// `urg completions bash > ~/.local/share/bash-completion/completions/urg`.
    Completions {
        /// The shell to write the script for.
        shell: clap_complete::Shell,
    },
    /// Read a `.urs` resource pack, a `.urp` plugin package or plugin folder, or a `.urt` template package without
    /// unpacking or running it, and list what is wrong with it. Exits with status 1 when anything is.
    Inspect {
        /// The package file or plugin folder.
        input: PathBuf,
    },
    /// Ask GitHub Releases whether a newer urg has been published. This is the only command that goes online.
    CheckUpdate {
        /// Stable excludes GitHub prereleases and pre-release versions. Preview builds include both by default.
        #[arg(long, value_enum)]
        channel: Option<update::Channel>,
    },
}

#[derive(Debug, Subcommand)]
#[expect(
    clippy::large_enum_variant,
    reason = "the command is parsed once at start-up, so its size does not matter"
)]
enum BatchCommand {
    /// Check every chart. Exits with status 1 when any chart has errors.
    Validate {
        /// Chart files, chart folders, or folders to search recursively.
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        #[command(flatten)]
        package: PackageArgs,
        /// Stop at the first chart that fails.
        #[arg(long)]
        fail_fast: bool,
        /// Also warn about each stretch of a ring chart that needs more than this many fingers at once, as
        /// `urg validate --fingers` does.
        #[arg(long, value_name = "COUNT")]
        fingers: Option<usize>,
    },
    /// Convert every chart into one output folder, mirroring where each chart was found.
    Convert {
        /// Chart files, chart folders, or folders to search recursively.
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        #[command(flatten)]
        package: PackageArgs,
        #[command(flatten)]
        destination: Destination,
        /// The folder that receives the converted charts.
        #[arg(short, long)]
        output: PathBuf,
        /// The gameplay style to add, for URC output.
        #[arg(long, value_enum)]
        playfield: Option<PlayfieldArg>,
        /// Store each original chart as URC data in its `.pez` or `.adx` output, as `urg convert --keep-source` does.
        #[arg(long)]
        keep_source: bool,
        #[command(flatten)]
        conversion: ConversionArgs,
        /// What to do when an output already exists. Default: error.
        #[arg(long, value_enum)]
        existing: Option<batch::Existing>,
        /// How to name each output under the output folder, with `/` between folders: `{path}` (the default,
        /// where the chart was found), `{dir}`, `{stem}`, `{title}`, `{artist}` and `{to}`. For example
        /// `{artist}/{title}`.
        #[arg(long, value_name = "TEMPLATE")]
        name: Option<NameTemplate>,
        /// Read, convert and check every chart without writing anything.
        #[arg(long)]
        dry_run: bool,
        /// Write a conversion report next to each output, as `<name>.report.json` or `<name>.report.html`. URC
        /// output gets one only with `--playfield`. The existing-file policy applies to the pair.
        #[arg(long, value_enum)]
        reports: Option<batch::ReportKind>,
        /// Stop at the first chart that fails.
        #[arg(long)]
        fail_fast: bool,
    },
    /// Pack every URC folder into a `.urc` archive in one output folder, mirroring where each was found.
    Pack {
        /// URC folders, or folders to search recursively for them.
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// The folder that receives the archives.
        #[arg(short, long)]
        output: PathBuf,
        /// What to do when an output already exists.
        #[arg(long, value_enum, default_value = "error")]
        existing: batch::Existing,
        /// Read every folder and check its resources without writing anything.
        #[arg(long)]
        dry_run: bool,
        /// Stop at the first folder that fails.
        #[arg(long)]
        fail_fast: bool,
    },
    /// Unpack every `.urc` archive into a folder of its own in one output folder, mirroring where each was found.
    Unpack {
        /// `.urc` files, or folders to search recursively for them.
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// The folder that receives the unpacked folders.
        #[arg(short, long)]
        output: PathBuf,
        /// What to do when an output already exists. Overwriting keeps files the archive does not hold.
        #[arg(long, value_enum, default_value = "error")]
        existing: batch::Existing,
        /// Check every archive without writing anything.
        #[arg(long)]
        dry_run: bool,
        /// Stop at the first archive that fails.
        #[arg(long)]
        fail_fast: bool,
    },
}

#[derive(Serialize)]
struct Outcome<'a> {
    ok: bool,
    diagnostics: &'a [Diagnostic],
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<&'a Report>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<String>,
}

fn print_diagnostics(diagnostics: &[Diagnostic]) {
    for diagnostic in diagnostics {
        eprintln!("{diagnostic}");
    }
}

fn finish(cli: &Cli, diagnostics: &[Diagnostic], report: Option<&Report>, output: Option<String>) -> Result<ExitCode> {
    let ok = !urg_core::diagnostics::has_errors(diagnostics);
    if cli.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&Outcome {
                ok,
                diagnostics,
                report,
                output: output.clone()
            })?
        );
    } else {
        print_diagnostics(diagnostics);
        if let Some(report) = report {
            print_report(report);
        }
        if let Some(output) = output.filter(|output| output != "-") {
            eprintln!("Wrote {output}");
        }
    }
    Ok(if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn print_report(report: &Report) {
    for entry in &report.entries {
        let produced = if entry.produced.is_empty() {
            String::new()
        } else {
            let ids: Vec<String> = entry.produced.iter().map(ToString::to_string).collect();
            format!(" -> {}", ids.join(" "))
        };
        eprintln!("{}{produced}", entry.diagnostic);
    }
    let summary = &report.summary;
    if summary.source_objects == 0 && summary.target_objects == 0 {
        return;
    }
    eprintln!(
        "Converted {} object(s) into {}: {} exact, {} approximated, {} lost, {} cosmetic change(s).",
        summary.source_objects,
        summary.target_objects,
        summary.exact,
        summary.approximated,
        summary.lost,
        summary.cosmetic
    );
}

/// The converted chart stays in `Loaded`, next to its files. Keep the original only for a request
/// to embed it in an archive, before the conversion and any chart mods.
struct Adapted {
    original: Option<urg_urc::Document>,
    report: Option<(Target, Report)>,
}

/// Which charts a conversion writes, so the report and a strict stop match the output.
#[derive(Clone, Copy)]
enum WrittenCharts {
    /// Every difficulty the target format can hold.
    All,
    /// The chart `--chart` names, or the first chart the format would write.
    One,
}

/// The first chart that already has `target`, or that can gain it from the other playfield.
fn default_converted_chart(document: &urg_urc::Document, target: Target) -> Option<String> {
    document
        .charts
        .iter()
        .find(|chart| match target {
            Target::Lines => chart.lines.is_some() || chart.ring.is_some(),
            Target::Ring => chart.ring.is_some() || chart.lines.is_some(),
        })
        .map(|chart| chart.id.clone())
}

/// Converts the gameplay style for the target format and locates the report entries in the source file.
fn adapt(
    loaded: &mut Loaded,
    to: Format,
    playfield: Option<PlayfieldArg>,
    options: &Options,
    keep_source: bool,
    chart: Option<&str>,
    written: WrittenCharts,
) -> Result<Adapted> {
    let target = match (to, playfield) {
        (Format::Simai | Format::Ma2 | Format::Adx, None | Some(PlayfieldArg::Ring)) => Target::Ring,
        (Format::Rpe | Format::Pec | Format::Pgr | Format::Pbc | Format::Pez, None | Some(PlayfieldArg::Lines)) => {
            Target::Lines
        }
        (Format::Urc, Some(playfield)) => playfield.into(),
        (Format::Urc, None) => {
            return Ok(Adapted {
                original: None,
                report: None,
            });
        }
        (_, Some(playfield)) => bail!("{} charts cannot hold the {playfield:?} playfield", to.name()),
    };
    let selected = if to == Format::Urc {
        None
    } else if let Some(id) = chart {
        if loaded.document.chart(id).is_none() {
            bail!("no chart has the ID `{id}`");
        }
        Some(vec![id.to_owned()])
    } else if matches!(written, WrittenCharts::All) {
        None
    } else {
        default_converted_chart(&loaded.document, target).map(|id| vec![id])
    };
    let original = (keep_source && matches!(to, Format::Pez | Format::Adx)).then(|| loaded.document.clone());
    let mut report =
        urg_converter::convert_selected_in_place(&mut loaded.document, target, options, selected.as_deref()).map_err(
            |error| {
                let mut error_report = Report::default();
                if let urg_converter::ConversionError::NotExact(entry) = &error {
                    error_report.entries.push((**entry).clone());
                    error_report.locate(&loaded.source_map);
                    if let Some(entry) = error_report.entries.first() {
                        return anyhow::anyhow!("strict conversion stopped: {}", entry.diagnostic);
                    }
                }
                anyhow::Error::new(error)
            },
        )?;
    report.locate(&loaded.source_map);
    Ok(Adapted {
        original,
        report: Some((target, report)),
    })
}

/// Charts a single `urg convert` writes. Batch conversion writes every matching difficulty except for PEZ.
pub(crate) fn convert_written_charts(to: Format, batch: bool) -> WrittenCharts {
    if (batch && to != Format::Pez) || matches!(to, Format::Urc | Format::Simai | Format::Adx) {
        WrittenCharts::All
    } else {
        WrittenCharts::One
    }
}

/// Writes a conversion report as a web page when the file name ends in `.html` or `.htm`, and as JSON otherwise.
pub(crate) fn write_report(
    pending: output::PendingFile<'_>,
    input: &Path,
    target: Target,
    report: &Report,
    diagnostics: &[Diagnostic],
) -> Result<()> {
    let path = pending.path;
    let file = urg_converter::FileReport::new(report, diagnostics);
    let is_html = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm"));
    let bytes = if is_html {
        let source = match input.file_name() {
            _ if is_stdio(input) => describe_path(input),
            Some(name) => name.to_string_lossy().into_owned(),
            None => input.display().to_string(),
        };
        let page = urg_converter::html::ReportPage {
            source: &source,
            target,
        };
        urg_converter::html::render_file(&file, &page).into_bytes()
    } else {
        serde_json::to_vec_pretty(&file)?
    };
    pending.publish(&bytes)
}

/// Refuses `--json` when the chart itself goes to standard output, since both would be mixed there.
fn check_output(cli: &Cli, output: &Path) -> Result<()> {
    if cli.json && is_stdio(output) {
        bail!("--json and `-o -` both write to standard output; write the chart to a file instead");
    }
    Ok(())
}

/// A warning for each stretch of a ring chart in `document` that needs more than `limit` fingers at once, placed at
/// the stretch's first note.
fn crowded_fingers(document: &urg_urc::Document, limit: usize) -> Vec<Diagnostic> {
    let mut warnings = Vec::new();
    for chart in &document.charts {
        for crowd in urg_playback::AutoFingers::new(chart).crowded(limit) {
            let mut warning = Diagnostic::warning(
                "cli.fingers.crowded",
                if crowd.start == crowd.end {
                    format!(
                        "chart `{}` needs {} fingers at once at {:.3} s",
                        chart.id, crowd.fingers, crowd.start
                    )
                } else {
                    format!(
                        "chart `{}` needs {} fingers at once from {:.3} s to {:.3} s",
                        chart.id, crowd.fingers, crowd.start, crowd.end
                    )
                },
            );
            warning.location = crowd.notes.first().map(|note| urg_core::Location::Object {
                chart: chart.id.clone(),
                object: note.0,
            });
            warnings.push(warning);
        }
    }
    warnings
}

fn run(cli: &Cli) -> Result<ExitCode> {
    match &cli.command {
        Command::Info { input, read } => {
            let loaded = read.load(input)?;
            let mut info = urg_urc::summary::document_info(&loaded.document, loaded.format.name());
            info.package_levels.clone_from(&loaded.levels);
            info.package_level.clone_from(&loaded.level);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&info)?);
            } else {
                print!("{}", urg_urc::summary::render(&info));
                print_diagnostics(&loaded.diagnostics);
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Credits {
            input,
            read,
            commercial,
            redistribute,
        } => {
            let loaded = read.load(input)?;
            let use_ = urg_urc::rights::Use {
                commercial: *commercial,
                redistribute: *redistribute,
            };
            let concerns = urg_urc::rights::check(&loaded.document, use_);
            if cli.json {
                let report = serde_json::json!({
                    "credits": urg_urc::rights::credits(&loaded.document),
                    "concerns": concerns,
                    "not_distributable": urg_urc::rights::not_distributable(&loaded.document),
                });
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{}", urg_urc::rights::credits_text(&loaded.document));
                for concern in &concerns {
                    println!("note: {}", describe_concern(concern));
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Analyze { input, read, chart } => {
            let loaded = read.load(input)?;
            let charts: Vec<_> = loaded
                .document
                .charts
                .iter()
                .filter(|candidate| chart.as_ref().is_none_or(|id| &candidate.id == id))
                .map(urg_analyzer::ChartAnalysis::of)
                .collect();
            if let Some(id) = chart
                && charts.is_empty()
            {
                anyhow::bail!("no chart has the ID `{id}`");
            }
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&charts)?);
            } else {
                for analysis in &charts {
                    print!("{}", urg_analyzer::render(analysis));
                }
                print_diagnostics(&loaded.diagnostics);
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Validate { input, read, fingers } => {
            let loaded = read.load(input)?;
            let mut diagnostics = loaded.diagnostics.clone();
            let mut checks = urg_urc::validate(&loaded.document);
            if let Some(limit) = fingers {
                checks.extend(crowded_fingers(&loaded.document, *limit));
            }
            loaded.source_map.locate(&mut checks);
            diagnostics.extend(checks);
            if !cli.json && diagnostics.is_empty() {
                eprintln!("No problems found.");
            }
            finish(cli, &diagnostics, None, None)
        }
        Command::Frame {
            input,
            at,
            until,
            fps,
            output,
            read,
            chart,
            mods,
            tap_speed,
            touch_speed,
            playfield,
            conversion,
            run,
        } => {
            check_output(cli, output)?;
            run.check(input)?;
            if !at.is_finite() {
                bail!("--at must be a number of seconds");
            }
            if !(tap_speed.is_finite() && touch_speed.is_finite() && *touch_speed > 0.0) {
                bail!("--tap-speed must be a number and --touch-speed a number above zero");
            }
            let visuals = frame_visuals(mods.as_deref())?;
            let times = frame_times(*at, *until, *fps)?;
            let mut loaded = read.load(input)?;
            run.check_outputs(&loaded, Some(output))?;
            let settings = conversion.settings(None, None)?;
            let mut diagnostics = std::mem::take(&mut loaded.diagnostics);
            let report = if let Some(playfield) = playfield {
                let target = Target::from(*playfield);
                let selected = chart
                    .clone()
                    .or_else(|| default_converted_chart(&loaded.document, target))
                    .map(|id| vec![id]);
                let mut report = urg_converter::convert_selected_in_place(
                    &mut loaded.document,
                    target,
                    &settings.options(),
                    selected.as_deref(),
                )
                .context("cannot convert the chart to draw it")?;
                report.locate(&loaded.source_map);
                Some(report)
            } else {
                None
            };
            diagnostics.extend(settings.mods().apply(&mut loaded.document, Format::Urc)?);
            let document = &loaded.document;
            let has_playfield = |candidate: &urg_urc::Chart| match playfield {
                Some(PlayfieldArg::Lines) => candidate.lines.is_some(),
                Some(PlayfieldArg::Ring) => candidate.ring.is_some(),
                None => candidate.lines.is_some() || candidate.ring.is_some(),
            };
            let picked = match chart {
                Some(id) => document
                    .charts
                    .iter()
                    .find(|candidate| &candidate.id == id)
                    .ok_or_else(|| anyhow::anyhow!("no chart has the ID `{id}`"))?,
                None => document
                    .charts
                    .iter()
                    .find(|candidate| has_playfield(candidate))
                    .ok_or_else(|| anyhow::anyhow!("no chart has judgment lines or ring notes to draw"))?,
            };
            let lines = match playfield {
                Some(PlayfieldArg::Ring) => None,
                _ => urg_renderer::lines::LineScene::new(picked),
            };
            let svg = if let Some(scene) = lines {
                let scene = scene
                    .with_alpha_codes(urg_format_pbc::has_alpha_codes(picked))
                    .with_partial_hold_cover(urg_format_pez::has_partial_hold_cover(document, picked))
                    .with_line_length(urg_format_pez::line_length(document, picked))
                    .with_uniform_note_scale(urg_format_pez::has_uniform_note_scale(document))
                    .with_visuals(visuals);
                let (width, height) = scene.canvas_size();
                let textures = urg_renderer::svg::line_textures(picked, |path| load::resource_bytes(&loaded, path));
                let moments = run.is_run().then(|| run.moments(picked, &times, true)).transpose()?;
                let frames: Vec<_> = times
                    .iter()
                    .enumerate()
                    .map(|(index, &time)| match &moments {
                        Some(moments) => {
                            let moment = &moments[index];
                            (
                                scene.frame(time, |id| moment.played.get(&id).copied().unwrap_or_default()),
                                scene.effects(time, run.rate, &moment.hits),
                            )
                        }
                        None => (scene.auto_frame(time), scene.auto_effects(time, 1.0)),
                    })
                    .collect();
                match frames.as_slice() {
                    [(frame, effects)] => urg_renderer::svg::lines_svg(frame, effects, width, height, &textures),
                    _ => urg_renderer::svg::lines_animation(&frames, width, height, *fps, &textures),
                }
            } else if let Some(scene) = (*playfield != Some(PlayfieldArg::Lines))
                .then(|| {
                    urg_renderer::ring::RingScene::new(
                        picked,
                        urg_renderer::ring::RingSettings {
                            tap_speed: *tap_speed,
                            touch_speed: *touch_speed,
                            ..urg_renderer::ring::RingSettings::default()
                        },
                    )
                })
                .flatten()
            {
                let scene = scene.with_visuals(visuals);
                let moments = run.is_run().then(|| run.moments(picked, &times, false)).transpose()?;
                let frames: Vec<_> = times
                    .iter()
                    .enumerate()
                    .map(|(index, &time)| match &moments {
                        Some(moments) => {
                            let moment = &moments[index];
                            scene.judged_frame(
                                time,
                                |id| moment.played.get(&id).copied().unwrap_or_default(),
                                |id, track| moment.passed.get(&(id, track)).copied(),
                            )
                        }
                        None => scene.auto_frame(time),
                    })
                    .collect();
                match frames.as_slice() {
                    [frame] => urg_renderer::svg::ring_svg(&scene, frame, RING_PICTURE_SIZE),
                    _ => urg_renderer::svg::ring_animation(&scene, &frames, RING_PICTURE_SIZE, *fps),
                }
            } else {
                bail!("chart `{}` has nothing to draw on that playfield", picked.id);
            };
            if is_stdio(output) {
                print!("{svg}");
            } else {
                output::FileTarget::new(output)?.stage(true)?.publish(svg.as_bytes())?;
            }
            finish(cli, &diagnostics, report.as_ref(), Some(output.display().to_string()))
        }
        Command::Judge {
            input,
            read,
            chart,
            playfield,
            end_weight,
            conversion,
            run,
        } => {
            run.check(input)?;
            if end_weight.is_some() && *playfield != Some(PlayfieldArg::Lines) {
                bail!("--end-weight scores a ring chart played on judgment lines; it needs --playfield lines");
            }
            let loaded = read.load(input)?;
            run.check_outputs(&loaded, None)?;
            let settings = conversion.settings(None, None)?;
            let mut diagnostics = loaded.diagnostics.clone();
            let (mut document, report) = match playfield {
                Some(playfield) => {
                    let target = Target::from(*playfield);
                    let selected = chart
                        .clone()
                        .or_else(|| default_converted_chart(&loaded.document, target))
                        .map(|id| vec![id]);
                    let mut document = loaded.document.clone();
                    let mut report = urg_converter::convert_selected_in_place(
                        &mut document,
                        target,
                        &settings.options(),
                        selected.as_deref(),
                    )
                    .context("cannot convert the chart to judge it")?;
                    report.locate(&loaded.source_map);
                    (document, Some(report))
                }
                None => (loaded.document.clone(), None),
            };
            diagnostics.extend(settings.mods().apply(&mut document, Format::Urc)?);
            let has_playfield = |candidate: &urg_urc::Chart| match playfield {
                Some(PlayfieldArg::Lines) => candidate.lines.is_some(),
                Some(PlayfieldArg::Ring) => candidate.ring.is_some(),
                None => candidate.lines.is_some() || candidate.ring.is_some(),
            };
            let picked = match chart {
                Some(id) => document
                    .charts
                    .iter()
                    .find(|candidate| &candidate.id == id)
                    .ok_or_else(|| anyhow::anyhow!("no chart has the ID `{id}`"))?,
                None => document
                    .charts
                    .iter()
                    .find(|candidate| has_playfield(candidate))
                    .ok_or_else(|| anyhow::anyhow!("no chart has judgment lines or ring notes to judge"))?,
            };
            let is_lines = playfield.map(|playfield| playfield == PlayfieldArg::Lines);
            let mut outcome = run.judge(picked, is_lines)?;
            // Only a chart the conversion gave the playfield it is played on has source notes to score by.
            let source = loaded.document.charts.iter().find(|source| source.id == picked.id);
            if let (Some(report), Some(source), Some(is_lines)) = (&report, source, is_lines)
                && (if is_lines {
                    source.lines.is_none()
                } else {
                    source.ring.is_none()
                })
            {
                judge::add_source_score(&mut outcome, source, report, *end_weight);
            } else if end_weight.is_some() {
                bail!("--end-weight needs a ring chart converted to judgment lines");
            }
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&outcome.json)?);
            } else {
                print!("{}", outcome.text);
                print_diagnostics(&diagnostics);
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Diff(args) => args.run(cli.json),
        Command::Import { input, output, read } => {
            check_output(cli, output)?;
            let loaded = read.load(input)?;
            let mut diagnostics = loaded.diagnostics.clone();
            diagnostics.extend(save(&loaded, &loaded.document, Destination::URC, output, None, None)?);
            finish(cli, &diagnostics, None, Some(output.display().to_string()))
        }
        Command::Export {
            input,
            destination,
            output,
            chart,
        } => {
            check_output(cli, output)?;
            let loaded =
                load(input, Some(Format::Urc)).context("export reads URC; use `urg convert` for other formats")?;
            let mut diagnostics = loaded.diagnostics.clone();
            diagnostics.extend(save(
                &loaded,
                &loaded.document,
                *destination,
                output,
                chart.clone(),
                None,
            )?);
            finish(cli, &diagnostics, None, Some(output.display().to_string()))
        }
        Command::Convert {
            input,
            destination,
            output,
            read,
            chart,
            report: report_path,
            playfield,
            keep_source,
            conversion,
        } => {
            check_output(cli, output)?;
            if report_path.as_deref().is_some_and(is_stdio) {
                bail!("--report needs a file name");
            }
            let mut loaded = read.load(input)?;
            let settings = conversion.settings(None, None)?;
            let Adapted {
                original,
                report: converted,
            } = adapt(
                &mut loaded,
                destination.to,
                *playfield,
                &settings.options(),
                *keep_source,
                chart.as_deref(),
                convert_written_charts(destination.to, false),
            )?;
            let mut diagnostics = std::mem::take(&mut loaded.diagnostics);
            diagnostics.extend(settings.mods().apply(&mut loaded.document, destination.to)?);
            if *keep_source && original.is_none() {
                diagnostics.push(load::source_not_kept());
            }
            let pending = if let (Some(path), Some(_)) = (report_path, &converted) {
                let report = output::FileTarget::report(path, &loaded)?;
                report
                    .check_report_output(output, *destination, &loaded.document, *keep_source)
                    .context("report path conflicts with the export")?;
                Some(report.stage(true)?)
            } else {
                None
            };
            diagnostics.extend(save(
                &loaded,
                &loaded.document,
                *destination,
                output,
                chart.clone(),
                original,
            )?);
            if let (Some(pending), Some((target, report))) = (pending, &converted) {
                write_report(pending, input, *target, report, &diagnostics)?;
            }
            let report = converted.as_ref().map(|(_, report)| report);
            finish(cli, &diagnostics, report, Some(output.display().to_string()))
        }
        Command::Pack {
            input,
            output,
            references,
            embeds,
            keep_out,
        } => {
            if !input.is_dir() {
                bail!("{} is not a folder", input.display());
            }
            let document = package::read_document(input)?;
            let diagnostics = if references.is_empty() && embeds.is_empty() && !keep_out {
                package::pack(&document, input, output)?
            } else {
                if let Some(id) = references.iter().find(|id| embeds.contains(id)) {
                    bail!("resource `{id}` cannot use both --reference and --embed");
                }
                let choices = references
                    .iter()
                    .map(|id| (id.clone(), urg_urc::bundle::Placement::Reference))
                    .chain(embeds.iter().map(|id| (id.clone(), urg_urc::bundle::Placement::Embed)))
                    .collect();
                let plan = urg_urc::bundle::plan(&document, &choices, *keep_out);
                package::pack_folder(&document, input, output, Some(&plan))?
            };
            finish(cli, &diagnostics, None, Some(output.display().to_string()))
        }
        Command::Unpack { input, output } => {
            package::unpack(input, output, package::UnpackLimits::default())?;
            finish(cli, &[], None, Some(output.display().to_string()))
        }
        Command::Stress {
            output,
            playfield,
            seconds,
            bpm,
            notes_per_second,
            chord,
            holds,
            lines,
            moves_per_beat,
            seed,
        } => {
            check_output(cli, output)?;
            let settings = urg_editor::stress::Stress {
                playfield: match playfield {
                    PlayfieldArg::Ring => urg_editor::stress::StressPlayfield::Ring,
                    PlayfieldArg::Lines => urg_editor::stress::StressPlayfield::Lines,
                },
                seconds: *seconds,
                bpm: *bpm,
                notes_per_second: *notes_per_second,
                chord: *chord,
                holds: *holds,
                lines: *lines,
                moves_per_beat: *moves_per_beat,
                seed: *seed,
            };
            let loaded = load::generated(urg_editor::stress::stress(&settings)?);
            let diagnostics = save(&loaded, &loaded.document, Destination::URC, output, None, None)?;
            finish(cli, &diagnostics, None, Some(output.display().to_string()))
        }
        Command::Batch { command } => run_batch(cli, command),
        Command::Completions { shell } => {
            clap_complete::generate(*shell, &mut Cli::command(), "urg", &mut std::io::stdout());
            Ok(ExitCode::SUCCESS)
        }
        Command::Inspect { input } => {
            let inspection = inspect::inspect(input)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&inspection)?);
            } else {
                print!("{}", inspect::render(&inspection));
                if inspection.problems.is_empty() {
                    eprintln!("No problems found.");
                }
            }
            Ok(if inspection.problems.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        Command::CheckUpdate { channel } => {
            let found = update::check(*channel)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&found)?);
            } else {
                println!("{}", found.describe());
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Set by Ctrl+C during a batch; the batch stops before its next chart.
static CANCELLED: AtomicBool = AtomicBool::new(false);

/// The exit status of a batch stopped with Ctrl+C, as shells report a process ended by SIGINT.
const CANCELLED_EXIT_STATUS: u8 = 130;

/// How wide and high `urg frame` draws a ring chart, in pixels.
const RING_PICTURE_SIZE: f64 = 1080.0;

/// The moments `urg frame` draws (D323): `at` alone, or from `at` to `until` at `fps` frames each second.
fn frame_times(at: f64, until: Option<f64>, fps: f64) -> Result<Vec<f64>> {
    let Some(until) = until else {
        return Ok(vec![at]);
    };
    if !(until.is_finite() && until > at) {
        bail!("--until must be a number of seconds after --at");
    }
    if !(fps.is_finite() && fps > 0.0) {
        bail!("--fps must be a number above zero");
    }
    let steps = ((until - at) * fps).floor();
    let limit = urg_renderer::svg::MAX_ANIMATION_FRAMES as f64;
    if steps >= limit {
        bail!(
            "an animation holds at most {} frames; draw a shorter stretch or use a lower --fps",
            urg_renderer::svg::MAX_ANIMATION_FRAMES
        );
    }
    let steps = steps as usize;
    Ok((0..=steps).map(|step| at + step as f64 / fps).collect())
}

/// The visual mods `urg frame --mods` asks for (D321), read as the web library reads them.
fn frame_visuals(mods: Option<&str>) -> Result<urg_renderer::Visuals> {
    let Some(mods) = mods else {
        return Ok(urg_renderer::Visuals::default());
    };
    let mods: Vec<urg_gameplay::mods::Mod> =
        serde_json::from_str(mods).context("--mods is not a JSON array of mods such as [{\"mod\": \"hidden\"}]")?;
    urg_gameplay::mods::check(&mods).context("--mods has a setting that is out of range")?;
    Ok(urg_renderer::Visuals {
        veils: urg_gameplay::mods::veils(&mods),
        note_size: urg_gameplay::mods::note_size(&mods),
        hides_slide_tracks: urg_gameplay::mods::hides_slide_tracks(&mods),
        hides_lines: urg_gameplay::mods::hides_lines(&mods),
    })
}

/// Makes the first Ctrl+C stop the batch between two charts, and a second one end the program at once.
fn handle_ctrl_c(quiet: bool) {
    let installed = ctrlc::set_handler(|| {
        if CANCELLED.swap(true, Ordering::SeqCst) {
            std::process::exit(CANCELLED_EXIT_STATUS.into());
        }
        eprintln!("Stopping after the current chart; press Ctrl+C again to stop now.");
    });
    if let Err(error) = installed
        && !quiet
    {
        eprintln!("warning: Ctrl+C will end the batch at once instead of between charts ({error})");
    }
}

fn run_batch(cli: &Cli, command: &BatchCommand) -> Result<ExitCode> {
    let inputs = match command {
        BatchCommand::Validate { inputs, .. }
        | BatchCommand::Convert { inputs, .. }
        | BatchCommand::Pack { inputs, .. }
        | BatchCommand::Unpack { inputs, .. } => inputs,
    };
    if inputs.iter().any(|input| is_stdio(input)) {
        bail!("batch commands read files and folders, not standard input");
    }
    handle_ctrl_c(cli.json);
    let cancel = &CANCELLED;
    let outcome = match command {
        BatchCommand::Validate {
            inputs,
            package,
            fail_fast,
            fingers,
        } => {
            let jobs = batch::discover(inputs, None, batch::Select::Charts)?;
            batch::run_jobs(&jobs, cli.json, *fail_fast, cancel, |job| {
                batch::validate_job(job, *fingers, package.policy())
            })
        }
        BatchCommand::Convert {
            inputs,
            package,
            destination,
            output,
            playfield,
            keep_source,
            conversion,
            existing,
            name,
            dry_run,
            reports,
            fail_fast,
        } => {
            check_output_folder(output)?;
            let settings = conversion.settings(*existing, name.clone())?;
            let settings = batch::ConvertSettings {
                destination: *destination,
                output: output.clone(),
                playfield: *playfield,
                options: settings.options(),
                mods: settings.mods(),
                existing: settings.existing.unwrap_or(batch::Existing::Error),
                dry_run: *dry_run,
                reports: *reports,
                name: settings.name.clone().unwrap_or_default(),
                keep_source: *keep_source,
            };
            let jobs = batch::discover(inputs, Some(output), batch::Select::Charts)?;
            let mut paths = batch::BatchPaths::new(
                &jobs,
                batch::Select::Charts,
                output,
                settings.existing,
                package.policy(),
                cancel,
            )?;
            batch::run_jobs(&jobs, cli.json, *fail_fast, cancel, |job| {
                batch::convert_job(job, &settings, &mut paths)
            })
        }
        BatchCommand::Pack {
            inputs,
            output,
            existing,
            dry_run,
            fail_fast,
        }
        | BatchCommand::Unpack {
            inputs,
            output,
            existing,
            dry_run,
            fail_fast,
        } => {
            check_output_folder(output)?;
            let settings = batch::PackSettings {
                output: output.clone(),
                existing: *existing,
                dry_run: *dry_run,
            };
            let packing = matches!(command, BatchCommand::Pack { .. });
            let select = if packing {
                batch::Select::UrcFolders
            } else {
                batch::Select::UrcArchives
            };
            let jobs = batch::discover(inputs, Some(output), select)?;
            let mut paths =
                batch::BatchPaths::new(&jobs, select, output, settings.existing, SourcePolicy::Restore, cancel)?;
            batch::run_jobs(&jobs, cli.json, *fail_fast, cancel, |job| {
                if packing {
                    batch::pack_job(job, &settings, &mut paths)
                } else {
                    batch::unpack_job(job, &settings, &mut paths)
                }
            })
        }
    };
    if cli.json {
        println!("{}", serde_json::to_string_pretty(&outcome)?);
    }
    Ok(if outcome.cancelled {
        ExitCode::from(CANCELLED_EXIT_STATUS)
    } else if outcome.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn check_output_folder(output: &Path) -> Result<()> {
    if output.is_file() {
        bail!("{} is a file; batch commands write into a folder", output.display());
    }
    Ok(())
}

/// Joins an error and its causes with `: `, skipping a cause whose text the message before it already ends with.
/// Library errors often print their source too, so the plain `{:#}` form repeats it.
fn describe(error: &anyhow::Error) -> String {
    let mut text = String::new();
    for cause in error.chain() {
        let cause = cause.to_string();
        if text.ends_with(&cause) {
            continue;
        }
        if !text.is_empty() {
            text.push_str(": ");
        }
        text.push_str(&cause);
    }
    text
}

/// The stack the command runs on. Windows gives the main thread 1 MiB, an eighth of what Linux and macOS give, and
/// debug builds of the argument parser and of `run`, one function for every command, need more than that: printing
/// the bash completions overflowed it. Running on a thread of the same size everywhere makes Windows behave like the
/// platforms the tests usually run on.
const STACK_SIZE: usize = 8 * 1024 * 1024;

fn main() -> ExitCode {
    match std::thread::Builder::new()
        .name("urg".to_owned())
        .stack_size(STACK_SIZE)
        .spawn(run_cli)
    {
        Ok(thread) => thread.join().unwrap_or(ExitCode::FAILURE),
        // Without a thread, try on the main stack rather than not at all.
        Err(_) => run_cli(),
    }
}

fn run_cli() -> ExitCode {
    let cli = Cli::parse();
    if let Command::Export { destination, .. }
    | Command::Convert { destination, .. }
    | Command::Batch {
        command: BatchCommand::Convert { destination, .. },
    } = &cli.command
        && destination.pez_format.is_some()
        && destination.to != Format::Pez
    {
        Cli::command()
            .error(
                clap::error::ErrorKind::ArgumentConflict,
                "--pez-format requires --to pez",
            )
            .exit();
    }
    match run(&cli) {
        Ok(code) => code,
        Err(error) => {
            let format_error = error.chain().find_map(|cause| cause.downcast_ref::<FormatError>());
            if let Some(format_error) = format_error {
                let diagnostic = format_error.to_diagnostic();
                if cli.json {
                    let outcome = Outcome {
                        ok: false,
                        diagnostics: std::slice::from_ref(&diagnostic),
                        report: None,
                        output: None,
                    };
                    println!("{}", serde_json::to_string_pretty(&outcome).unwrap_or_default());
                } else {
                    eprintln!("error: {error}");
                    eprintln!("{diagnostic}");
                }
            } else if cli.json {
                let diagnostic = Diagnostic::new(Severity::Error, "cli.failed", describe(&error));
                let outcome = Outcome {
                    ok: false,
                    diagnostics: std::slice::from_ref(&diagnostic),
                    report: None,
                    output: None,
                };
                println!("{}", serde_json::to_string_pretty(&outcome).unwrap_or_default());
            } else {
                eprintln!("error: {}", describe(&error));
            }
            ExitCode::FAILURE
        }
    }
}

/// One line on a licensing concern for `urg credits`.
fn describe_concern(concern: &urg_urc::rights::Concern) -> String {
    use urg_urc::rights::{Concern, Item};
    match concern {
        Concern::ChartsUnlicensed => "the chart data has no licence yet".to_owned(),
        Concern::Unknown { resource } => format!("nothing is known about the rights of `{resource}`"),
        Concern::OnlyDefault { resource } => {
            format!("`{resource}` only has the project default licence; check that it is really yours")
        }
        Concern::ChangedNoDerivatives { resource } => {
            format!("`{resource}` was changed, but its licence allows no changed versions")
        }
        Concern::ShareAlike { resource } => {
            format!("`{resource}` was changed, and its licence asks changed versions to keep the same licence")
        }
        Concern::NonCommercial { item: Item::Charts } => "the chart data may not be used commercially".to_owned(),
        Concern::NonCommercial {
            item: Item::Resource { id },
        } => format!("`{id}` may not be used commercially"),
        Concern::NotDistributable { resource } => format!("`{resource}` may not be passed on"),
        Concern::CustomTerms { resource } => format!("`{resource}` has custom terms to read"),
    }
}
