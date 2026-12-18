//! Damaged charts must be reported, never crash the reader, the writer or the converter, and what the writer makes
//! from them must read back and, for text formats, settle. What they convert to must draw with finite numbers
//! only and auto play on judgment lines without a miss.
//!
//! Each sample is mutated many times with a fixed-seed generator, so failures reproduce. A failing case prints its
//! seed and the damaged input.
//!
//! `URG_FUZZ_ROUNDS=n` runs more rounds, `URG_FUZZ_SEED=n` runs one seed, and `URG_FUZZ_TRACE=1` prints each seed
//! (and, with a single seed, the input) before it runs.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use urg_converter::{Strategy, Target, convert};
use urg_format_ma2::Ma2;
use urg_format_pbc::Pbc;
use urg_format_pec::Pec;
use urg_format_pgr::Pgr;
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::{ChartFormat, ExportOptions};

/// A small xorshift generator; good enough to pick mutations, and stable across platforms.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        usize::try_from(self.next() % limit.max(1) as u64).unwrap_or(0)
    }
}

fn sample(path: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("samples").join(path)).expect("the sample exists")
}

/// Bytes that matter to the parsers, so mutations hit interesting paths more often than random bytes would.
const SPECIAL: &[u8] = b"0123456789,/*`()[]{}<>#:|&=hbxfc$@?!-^vVpqszwABCDE.\n\"-e+";

fn mutate(rng: &mut Rng, source: &[u8]) -> Vec<u8> {
    let mut bytes = source.to_vec();
    for _ in 0..=rng.below(8) {
        let at = rng.below(bytes.len());
        match rng.below(6) {
            0 if !bytes.is_empty() => {
                bytes.remove(at.min(bytes.len() - 1));
            }
            1 => bytes.insert(at, SPECIAL[rng.below(SPECIAL.len())]),
            2 if !bytes.is_empty() => {
                let index = at.min(bytes.len() - 1);
                bytes[index] = SPECIAL[rng.below(SPECIAL.len())];
            }
            3 => {
                let end = (at + rng.below(32)).min(bytes.len());
                let copy: Vec<u8> = bytes[at.min(end)..end].to_vec();
                let to = rng.below(bytes.len());
                bytes.splice(to..to, copy);
            }
            4 => bytes.truncate(at),
            _ => {
                // A huge or extreme number where the parsers expect a small one.
                let numbers: [&[u8]; 6] = [
                    b"99999999999999999999999",
                    b"0",
                    b"-1",
                    b"1e308",
                    b"340282366920938463463374607431768211457",
                    b"0.0000000001",
                ];
                bytes.splice(at..at, numbers[rng.below(numbers.len())].iter().copied());
            }
        }
    }
    bytes
}

/// Runs the full pipeline and returns whether it panicked.
fn exercise(format: &dyn ChartFormat, input: &[u8]) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let _ = format.detect(input);
        let Ok(output) = format.import(input) else {
            return;
        };
        let document = output.document;
        let _ = urg_urc::validate(&document);
        let _ = urg_urc::package::document_to_json(&document);
        // What URG writes it must be able to read again. Text formats also settle after one write: writing what was
        // read back gives the same file each time. The binary and official Phigros formats store floats, whose last
        // digits may still move.
        if let Ok(written) = format.export(&document, &ExportOptions::default()) {
            let read = format.import(&written.bytes).expect("the written file reads back");
            if [Simai.name(), Ma2.name(), Rpe.name(), Pec.name()].contains(&format.name()) {
                let write_again = |document: &urg_urc::Document| {
                    let bytes = format
                        .export(document, &ExportOptions::default())
                        .expect("it writes again")
                        .bytes;
                    let read = format.import(&bytes).expect("it reads again").document;
                    (bytes, read)
                };
                let (second, read) = write_again(&read.document);
                let (third, _) = write_again(&read);
                assert!(second == third, "the written file settles");
            }
        }
        for target in [Target::Ring, Target::Lines] {
            for strategy in [Strategy::BestEffort, Strategy::Strict] {
                if let Ok((converted, _)) = convert(&document, target, strategy) {
                    let _ = Simai.export(&converted, &ExportOptions::default());
                    let _ = Rpe.export(&converted, &ExportOptions::default());
                    draw(&converted);
                    auto_play(&converted);
                }
            }
        }
    }))
    .is_err()
}

