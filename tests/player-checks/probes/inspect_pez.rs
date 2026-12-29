//! Offline probe for self-authored PEZ fixtures. Link only against a separate Phira build.

use std::{env, fs, path::Path};

use prpr::{
    core::NoteKind,
    fs::{FileSystem, ZipFileSystem, load_info},
    scene::GameScene,
};
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let path = env::args().nth(1).ok_or("expected one PEZ path")?;
    let mut archive = ZipFileSystem::new(fs::read(&path)?)?;
    let info = runtime.block_on(load_info(&mut archive))?;
    let audio = runtime.block_on(archive.load_file(&info.music))?;
    let cover = runtime.block_on(archive.load_file(&info.illustration))?;
    let (mut chart, source, format) = runtime.block_on(GameScene::load_chart(&mut archive, &info))?;
    let mut notes = Vec::new();
    for (index, line) in chart.lines.iter_mut().enumerate() {
        for note in &mut line.notes {
            note.object.translation.0.set_time(note.time);
            let x = note.object.translation.0.now();
            let (kind, end) = match note.kind {
                NoteKind::Click => ("tap", note.time),
                NoteKind::Hold { end_time, .. } => ("hold", end_time),
                NoteKind::Flick => ("flick", note.time),
                NoteKind::Drag => ("drag", note.time),
            };
            notes.push(json!({
                "line": index, "kind": kind, "above": note.above, "fake": note.fake,
                "start": note.time, "end": end, "x": x,
            }));
        }
    }
    let mut motion = Vec::new();
    for at in env::args().skip(2) {
        let millis = at.parse::<u32>()?;
        let seconds = f64::from(millis) / 1000.0;
        for line in &mut chart.lines {
            line.object.set_time(seconds);
            line.height.set_time(seconds);
        }
        let mut lines = Vec::new();
        for line in &chart.lines {
            let local = line.object.translation.now();
            lines.push(json!({
                "x": local.x, "y": local.y, "parent": line.parent,
                "rotation": line.fetch_rot(&chart.lines), "opacity": line.object.alpha.now_opt().unwrap_or(1.0),
                "height": line.height.now(),
            }));
        }
        motion.push(json!({"ms": millis, "lines": lines}));
    }
    let result = json!({
        "name": Path::new(&path).file_name().and_then(|name| name.to_str()),
        "title": info.name, "composer": info.composer, "charter": info.charter,
        "level": info.level, "difficulty": info.difficulty,
        "format": format!("{format:?}"), "chart": info.chart, "bytes": source.len(),
        "music": info.music, "musicBytes": audio.len(),
        "cover": info.illustration, "coverBytes": cover.len(),
        "offset": f64::from(chart.offset + info.offset),
        "lines": chart.lines.len(), "notes": notes, "motion": motion,
    });
    println!("{result}");
    Ok(())
}
