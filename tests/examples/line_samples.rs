//! Samples the public PEZ fixtures through URG's real scene and scroll calculations.
//!
//! Pass a kit PEZ path followed by chart-relative times in milliseconds. Used by the optional
//! external player checks. Only the small self-authored packages from the kit are expected here.

use std::fs::File;
use std::{env, error::Error};

use serde_json::json;
use urg_core::Rational;
use urg_renderer::lines::LineScene;
use urg_urc::package::{ArchiveFiles, UnpackLimits};
use urg_urc::scroll::Scroll;
use urg_urc::source::SourcePolicy;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let path = args.next().ok_or("expected a PEZ path")?;
    let mut archive = ArchiveFiles::open(File::open(path)?, UnpackLimits::default())?;
    let names = archive.names();
    let mut read_error = None;
    let mut read = |name: &str| match archive.read(name) {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            read_error.get_or_insert(error);
            None
        }
    };
    let imported = urg_format_pez::import_with_policy(&names, &mut read, SourcePolicy::AsWritten);
    if let Some(error) = read_error {
        return Err(error.into());
    }
    let document = imported?.output.document;
    let chart = document.charts.first().ok_or("expected a chart")?;
    let field = chart.lines.as_ref().ok_or("expected judgment lines")?;
    let scene = LineScene::new(chart).ok_or("expected a line scene")?;
    let scrolls: Vec<_> = field
        .lines
        .iter()
        .map(|line| Scroll::new(&line.layers, &chart.timing.tempo))
        .collect();
    let mut samples = Vec::new();
    for at in args {
        let millis = at.to_str().ok_or("invalid time")?.parse::<u32>()?;
        let seconds = Rational::new(i128::from(millis), 1000)?;
        let beat = chart.timing.tempo.beat_at(seconds)?;
        let audio = chart.timing.offset.checked_add(seconds)?;
        let mut frame = scene.auto_frame(audio.to_f64());
        frame.lines.sort_by_key(|line| line.line);
        let mut lines = Vec::new();
        for line in frame.lines {
            lines.push(json!({
                "x": line.pose.x, "y": line.pose.y, "rotation": line.pose.rotation,
                "opacity": line.opacity, "distance": scrolls[line.line].distance(beat),
            }));
        }
        samples.push(json!({"ms": millis, "lines": lines}));
    }
    println!("{}", serde_json::to_string(&samples)?);
    Ok(())
}