fn fuzz(format: &dyn ChartFormat, path: &str, rounds: u64) {
    let source = sample(path);
    let rounds = std::env::var("URG_FUZZ_ROUNDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(rounds);
    let mut failures = Vec::new();
    let only: Option<u64> = std::env::var("URG_FUZZ_SEED").ok().and_then(|seed| seed.parse().ok());
    for seed in 1..=rounds {
        if only.is_some_and(|only| only != seed) {
            continue;
        }
        if std::env::var_os("URG_FUZZ_TRACE").is_some() {
            eprintln!("seed {seed}");
        }
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let input = mutate(&mut rng, &source);
        if only.is_some() && std::env::var_os("URG_FUZZ_TRACE").is_some() {
            eprintln!("{}", String::from_utf8_lossy(&input));
        }
        if exercise(format, &input) {
            failures.push((seed, String::from_utf8_lossy(&input).into_owned()));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {rounds} damaged copies of {path} crashed or did not read back. First seed {}:\n{}",
        failures.len(),
        failures[0].0,
        failures[0].1
    );
}

#[test]
fn damaged_simai_charts_do_not_crash() {
    fuzz(&Simai, "simai/features/maidata.txt", 1500);
}

#[test]
fn damaged_rpe_charts_do_not_crash() {
    fuzz(&Rpe, "rpe/features/chart.json", 1500);
}

#[test]
fn damaged_pec_charts_do_not_crash() {
    fuzz(&Pec, "pec/features/chart.pec", 1500);
}

#[test]
fn damaged_official_phigros_charts_do_not_crash() {
    fuzz(&Pgr, "pgr/features/chart.json", 1500);
}

#[test]
fn damaged_phira_binary_charts_do_not_crash() {
    fuzz(&Pbc, "pbc/features/chart.pbc", 1500);
}

#[test]
fn damaged_ma2_charts_do_not_crash() {
    fuzz(&Ma2, "ma2/features/chart.ma2", 1500);
}

#[test]
fn the_samples_themselves_survive_the_pipeline() {
    assert!(!exercise(&Simai, &sample("simai/features/maidata.txt")));
    assert!(!exercise(&Pec, &sample("pec/features/chart.pec")));
    assert!(!exercise(&Pgr, &sample("pgr/features/chart.json")));
    assert!(!exercise(&Pbc, &sample("pbc/features/chart.pbc")));
    assert!(!exercise(&Ma2, &sample("ma2/features/chart.ma2")));
    assert!(!exercise(&Rpe, &sample("rpe/features/chart.json")));
    assert!(!exercise(&Simai, &sample("broken/maidata.txt")));
    assert!(!exercise(&Rpe, &sample("broken/truncated.json")));
}

/// Draws `document`'s charts at a few moments, which must give pictures of finite numbers only.
fn draw(document: &urg_urc::Document) {
    for chart in &document.charts {
        let times = [-1.0, 0.0, 0.5, 3.0, 30.0, 1e6];
        if let Some(scene) = urg_renderer::lines::LineScene::new(chart) {
            for at in times {
                let frame = scene.auto_frame(at);
                let effects = scene.auto_effects(at, 1.0);
                let svg = urg_renderer::svg::lines_svg(&frame, &effects, 800.0, 600.0, &[]);
                assert!(
                    !svg.contains("NaN") && !svg.contains("inf"),
                    "the judgment lines at {at} draw"
                );
            }
        }
        if let Some(scene) = urg_renderer::ring::RingScene::new(chart, Default::default()) {
            for at in times {
                let frame = scene.auto_frame(at);
                let svg = urg_renderer::svg::ring_svg(&scene, &frame, 800.0);
                assert!(!svg.contains("NaN") && !svg.contains("inf"), "the ring at {at} draws");
            }
        }
    }
}

/// Auto plays `document`'s charts. On judgment lines every note is Perfect; on the ring a key cannot play two notes
/// at once, so a Hold that a later note of its key cuts short may lose some of its grade, but the achievement stays
/// a number in range.
fn auto_play(document: &urg_urc::Document) {
    use urg_gameplay::{falling, replay, ring};
    for chart in &document.charts {
        if chart.lines.is_some()
            && let Ok(mut judge) = falling::KeyJudge::new(chart, 1.0)
        {
            let inputs = judge.auto_inputs();
            replay::play(&mut judge, &inputs).expect("the judge takes auto play");
            judge.finish();
            let missed: Vec<_> = judge
                .judgments()
                .iter()
                .filter(|judgment| judgment.grade != falling::Grade::Perfect)
                .collect();
            assert!(missed.is_empty(), "auto play is Perfect on judgment lines: {missed:?}");
        }
        if chart.ring.is_some()
            && let Ok(mut judge) = ring::KeyJudge::new(chart, 1.0, ring::Schemes::AUTO)
        {
            let inputs = judge.auto_inputs();
            replay::play(&mut judge, &inputs).expect("the judge takes auto play");
            judge.finish();
            let achievement = judge.score().achievement();
            assert!(
                (0.0..=101.0).contains(&achievement),
                "the achievement {achievement} is in range"
            );
        }
    }
}
