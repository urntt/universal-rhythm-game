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
    let result = json!({
        "name": Path::new(&path).file_name().and_then(|name| name.to_str()),
        "format": format!("{format:?}"), "chart": info.chart, "bytes": source.len(),
        "music": info.music, "musicBytes": audio.len(),
        "cover": info.illustration, "coverBytes": cover.len(),
        "offset": f64::from(chart.offset + info.offset),
        "lines": chart.lines.len(), "notes": notes,
    });
    println!("{result}");
    Ok(())
}
