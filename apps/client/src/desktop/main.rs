//! Native desktop entry point for the URG player.

mod backups;
mod calibrate;
mod convert;
mod database;
mod diagnostics;
mod draw;
mod editor;
mod font;
mod gpu;
mod icon;
mod keys;
mod library;
mod model;
mod movie;
mod outputs;
mod preedit;
#[cfg(all(test, target_os = "linux"))]
#[path = "../../tests/audio/private.rs"]
mod private_audio;
mod profile;
mod reading;
mod scene;
mod screen;
mod self_check;
mod skins;
mod song;
mod startup;
#[cfg(test)]
mod tests;
mod ui;
#[cfg(test)]
#[path = "../../../../tests/support/wav.rs"]
mod wav;
mod window;
mod worker;

use std::path::PathBuf;

use clap::{Parser, ValueEnum};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Field {
    Ring,
    Lines,
}

impl Field {
    fn kind(self) -> urg_urc::PlayfieldKind {
        match self {
            Self::Ring => urg_urc::PlayfieldKind::Ring,
            Self::Lines => urg_urc::PlayfieldKind::Lines,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Sample {
    Adx,
    Pez,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, serde::Serialize, serde::Deserialize)]
enum Language {
    #[value(name = "zh-CN", alias = "zh")]
    #[serde(rename = "zh-CN")]
    Chinese,
    #[value(name = "en")]
    #[serde(rename = "en")]
    English,
}

#[derive(Debug, Parser)]
#[command(name = "urg-player", version, about = "Preview and convert local rhythm charts")]
struct Options {
    /// Check the built-in charts, audio, views and exports in memory and print JSON. No GPU or sound card required.
    #[arg(long, exclusive = true)]
    self_check: bool,
    /// Chart package or loose chart and its media files.
    #[arg(conflicts_with = "demo")]
    files: Vec<PathBuf>,
    /// Open an included Unary package.
    #[arg(long, value_enum)]
    demo: Option<Sample>,
    /// Select a chart by ID.
    #[arg(long)]
    chart: Option<String>,
    /// Select a layout, approximating it if absent.
    #[arg(long, value_enum)]
    view: Option<Field>,
    /// Initial position in song seconds.
    #[arg(long, allow_hyphen_values = true)]
    at: Option<f64>,
    /// Interface language.
    #[arg(long, value_enum)]
    language: Option<Language>,
    /// Override the local data folder for this session.
    #[arg(long, value_name = "DIR", conflicts_with_all = ["portable", "temporary"])]
    data_dir: Option<PathBuf>,
    /// Store local data under data/ next to the executable.
    #[arg(long, conflicts_with = "temporary")]
    portable: bool,
    /// Run without reading or writing a player profile.
    #[arg(long)]
    temporary: bool,
    /// Render a PNG to a new file and exit without opening a window or sound device.
    #[arg(long, value_name = "PNG")]
    snapshot: Option<PathBuf>,
    /// Start on the local conversion page.
    #[arg(long, conflicts_with_all = ["view", "at", "settings"])]
    convert: bool,
    /// Start on the preferences screen.
    #[arg(long)]
    settings: bool,
    /// Start on the offline backup page.
    #[arg(long, conflicts_with_all = ["settings", "convert"])]
    backups: bool,
    /// Open the calibration page without starting a trial.
    #[arg(long, conflicts_with_all = ["settings", "convert", "backups"])]
    calibrate: bool,
    /// Open the local log and report viewer.
    #[arg(long, conflicts_with_all = ["settings", "convert", "backups", "calibrate"])]
    diagnostics: bool,
    /// Use light window colors.
    #[arg(long)]
    light: bool,
    /// Start with background video decoding disabled for this session.
    #[arg(long)]
    no_video: bool,
    /// Prefer a graphics API for this session. Unavailable choices fall back automatically.
    #[arg(long, value_enum)]
    renderer: Option<gpu::Backend>,
    /// Suspend video, hit and screen effects, and touch trails for this session.
    #[arg(long)]
    compatibility: bool,
    /// Start with conservative graphics and keep preference changes in memory.
    #[arg(long)]
    safe_mode: bool,
    /// Request software graphics and video decoding.
    #[arg(long)]
    software: bool,
    /// Initial width in logical pixels.
    #[arg(long, default_value_t = 1280, value_parser = clap::value_parser!(u32).range(320..=4096))]
    width: u32,
    /// Initial height in logical pixels.
    #[arg(long, default_value_t = 800, value_parser = clap::value_parser!(u32).range(280..=4096))]
    height: u32,
}

fn main() -> anyhow::Result<()> {
    let options = Options::parse();
    if options.self_check {
        return self_check::run();
    }
    anyhow::ensure!(options.at.is_none_or(f64::is_finite), "invalid initial song position");
    if options.temporary || options.snapshot.is_some() {
        return run(options);
    }
    let root = profile::folder(&options);
    diagnostics::fault::guard(root.as_deref(), || run(options))
}

fn run(mut options: Options) -> anyhow::Result<()> {
    let profile = profile::Profile::load(&options);
    let Some(mut session) = startup::Session::prepare(&profile, &mut options) else {
        return Ok(());
    };
    // A rejected chart or invalid CLI combination is an ordinary error, not a crash on startup.
    let mut model = model::Model::with_profile(&options, profile).inspect_err(|_| session.finish())?;
    model.session = session;
    let size = [options.width, options.height];
    if let Some(path) = &options.snapshot {
        anyhow::ensure!(!path.exists(), "choose a new PNG path");
        let renderer = gpu::Snapshot::new(&mut model.graphics)?;
        model.backend = renderer.name().to_owned();
        if let Some(message) = model.graphics.fallback(model.settings.language) {
            eprintln!("{message}");
        }
        while model.skins.busy() {
            if !model.poll_skins() {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        let mut ui = ui::Ui::default();
        ui.render(&mut model, size.map(|pixels| pixels as f32))?;
        renderer.save(&ui.scene, size, path)
    } else {
        window::run(model, size)
    }
}
