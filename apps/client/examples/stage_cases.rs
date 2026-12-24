//! Produce native stage frames for the browser parity test. Each line is one JSON object.

use std::io::{BufWriter, Write};
use std::path::Path;

use serde_json::json;
use urg_client::Player;
use urg_client::stage::{Layers, Stage};
use urg_gameplay::demo::Value;
use urg_urc::PlayfieldKind::{Lines, Ring};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/songs/unary");
    let mut out = BufWriter::new(std::io::stdout().lock());
    let mut stage = Stage::default();
    for (file, id) in [("Unary.pez", None), ("Unary.adx", Some("remaster"))] {
        let mut player = Player::read(&std::fs::read(assets.join(file))?, None, id)?;
        for (field, layout) in [(Ring, "ring"), (Lines, "lines")] {
            player.switch(field)?;
            for (width, height, rate, scroll) in [(1280, 720, 1.0, 1.0), (390, 844, 0.75, 1.5)] {
                player.set_rate(0.0, rate)?;
                player.set_scroll_rate(scroll)?;
                for at in [0.0, 5.25, 31.125, 68.25, 120.0, player.end()] {
                    let size = [f64::from(width), f64::from(height)];
                    let state = stage.draw(&player, at, size, Layers::default()).ok_or("missing demo")?;
                    let score = match state.score {
                        Value::Points(score) => f64::from(score),
                        Value::Achievement(score) => score,
                    };
                    let labels: Vec<_> = stage
                        .labels
                        .iter()
                        .map(|l| {
                            json!([
                                l.text, l.center.0, l.center.1, l.angle, l.size, l.scale, l.color, l.opacity
                            ])
                        })
                        .collect();
                    serde_json::to_writer(
                        &mut out,
                        &json!({
                            "file":file, "id":player.id(), "field":layout, "at":at, "size":size,
                            "rate":rate, "scroll":scroll, "combo":state.combo, "score":score,
                            "labels":labels, "data":stage.batch.data(), "truncated":stage.batch.is_truncated(),
                        }),
                    )?;
                    writeln!(out)?;
                }
            }
        }
    }
    out.flush()?;
    Ok(())
}
