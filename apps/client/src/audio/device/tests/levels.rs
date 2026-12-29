//! Exercise the producer and the device callback with a prefetched synthetic track.

use super::*;

// Keep a constant stereo bed under two different synthesized cues, so changing one
// volume must preserve the other layers even inside the partly delivered block.
fn bed(rate: u32) -> Result<Track> {
    let mut data = b"RIFF".to_vec();
    data.extend_from_slice(&(36 + rate * 4).to_le_bytes());
    data.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    data.extend_from_slice(&rate.to_le_bytes());
    data.extend_from_slice(&(rate * 4).to_le_bytes());
    data.extend_from_slice(b"\x04\0\x10\0data");
    data.extend_from_slice(&(rate * 4).to_le_bytes());
    for _ in 0..rate {
        data.extend_from_slice(&[0, 64, 0, 224]);
    }
    Track::open(data.into())
}

fn buffered_levels(after: Controls) -> Result<()> {
    const RATE: u32 = 44_100;
    const LEAD: usize = 73;
    let mut player = Player::read(b"&first=0\n&inote_5=(240){16}1,2,3,4,E\n", None, None)?;
    player.play(0.0);
    let mut reader = reader_at(2, RATE);
    let shared = reader.shared.clone();
    for _ in 0..3 {
        shared.recover_short_period(682);
    }
    let frames = shared.prefetch.load(Ordering::Relaxed) * FRAMES;
    let (tx, rx) = channel();
    let before = Controls {
        music: 1.0,
        hits: 1.0,
        guide: 1.0,
        ..Default::default()
    };
    let mut plan = Plan::new(&player, before);
    let mixer = Mixer::new(Some(bed(RATE)?), RATE)?;
    let worker = thread::spawn(move || produce(mixer, rx, shared));
    tx.send(Change {
        revision: 1,
        plan: plan.clone(),
        restart: Some(0.0),
    })?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !reader.shared.prefetched() && Instant::now() < deadline && !worker.is_finished() {
        thread::yield_now();
    }
    ensure!(reader.shared.prefetched(), "mixer did not fill the queue");
    let mut output = vec![[0.0_f32; 2]; frames];
    reader.fill(output[..LEAD].as_flattened_mut(), 0.0);
    plan.update(&player, after);
    tx.send(Change {
        revision: 1,
        plan: plan.clone(),
        restart: None,
    })?;
    drop(tx);
    worker.join().expect("mixer joined")?;
    reader.fill(output[LEAD..].as_flattened_mut(), LEAD as f64 / f64::from(RATE));

    let mut expected = vec![[0.0; 2]; frames];
    let mut reference = Mixer::new(Some(bed(RATE)?), RATE)?;
    reference.apply(Plan::new(&player, before), 0.0)?;
    reference.render(&mut expected[..LEAD])?;
    reference.update_mix(plan)?;
    reference.render(&mut expected[LEAD..])?;
    let wrong = output.iter().zip(&expected).filter(|(out, pair)| out != pair).count();
    ensure!(wrong == 0, "{wrong} of {frames} frames have stale levels");
    assert!((reader.shared.through() - frames as f64 / f64::from(RATE)).abs() < 1.0e-9);
    assert_eq!(reader.shared.current(), 1);
    assert_eq!(reader.shared.underruns().total(), 0);
    Ok(())
}

#[test]
fn faders_reach_prefetched_music_hits_and_guide_on_the_next_callback() -> Result<()> {
    buffered_levels(Controls {
        music: 0.25,
        hits: 0.0,
        guide: 0.5,
        ..Default::default()
    })
}

#[test]
fn muting_all_layers_silences_all_undelivered_frames() -> Result<()> {
    buffered_levels(Controls {
        music: 0.0,
        hits: 0.0,
        guide: 0.0,
        ..Default::default()
    })
}

#[test]
fn an_unavailable_snapshot_keeps_the_previous_levels_only_until_a_seek() {
    let mut output = reader(2);
    push(&output.shared, 1, 0.0, [0.5, -0.25]);
    output.levels = Some((
        1,
        Controls {
            music: 0.5,
            ..Default::default()
        },
    ));
    let mut samples = [0.0_f32; 2];
    output.fill(&mut samples, 0.1);
    assert_eq!(samples, [0.25, -0.125]);
    output.shared.revision.store(2, Ordering::Release);
    push(&output.shared, 2, 1.0, [0.75, -0.5]);
    output.fill(&mut samples, 1.1);
    assert_eq!(samples, [0.75, -0.5]);
}

#[test]
fn the_last_gains_apply_when_multiple_changes_arrive_between_callbacks() {
    let mut output = reader(2);
    push(&output.shared, 1, 0.0, [0.5, -0.25]);
    for music in [0.25, 0.5, 1.0, 0.0, 0.75] {
        output.shared.faders.publish(Controls {
            music,
            ..Default::default()
        });
    }
    let mut samples = [0.0_f32; 2];
    output.fill(&mut samples, 0.0);
    assert_eq!(samples, [0.375, -0.1875]);
    output.fill(&mut samples, 0.01);
    assert_eq!(samples, [0.375, -0.1875]);
}

#[test]
fn layers_are_clamped_only_after_the_live_gains_and_cancellation() {
    let sources = Layers {
        music: [0.75, -0.75],
        hits: 3.0,
        guide: -2.0,
    };
    let gains = Controls {
        music: 1.0,
        hits: 0.5,
        guide: 0.75,
        ..Default::default()
    };
    assert_eq!(sources.mix(gains), [0.75, -0.75]);
    assert_eq!(sources.mix(Controls { guide: 0.0, ..gains }), [1.0, 0.75]);
    assert_eq!(sources.mix(Controls { hits: 0.0, ..gains }), [-0.75, -1.0]);
}

#[test]
fn rejected_gains_do_not_reach_the_callback() -> Result<()> {
    let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1,2,E\n", None, None)?;
    player.play(0.0);
    let reader = reader(2);
    let (tx, rx) = channel();
    let before = Controls::default();
    let mut plan = Plan::new(&player, before);
    tx.send(Change {
        revision: 1,
        plan: plan.clone(),
        restart: Some(0.0),
    })?;
    plan.update(
        &player,
        Controls {
            music: f32::NAN,
            hits: 0.0,
            ..before
        },
    );
    tx.send(Change {
        revision: 1,
        plan,
        restart: None,
    })?;
    drop(tx);
    let error = produce(Mixer::new(None, 8192)?, rx, reader.shared.clone()).expect_err("invalid update");
    assert!(error.to_string().contains("invalid volume"));
    assert_eq!(reader.shared.faders.read(), Some(before));
    Ok(())
}
