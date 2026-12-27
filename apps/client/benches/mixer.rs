//! Measure desktop mixing at the first block and after one full practice loop.

use std::hint::black_box;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use criterion::{BatchSize, Criterion, Throughput, criterion_group, criterion_main};
use urg_audio::loading::Strategy;
use urg_client::Player;
use urg_client::audio::{Controls, LoadStatus, Loading, MIX_BLOCK_FRAMES, Mixer, Plan, Recording};

const OUTPUT: u32 = 44_100;

#[derive(serde::Deserialize)]
struct Case {
    chart: String,
    start: f64,
    stop: f64,
    rate: f64,
    controls: Controls,
}

fn fixture() -> Result<(Arc<Recording>, Plan, usize)> {
    let case: Case = serde_json::from_str(include_str!("../tests/playback.json"))?;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/songs/unary/Unary.adx");
    let mut player = Player::read(&std::fs::read(path)?, None, Some(&case.chart))?;
    let source = player.source();
    let music = source
        .media_paths(Some(player.id()))?
        .music
        .context("sample must name its music")?;
    let bytes = Arc::from(source.file_bytes(music).context("missing sample music")?);
    let song = Arc::new(Recording::open(bytes, Loading::default())?);
    assert_eq!(song.status(), LoadStatus::Streaming);
    player.set_auto(true);
    player.set_audio_length(0.0, song.duration())?;
    player.set_loop(0.0, Some((case.start, case.stop)))?;
    player.seek(0.0, case.start)?;
    player.set_rate(0.0, case.rate)?;
    player.play(0.0);
    let plan = Plan::new(&player, case.controls);
    let length = ((case.stop - case.start) * f64::from(OUTPUT) / case.rate).round() as usize;
    Ok((song, plan, length))
}

fn prepare(song: &Arc<Recording>, plan: &Plan) -> Result<Mixer> {
    let mut mixer = Mixer::new(Some(song.track()?), OUTPUT)?;
    mixer.apply(plan.clone(), 0.0)?;
    assert!(mixer.next_time().is_some());
    Ok(mixer)
}

fn mixer(c: &mut Criterion) {
    let (song, plan, length) = fixture().expect("the practice loop loads from the bundled ADX");

    // The first block includes the initial seek, decoder preroll and first read.
    let mut block = [[0.0; 2]; MIX_BLOCK_FRAMES];
    c.bench_function("mixer/first_block", |b| {
        b.iter_batched_ref(
            || prepare(&song, &plan).expect("a fresh playback cursor"),
            |mixer| {
                mixer.render(&mut block).expect("first block after seeking");
                black_box(&block);
            },
            BatchSize::PerIteration,
        );
    });

    // Continue on the same mixer across iterations so each lap has to wrap to A.
    let mut samples = vec![[0.0; 2]; length];
    let mut group = c.benchmark_group("mixer/lap");
    group.throughput(Throughput::Elements(length as u64));
    for (name, strategy, status) in [
        ("auto", None, LoadStatus::Streaming),
        ("stream", Some(Strategy::Stream), LoadStatus::Streaming),
        ("chunks", Some(Strategy::Chunks), LoadStatus::Cached),
        ("preload", Some(Strategy::Decode), LoadStatus::Ready),
    ] {
        let recording = Arc::new(song.with_loading(Loading {
            strategy,
            ..Loading::default()
        }));
        if strategy == Some(Strategy::Decode) {
            recording.scan(|| false).expect("preload the sample");
        }
        assert_eq!(recording.status(), status);
        let mut renderer = prepare(&recording, &plan).expect("initialize continuous playback");
        let mut render = || {
            for block in samples.chunks_mut(MIX_BLOCK_FRAMES) {
                renderer.render(block).expect("mix the practice loop");
            }
            black_box(&samples);
        };
        render();
        group.bench_function(name, |b| b.iter(&mut render));
        assert!(samples.iter().flatten().any(|value| value.abs() > 0.01));
    }
    group.finish();
}

criterion_group!(benches, mixer);
criterion_main!(benches);
