//! Exercise the producer and the device callback with a prefetched synthetic track.

use super::*;

// Keep a constant stereo bed under two different synthesized cues, so changing one
// volume must preserve the other layers even inside the partly delivered block.
fn bed(rate: u32) -> Result<Track> {
    bed_frames(rate, rate)
}

fn bed_frames(rate: u32, frames: u32) -> Result<Track> {
    let mut data = b"RIFF".to_vec();
    data.extend_from_slice(&(36 + frames * 4).to_le_bytes());
    data.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    data.extend_from_slice(&rate.to_le_bytes());
    data.extend_from_slice(&(rate * 4).to_le_bytes());
    data.extend_from_slice(b"\x04\0\x10\0data");
    data.extend_from_slice(&(frames * 4).to_le_bytes());
    for _ in 0..frames {
        data.extend_from_slice(&[0, 64, 0, 224]);
    }
    Track::open(data.into())
}

#[test]
fn a_stream_change_reaches_paused_and_prefetched_music_without_discarding_audio() -> Result<()> {
    use urg_audio::loading::Strategy;

    const RATE: u32 = 8192;
    let mut player = Player::read(b"&first=0\n&inote_5=(120){1}1,2,3,4,E\n", None, None)?;
    player.play(0.0);
    for active in [false, true] {
        let mut track = bed_frames(RATE, RATE * 12)?;
        let bounds = 0.0..4.0;
        for i in 0..64 {
            track.window(f64::from(i) / 16.0, bounds.clone())?;
        }
        let span = 4 * RATE as usize;
        assert_eq!(track.window(0.0, bounds.clone())?.frames.len(), span);
        let mut mixer = Mixer::new(Some(track), RATE)?;
        let shared = reader(2).shared;
        if active {
            mixer.apply(Plan::new(&player, Controls::default()), 0.0)?;
            while !shared.prefetched() {
                push(&shared, 1, 0.75, [0.125, 0.25]);
            }
        }
        let queued = shared.queue.len();
        let (tx, rx) = channel();
        tx.send(Change::StreamLoading(Loading {
            strategy: Some(Strategy::Stream),
            ..Loading::default()
        }))?;
        drop(tx);
        let mut track = produce(mixer, rx, shared.clone())?.context("stream")?;
        assert_eq!(shared.queue.len(), queued);
        assert_eq!(shared.current(), 1);
        if active {
            let first = shared.queue.pop().context("prefetch")?;
            assert_eq!((first.revision, first.first_time), (1, 0.75));
            assert_eq!(first.samples[0].music, [0.125, 0.25]);
        }
        assert!(track.window(0.0, bounds)?.frames.len() < span);
    }
    Ok(())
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
    tx.send(Change::Mix {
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
    tx.send(Change::Mix {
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
    // Build an independent mix for each step of the two-millisecond fade. The final
    // sample and the rest of the prefetch must exactly match the requested levels.
    const FADE: usize = 89;
    for i in 1..FADE {
        let gain = |target| 1.0 - (1.0 - target) * i as f32 / FADE as f32;
        let during = Controls {
            music: gain(after.music),
            hits: gain(after.hits),
            guide: gain(after.guide),
            ..before
        };
        reference.update_mix(Plan::new(&player, during))?;
        reference.render(&mut expected[LEAD + i - 1..LEAD + i])?;
    }
    let exact = LEAD + FADE - 1;
    reference.update_mix(plan)?;
    reference.render(&mut expected[exact..])?;
    for (i, (out, pair)) in output.iter().zip(&expected).enumerate() {
        let tolerance = if (LEAD..exact).contains(&i) { 2.0e-7 } else { 0.0 };
        for channel in 0..2 {
            assert!(
                (out[channel] - pair[channel]).abs() <= tolerance,
                "frame {i}: got {out:?}, expected {pair:?}"
            );
        }
    }
    assert!((reader.shared.through() - frames as f64 / f64::from(RATE)).abs() < 1.0e-9);
    assert_eq!(reader.shared.current(), 1);
    assert_eq!(reader.shared.underruns().total(), 0);
    Ok(())
}

#[test]
fn faders_smooth_prefetched_music_hits_and_guide_from_the_next_callback() -> Result<()> {
    buffered_levels(Controls {
        music: 0.25,
        hits: 0.0,
        guide: 0.5,
        ..Default::default()
    })
}

#[test]
fn muting_all_layers_reaches_exact_silence_after_two_milliseconds() -> Result<()> {
    buffered_levels(Controls {
        music: 0.0,
        hits: 0.0,
        guide: 0.0,
        ..Default::default()
    })
}

#[test]
fn a_fade_spans_callbacks_and_blocks_and_reverses_from_the_last_sample() {
    let mut output = reader_at(2, 48_000);
    for i in 0..2 {
        push(&output.shared, 1, f64::from(i) * FRAMES as f64 / 48_000.0, [0.5, -0.25]);
    }
    let mut initial = [[0.0_f32; 2]; FRAMES - 7];
    output.fill(initial.as_flattened_mut(), 0.0);
    assert!(initial.iter().all(|&frame| frame == [0.5, -0.25]));
    output.shared.faders.publish(Controls {
        music: 0.0,
        ..Default::default()
    });
    let mut fade = [[0.0_f32; 2]; 48];
    let start = initial.len() as f64 / 48_000.0;
    output.fill(fade[..16].as_flattened_mut(), start);
    output.fill::<f32>(&mut [], start);
    output.fill(fade[16..].as_flattened_mut(), start + 16.0 / 48_000.0);
    for (i, [left, right]) in fade.into_iter().enumerate() {
        let gain = 1.0 - (i + 1) as f32 / 96.0;
        assert!((left - 0.5 * gain).abs() < 1.0e-7, "step {i}: {left}");
        assert_eq!(right, -left * 0.5);
    }
    output.shared.faders.publish(Controls {
        music: 1.0,
        ..Default::default()
    });
    let mut rising = [[0.0_f32; 2]; 99];
    output.fill(rising.as_flattened_mut(), start + 48.0 / 48_000.0);
    for (i, [left, right]) in rising.into_iter().enumerate() {
        let gain = 0.5 + (i + 1).min(96) as f32 / 192.0;
        assert!((left - 0.5 * gain).abs() < 1.0e-7);
        assert_eq!(right, -left * 0.5);
    }
    assert_eq!(&rising[95..], &[[0.5, -0.25]; 4]);
    assert_eq!(output.shared.underruns().total(), 0);
}

#[test]
fn a_seek_discards_an_unfinished_fade_and_starts_at_the_new_target() {
    let mut output = reader_at(1, 48_000);
    push(&output.shared, 1, 0.0, [1.0; 2]);
    let mut samples = [0.0_f32; 24];
    output.fill(&mut samples, 0.0);
    output.shared.faders.publish(Controls {
        music: 0.0,
        ..Default::default()
    });
    output.fill(&mut samples, 0.0005);
    assert_eq!(samples[23], 0.75);
    output.shared.revision.store(2, Ordering::Release);
    push(&output.shared, 2, 0.5, [0.5; 2]);
    output.shared.faders.publish(Controls {
        music: 0.5,
        ..Default::default()
    });
    output.fill(&mut samples, 1.0);
    assert_eq!(samples, [0.25; 24]);
}

#[test]
fn unmuting_starts_the_fade_only_when_the_layer_was_rendered() {
    let mut output = reader_at(1, 48_000);
    let off = Controls {
        music: 0.0,
        ..Default::default()
    };
    output.shared.faders.publish(off);
    assert!(
        output
            .shared
            .queue
            .push(Block {
                revision: 1,
                first_time: 0.0,
                levels: off,
                samples: [Layers::default(); FRAMES],
                is_last: false,
            })
            .is_ok()
    );
    let mut initial = [1.0_f32; 8];
    output.fill(&mut initial, 0.0);
    assert_eq!(initial, [0.0; 8]);
    output.shared.faders.publish(Controls { music: 1.0, ..off });
    push(&output.shared, 1, FRAMES as f64 / 48_000.0, [1.0; 2]);
    let mut samples = [1.0_f32; FRAMES - 8 + 100];
    output.fill(&mut samples, 8.0 / 48_000.0);
    assert_eq!(&samples[..FRAMES - 8], &[0.0; FRAMES - 8]);
    for (i, &level) in samples[FRAMES - 8..].iter().enumerate() {
        assert!(
            (level - (i + 1).min(96) as f32 / 96.0).abs() < 1.0e-7,
            "step {i}: {level}"
        );
    }
}

#[test]
fn an_unavailable_snapshot_keeps_the_previous_levels_only_until_a_seek() {
    let mut output = reader(2);
    push(&output.shared, 1, 0.0, [0.5, -0.25]);
    output.shared.faders.publish(Controls {
        music: 0.5,
        ..Default::default()
    });
    let mut samples = [0.0_f32; 2];
    output.fill(&mut samples, 0.0);
    assert_eq!(samples, [0.25, -0.125]);
    // Simulate a writer in progress by removing the published snapshot.
    Arc::get_mut(&mut output.shared).unwrap().faders = Faders::default();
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
fn moving_one_fader_does_not_restart_the_other_two() {
    let rendered = Controls {
        music: 1.0,
        hits: 1.0,
        guide: 0.5,
        ..Default::default()
    };
    let mut ramps = Ramps::new(96_000);
    ramps.prepare(rendered, rendered, true);
    assert_eq!(ramps.advance(), rendered);
    let first = Controls {
        music: 0.0,
        hits: 0.0,
        guide: 1.0,
        ..rendered
    };
    ramps.prepare(first, rendered, false);
    for _ in 0..48 {
        ramps.advance();
    }
    let second = Controls { music: 0.5, ..first };
    ramps.prepare(second, rendered, false);
    for _ in 48..191 {
        ramps.advance();
    }
    assert_eq!(
        ramps.advance(),
        Controls {
            music: 0.5625,
            ..second
        }
    );
    for _ in 1..48 {
        ramps.advance();
    }
    assert_eq!(ramps.advance(), second);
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
    tx.send(Change::Mix {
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
    tx.send(Change::Mix {
        revision: 1,
        plan,
        restart: None,
    })?;
    drop(tx);
    let error = produce(Mixer::new(None, 8192)?, rx, reader.shared.clone())
        .err()
        .context("invalid update was accepted")?;
    assert!(error.to_string().contains("invalid volume"));
    assert_eq!(reader.shared.faders.read(), Some(before));
    Ok(())
}
