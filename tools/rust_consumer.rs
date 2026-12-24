//! Standalone consumer of the packaged libraries, outside the Cargo workspace.

use urg_converter::{Strategy, Target, convert};
use urg_core::Rational;
use urg_editor::{Edit, Project};
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::{ChartFormat, ExportOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let input = Simai.import(b"&inote_5=(120){4}1,2,E\n")?;
    let mut project = Project::new(input.document);
    let mut note = project.document().charts[0].ring.as_ref().ok_or("missing ring")?.notes[0].clone();
    let id = note.id;
    note.beat = Rational::new(1, 2)?;
    let change = Edit::UpdateRingNote {
        chart: "master".into(),
        note,
    };
    project.apply("Move tap", [change])?;
    assert!(project.undo().is_some());
    assert_eq!(
        project.ring_note("master", id).ok_or("missing tap")?.beat,
        Rational::ZERO
    );
    assert!(project.redo().is_some());
    let (converted, report) = convert(project.document(), Target::Lines, Strategy::Strict)?;
    assert_eq!(report.summary.exact, 2);
    let output = Rpe.export(&converted, &ExportOptions::default())?;
    Strategy::Strict.check_export(&output.diagnostics)?;
    assert_eq!(urg_wasm::detect(&output.bytes), Some(urg_wasm::Format::Rpe));
    let chart = Rpe.import(&output.bytes)?.document;
    let lines = &chart.charts[0].lines.as_ref().ok_or("missing lines")?.lines;
    assert_eq!(lines[0].notes[0].beat, Rational::new(1, 2)?);
    Ok(())
}
