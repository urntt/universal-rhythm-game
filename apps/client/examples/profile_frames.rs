//! Compare the cost of sampling client frames at fixed song times, without GPU, sound or presentation.

use std::hint::black_box;
use std::path::Path;
use std::time::{Duration, Instant};

use urg_client::{Picture, Player};
use urg_urc::PlayfieldKind::{Lines, Ring};

const SAMPLES: usize = 1200;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/songs/unary");
    for (file, id, other) in [("Unary.pez", None, Ring), ("Unary.adx", Some("remaster"), Lines)] {
        let bytes = std::fs::read(assets.join(file))?;
        let start = Instant::now();
        let mut player = Player::read(&bytes, None, id)?;
        println!("{file} prepared in {:.2} ms", start.elapsed().as_secs_f64() * 1000.0);
        profile(&player);
        let start = Instant::now();
        player.switch(other)?;
        println!("Mapping prepared in {:.2} ms", start.elapsed().as_secs_f64() * 1000.0);
        profile(&player);
    }
    Ok(())
}

fn profile(player: &Player) {
    let mut elapsed = [Duration::ZERO; SAMPLES];
    let mut notes = 0;
    for (index, sample) in elapsed.iter_mut().enumerate() {
        let at = player.end() * index as f64 / SAMPLES as f64;
        let start = Instant::now();
        let frame = black_box(player.frame_at(at));
        *sample = start.elapsed();
        notes += match frame.picture {
            Picture::Ring { notes, .. } => notes.notes.len(),
            Picture::Lines { field, .. } => field.notes.len(),
        };
    }
    elapsed.sort_unstable();
    println!(
        "  {:?} | {SAMPLES} frames | {:.1} parts/frame | p50 {:.1} us | p95 {:.1} us",
        player.view().field(),
        notes as f64 / SAMPLES as f64,
        elapsed[SAMPLES / 2].as_secs_f64() * 1e6,
        elapsed[SAMPLES * 95 / 100].as_secs_f64() * 1e6,
    );
}
