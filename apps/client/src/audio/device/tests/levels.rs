//! Exercise the producer and the device callback with a prefetched synthetic track.

use super::*;
use crate::audio::wav;

// Keep a constant stereo bed under two different synthesized cues, so changing one
// volume must preserve the other layers even inside the partly delivered block.
fn bed(rate: u32) -> Result<Track> {
    bed_frames(rate, rate)
}

fn bed_frames(rate: u32, frames: u32) -> Result<Track> {
    Track::open(wav::pcm16(rate, 2, (0..frames).flat_map(|_| [16_384, -8192])).into())
}

fn check_tail(rate: u32, start: f64, frames: usize) -> Result<()> {
    let mut input = Player::read(b"&first=0\n&inote_5=(120){4}1,2,E\n", None, None)?;
    let duration = 4.0;
    let seconds = frames as f64 / f64::from(rate);
    input.set_audio_length(start, Some(duration))?;
    input.seek(start, duration - seconds)?;
    input.play(start);
    let through = start + seconds;
    assert!(input.transport().position(through).has_ended);
    let controls = Controls {
        music: 1.0,
        hits: 0.0,
        ..Default::default()
    };
    let mut output = reader_at(2, rate);
    let mixer = Mixer::new(Some(bed_frames(rate, rate * 4)?), rate)?;
    queue_tail(&output, mixer, Plan::new(&input, controls), start)?;
    let shared = output.shared.clone();
    assert_eq!(shared.queue.len(), frames.div_ceil(FRAMES));
    let mut samples = [[1.0_f32; 2]; FRAMES * 3];
    let lead = 0.125;
    let split = 17.min(frames - 1);
    if split > 0 {
        output.fill(samples[..split].as_flattened_mut(), start + lead);
        assert_eq!(shared.ended.load(Ordering::Acquire), 0);
        assert_eq!(shared.queued_frames(), Some(frames.saturating_sub(FRAMES)));
    }
    output.fill(
        samples[split..].as_flattened_mut(),
        start + split as f64 / output.rate + lead,
    );
    assert!(samples[..frames].iter().all(|&sample| sample == [0.5, -0.25]));
    assert!(samples[frames..].iter().all(|&sample| sample == [0.0; 2]));
    assert_eq!(shared.through(), through);
    assert_eq!(shared.delivered_frames.load(Ordering::Relaxed), frames as u64);
    assert_eq!(shared.ended.load(Ordering::Acquire), 1);
    assert_eq!(shared.underruns().total(), 0);
    assert_eq!(shared.mixer_padding_frames.load(Ordering::Relaxed), 0);
    let clock = Clock::new(Some(start));
    assert_eq!(clock.delivered_at(&shared, start + lead - 0.5 / output.rate), None);
    let last = clock
        .delivered_at(&shared, through + lead - 0.5 / output.rate)
        .context("last sample")?;
    assert!(input.is_playing(last));
    assert_eq!(clock.delivered_at(&shared, through + lead), None);
    let frozen = clock.at(&shared, through + 1.0);
    assert_eq!(frozen, through);
    assert!(!input.is_playing(frozen));
    for offset in [-0.125, 0.125] {
        assert!(input.sample(last, None, offset).at < duration);
        let ended = input.sample(frozen, None, offset);
        assert_eq!((ended.at, ended.visual), (duration, duration));
    }
    input.play(frozen);
    assert_eq!(input.transport().position(frozen).position, input.start());
    let mut restart = Mixer::new(Some(bed(rate)?), rate)?;
    restart.apply(Plan::new(&input, controls), frozen)?;
    restart.render(&mut samples[..1])?;
    assert_eq!(samples[0], [0.5, -0.25]);
    Ok(())
}

#[test]
fn ending_on_a_block_boundary_never_queues_an_extra_silent_block() -> Result<()> {
    for frames in [FRAMES, FRAMES * 2] {
        check_tail(8192, 0.0, frames)?;
    }
    Ok(())
}

#[test]
fn end_padding_is_not_delivered_audio_or_an_underrun() -> Result<()> {
    for frames in [1, FRAMES - 1, FRAMES + 37, FRAMES * 2 - 1] {
        check_tail(8192, 0.0, frames)?;
    }
    Ok(())
}

#[test]
fn a_fractional_clock_at_the_last_sample_still_restarts_the_song() -> Result<()> {
    // Rounding the block timestamp and adding the last frame would fall one ULP short of the end.
    check_tail(44_100, 5.0, FRAMES + 1)?;
    check_tail(48_000, 2.0, FRAMES + 1)
}

#[test]
fn a_disconnect_at_the_tail_stops_at_the_last_audible_position() -> Result<()> {
    for lost_after in [0, 8, 9, 10] {
        let mut output = reader(1);
        let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1,2,E\n", None, None)?;
        player.set_audio_length(0.0, Some(4.0))?;
        player.seek(0.0, 4.0 - 9.0 / output.rate)?;
        player.play(0.0);
        let plan = Plan::new(&player, Controls::default());
        queue_tail(&output, Mixer::new(None, 8192)?, plan, 0.0)?;
        let lead = Duration::from_millis(125);
        output.callback(&mut [0.0_f32; FRAMES], 0.0, lead);
        let shared = &output.shared;
        let lost = lead.as_secs_f64() + f64::from(lost_after) / output.rate;
        shared.event(ErrorKind::DeviceNotAvailable, lost);
        let clock = Clock::new(Some(0.0));
        assert_eq!(clock.delivered_at(shared, lost), None);
        let at = clock.at(shared, 1.0);
        assert_eq!(at, f64::from(lost_after.min(9)) / output.rate);
        assert!(shared.check_progress(Some(0.0), 1.0).is_err());
        player.pause(at);
        let position = player.transport().position(at).position;
        assert_eq!(position == player.end(), lost_after >= 9);
        player.play(2.0);
        let resume = if lost_after < 9 { position } else { player.start() };
        assert_eq!(player.transport().position(2.0).position, resume);
    }
    Ok(())
}

#[test]
fn an_inactive_or_exhausted_plan_never_enqueues_a_zero_length_tail() -> Result<()> {
    let player = Player::read(b"&first=0\n&inote_5=(120){4}1,2,E\n", None, None)?;
    let start = crate::calibration::pattern().duration;
    for plan in [Plan::new(&player, Controls::default()), Plan::calibration(0.0, 1.0)?] {
        let mut output = reader(1);
        let shared = output.shared.clone();
        assert!(!plan.active(start));
        let (tx, rx) = channel();
        tx.send(Change::Mix {
            revision: 1,
            plan,
            restart: Some(start),
        })?;
        drop(tx);
        produce(Mixer::new(None, 8192)?, rx, shared.clone())?;
        assert!(shared.queue.is_empty());
        let mut data = [1.0_f32; FRAMES];
        output.fill(&mut data, start);
        assert_eq!(data, [0.0; FRAMES]);
        assert_eq!(shared.delay(), None);
        assert_eq!(shared.delivered_frames.load(Ordering::Relaxed), 0);
        assert_eq!(shared.underruns().total(), 0);
        assert!(shared.check_progress(None, start + 10.0).is_ok());
    }
    Ok(())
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

// Fill a precise amount of the FIFO without racing the producer between fader changes.
fn prefill(reader: &Reader, mixer: &mut Mixer, controls: Controls, blocks: usize) -> Result<()> {
    let levels = reader.shared.faders.publish(controls);
    for _ in 0..blocks {
        let first_time = mixer.next_time().context("playing")?;
        let mut samples = [Layers::default(); FRAMES];
        let tail = mixer.render_layers(&mut samples)?;
        let block = Block {
            revision: reader.shared.current(),
            first_time,
            levels,
            samples,
            tail,
        };
        assert!(reader.shared.queue.push(block).is_ok());
    }
    Ok(())
}

#[test]
fn re_enabling_a_cue_does_not_revive_a_prefetched_onset_missed_while_muted() -> Result<()> {
    const RATE: u32 = 8192;
    const LAP: usize = 2 * FRAMES;
    let seconds = |frames: usize| frames as f64 / f64::from(RATE);
    let mut player = Player::read(b"&first=0\n&inote_5=(120){4},1,E\n", None, None)?;
    // The only note starts 128 frames into each 512-frame lap.
    let start = 0.5 - seconds(128);
    player.begin_loop(0.0, start, start + seconds(LAP))?;
    player.play(0.0);
    let both = Controls {
        music: 0.5,
        hits: 1.0,
        guide: 1.0,
        ..Default::default()
    };
    for muted in [Controls { hits: 0.0, ..both }, Controls { guide: 0.0, ..both }] {
        let mut reference = Mixer::new(Some(bed(RATE)?), RATE)?;
        reference.apply(Plan::new(&player, muted), 0.0)?;
        let mut expected = [[0.0; 2]; LAP * 2];
        reference.render(&mut expected[..LAP])?;
        reference.update_mix(Plan::new(&player, both))?;
        reference.render(&mut expected[LAP..])?;

        let mut output = reader_at(2, RATE);
        let mut mixer = Mixer::new(Some(bed(RATE)?), RATE)?;
        let mut plan = Plan::new(&player, both);
        mixer.apply(plan.clone(), 0.0)?;
        prefill(&output, &mut mixer, both, 2)?;
        let mut actual = [[0.0_f32; 2]; LAP * 2];
        output.fill(actual[..32].as_flattened_mut(), 0.0);
        plan.update(&player, muted);
        mixer.update_mix(plan.clone())?;
        output.shared.faders.publish(muted);
        output.fill(actual[32..192].as_flattened_mut(), seconds(32));
        plan.update(&player, both);
        mixer.update_mix(plan)?;
        prefill(&output, &mut mixer, both, 2)?;
        output.fill(actual[192..].as_flattened_mut(), seconds(192));
        let wrong = actual.iter().zip(expected).position(|(a, b)| *a != b);
        assert_eq!(wrong, None, "{muted:?}");
        assert_eq!(output.shared.through(), seconds(2 * LAP));
        assert_eq!(output.shared.underruns().total(), 0);
    }
    Ok(())
}

#[test]
fn a_new_output_resumes_at_the_audible_pause_and_plays_only_the_next_lap() -> Result<()> {
    let mut player = Player::read(b"&first=0\n&inote_5=(120){4},1,E\n", None, None)?;
    player.begin_loop(0.0, 0.5, 0.5625)?;
    player.play(0.0);
    let on = Controls {
        music: 1.0,
        hits: 1.0,
        ..Default::default()
    };
    let off = Controls { hits: 0.0, ..on };
    let mut plan = Plan::new(&player, on);
    let mut old = reader_at(2, 8192);
    let mut mixer = Mixer::new(Some(bed(8192)?), 8192)?;
    mixer.apply(plan.clone(), 0.0)?;
    prefill(&old, &mut mixer, on, 3)?;
    old.fill(&mut [0.0_f32; 128], 0.125);
    plan.update(&player, off);
    mixer.update_mix(plan.clone())?;
    old.shared.faders.publish(off);
    old.fill(&mut [0.0_f32; 512], 0.125 + 64.0 / old.rate);
    // The old output accepted 320 frames but only 256 were audible at interruption.
    old.shared
        .event(ErrorKind::DeviceNotAvailable, 0.125 + 256.0 / old.rate);
    let heard = Clock::new(Some(0.0)).at(&old.shared, 1.0);
    player.pause(heard);
    assert_eq!(player.transport().position(1.0).position, 0.53125);

    // Transfer just the source cursor. The new clock gets its own 48 kHz sample grid and lead.
    player.play(2.0);
    player.use_sample_clock(std::num::NonZeroU32::new(48_000).context("rate")?);
    plan.update(&player, on);
    let mut resumed = Mixer::new(mixer.into_track(), 48_000)?;
    resumed.apply(plan, 2.0)?;
    let mut output = reader_at(2, 48_000);
    prefill(&output, &mut resumed, on, 7)?;
    let mut samples = [[0.0_f32; 2]; 7 * FRAMES];
    output.fill(samples.as_flattened_mut(), 2.0625);
    let at_a = Clock::new(Some(2.0)).at(&output.shared, 2.0625 + 1500.0 / output.rate);
    let head = player.transport().position(at_a);
    assert_eq!((head.position, head.laps), (0.5, 1));
    // The first sample of the new tone is a zero crossing.
    assert_eq!(samples.iter().position(|pair| *pair != [0.5, -0.25]), Some(1501));
    assert_eq!(output.shared.underruns().total(), 0);
    Ok(())
}

#[test]
fn reversing_a_cue_fade_or_starting_a_new_plan_does_not_wait_for_the_queue() {
    let faders = Faders::default();
    let mut ramps = Ramps::new(8000); // 16 frames per fade.
    let on = Controls {
        music: 1.0,
        hits: 1.0,
        guide: 1.0,
        ..Default::default()
    };
    let off = Controls {
        music: 0.0,
        hits: 0.0,
        guide: 0.0,
        ..on
    };
    let block = faders.publish(on);
    ramps.prepare(block, block, true);
    ramps.prepare(faders.publish(off), block, false);
    for _ in 0..8 {
        ramps.advance();
    }
    ramps.prepare(faders.publish(on), block, false);
    for step in 1..=16 {
        let value = ramps.advance();
        let gain = 0.5 + step as f32 / 32.0;
        assert_eq!([value.music, value.hits, value.guide], [gain; 3]);
    }

    ramps.prepare(faders.publish(off), block, false);
    for _ in 0..16 {
        ramps.advance();
    }
    // Music can fade back in on the old samples. A missed cue cannot.
    ramps.prepare(faders.publish(on), block, false);
    for step in 1..=16 {
        let value = ramps.advance();
        assert_eq!([value.music, value.hits, value.guide], [step as f32 / 16.0, 0.0, 0.0]);
    }
    let next = faders.publish(on);
    ramps.prepare(next, next, true);
    assert_eq!(ramps.advance(), on);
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
    let levels = output.shared.faders.publish(off);
    assert!(
        output
            .shared
            .queue
            .push(Block {
                revision: 1,
                first_time: 0.0,
                levels,
                samples: [Layers::default(); FRAMES],
                tail: None,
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
    let faders = Faders::default();
    let block = faders.publish(rendered);
    ramps.prepare(block, block, true);
    assert_eq!(ramps.advance(), rendered);
    let first = Controls {
        music: 0.0,
        hits: 0.0,
        guide: 1.0,
        ..rendered
    };
    ramps.prepare(faders.publish(first), block, false);
    for _ in 0..48 {
        ramps.advance();
    }
    let second = Controls { music: 0.5, ..first };
    ramps.prepare(faders.publish(second), block, false);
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
    assert_eq!(
        reader.shared.faders.read().map(|snapshot| snapshot.controls),
        Some(before)
    );
    Ok(())
}

// A mono 16-bit recording at 8192 Hz that holds `level` for `frames` frames.
fn steady(level: i16, frames: usize) -> Vec<u8> {
    wav::pcm16(8192, 1, std::iter::repeat_n(level, frames))
}

/// A falling chart at 120 BPM whose notes at 1, 2, 3 and 4 s name a file of the package, nothing, Phira's own Tap
/// sound and a second file.
fn sounding(second: Option<Vec<u8>>) -> Result<Player> {
    sounding_with_gestures(second, "", r#", "hitsound": "tap.mp3""#)
}

fn sounding_with_gestures(second: Option<Vec<u8>>, drag: &str, flick: &str) -> Result<Player> {
    let note = |kind: u8, beat: u8, sound: &str| {
        format!(
            r#"{{"type": {kind}, "startTime": [{beat}, 0, 1], "endTime": [{beat}, 0, 1], "positionX": 0, "above": 1,
            "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999, "alpha": 255{sound}}}"#
        )
    };
    let json = format!(
        r#"{{"META": {{"RPEVersion": 150, "offset": 0}}, "BPMList": [{{"bpm": 120, "startTime": [0, 0, 1]}}],
        "judgeLineList": [{{"notes": [{}, {}, {}, {}]}}]}}"#,
        note(1, 2, r#", "hitsound": "keys/a.wav""#),
        note(4, 4, drag),
        note(3, 6, flick),
        note(1, 8, r#", "hitsound": "keys/b.wav""#),
    );
    let mut chart = urg_wasm::Chart::read_as_written(json.as_bytes(), None, None, true)?;
    chart.set_file("keys/a.wav", steady(16_384, 2048))?;
    if let Some(bytes) = second {
        chart.set_file("keys/b.wav", bytes)?;
    }
    let mut player = Player::open(chart, None)?;
    player.set_audio_length(0.0, Some(5.0))?;
    Ok(player)
}

#[test]
fn retained_ring_actions_keep_named_sounds_while_converted_taps_play_their_own() -> Result<()> {
    use crate::Sound;
    use urg_converter::{
        GesturePlacement::{Convert, Key, Line},
        RingGestures,
    };
    use urg_urc::PlayfieldKind::{Lines, Ring};

    let mut player = sounding_with_gestures(
        Some(steady(-8192, 4096)),
        r#", "hitsound": "keys/b.wav""#,
        r#", "hitsound": "drag.mp3""#,
    )?;
    let cues = |player: &Player| {
        player
            .view()
            .cues()
            .iter()
            .map(|cue| (cue.start, cue.sound, cue.custom))
            .collect::<Vec<_>>()
    };
    let original = cues(&player);
    for (drags, flicks) in [
        (Key, Line),
        (Line, Key),
        (Convert, Key),
        (Line, Convert),
        (Convert, Convert),
    ] {
        player.set_ring_gestures(RingGestures { flicks, drags });
        player.switch(Ring)?;
        let tap = (Sound::Tap, None);
        let drag = if drags == Convert { tap } else { (Sound::Drag, Some(1)) };
        let flick = if flicks == Convert { tap } else { (Sound::Drag, None) };
        assert_eq!(
            cues(&player),
            [
                (1.0, Sound::Tap, None),
                (2.0, drag.0, drag.1),
                (3.0, flick.0, flick.1),
                (4.0, Sound::Tap, None)
            ]
        );
        if drags != Convert {
            assert!(player.view().clips()[1].is_some());
        }
    }
    player.switch(Lines)?;
    assert_eq!(cues(&player), original);
    Ok(())
}

#[test]
fn a_note_plays_the_packages_own_hit_sound_and_a_flick_or_drag_its_own() -> Result<()> {
    use crate::Sound;

    let player = sounding(Some(steady(-8192, 4096)))?;
    let view = player.view();
    assert_eq!(view.hitsounds(), ["keys/a.wav", "keys/b.wav"]);
    let cues: Vec<_> = view
        .cues()
        .iter()
        .map(|cue| (cue.start, cue.sound, cue.custom))
        .collect();
    assert_eq!(
        cues,
        [
            (1.0, Sound::Tap, Some(0)),
            (2.0, Sound::Drag, None),
            (3.0, Sound::Tap, None),
            (4.0, Sound::Tap, Some(1)),
        ],
        "Phira's `tap.mp3` gives a Flick the Tap sound"
    );
    assert!(view.unplayable_hitsounds().is_empty());

    let mut player = player;
    player.play(0.0);
    let controls = Controls {
        music: 0.0,
        hits: 1.0,
        guide: 0.0,
        ..Controls::default()
    };
    let mut mixer = Mixer::new(None, 8192)?;
    mixer.apply(Plan::new(&player, controls), 0.0)?;
    let mut layers = vec![Layers::default(); 8192 * 5];
    mixer.render_layers(&mut layers)?;
    let at = |seconds: f64| layers[(seconds * 8192.0) as usize].hits;
    // A file at half scale plays at the clip level for its quarter second, then stops.
    assert!((at(1.1) - 0.5 * 0.45).abs() < 1e-3, "{}", at(1.1));
    assert!((at(1.2) - 0.5 * 0.45).abs() < 1e-3);
    assert_eq!(at(1.3), 0.0);
    assert!(
        (at(4.4) + 0.25 * 0.45).abs() < 1e-3,
        "the second file, half a second long"
    );
    assert_eq!(at(4.55), 0.0);
    // The app's own Drag is softer than its Tap.
    let peak = |from: f64| {
        let first = (from * 8192.0) as usize;
        layers[first..first + 600]
            .iter()
            .map(|layer| layer.hits.abs())
            .fold(0.0, f32::max)
    };
    assert!(
        peak(2.0) > 0.0 && peak(2.0) < peak(3.0) * 0.8,
        "{} {}",
        peak(2.0),
        peak(3.0)
    );
    Ok(())
}

#[test]
fn a_hit_sound_that_cant_be_decoded_is_listed_and_its_note_plays_its_own_sound() -> Result<()> {
    let player = sounding(Some(b"not a sound".to_vec()))?;
    let view = player.view();
    assert_eq!(view.unplayable_hitsounds(), ["keys/b.wav"]);
    let mut player = player;
    player.play(0.0);
    let controls = Controls {
        music: 0.0,
        hits: 1.0,
        guide: 0.0,
        ..Controls::default()
    };
    let mut mixer = Mixer::new(None, 8192)?;
    mixer.apply(Plan::new(&player, controls), 0.0)?;
    let mut layers = vec![Layers::default(); 8192 * 5];
    mixer.render_layers(&mut layers)?;
    let first = 4 * 8192;
    let tone: Vec<_> = layers[first..first + 400].iter().map(|layer| layer.hits).collect();
    assert!(
        tone.iter().any(|level| level.abs() > 0.05),
        "the Tap sound plays in its place"
    );
    assert!(layers[first + 1000..first + 4000].iter().all(|layer| layer.hits == 0.0));

    // A file the package lacks is left out, and its note plays its own sound without a notice.
    let player = sounding(None)?;
    assert_eq!(player.view().hitsounds(), ["keys/a.wav"]);
    assert!(player.view().unplayable_hitsounds().is_empty());
    assert_eq!(player.view().cues()[3].custom, None);
    Ok(())
}

#[test]
fn a_live_sound_change_keeps_one_voice_tail_and_starts_the_new_clip_at_the_next_note() -> Result<()> {
    let mut first = sounding(Some(steady(-8192, 1024)))?;
    let mut second = sounding(Some(steady(16_384, 4096)))?;
    first.play(0.0);
    second.play(0.0);
    let controls = Controls {
        music: 0.0,
        hits: 1.0,
        guide: 0.0,
        ..Controls::default()
    };
    let mut mixer = Mixer::new(None, 8192)?;
    mixer.apply(Plan::new(&first, controls), 0.0)?;
    let mut lead = vec![Layers::default(); 8192 * 4];
    mixer.render_layers(&mut lead)?;
    let clock = mixer.next_time();
    mixer.update_mix(Plan::new(&second, controls))?;
    assert_eq!(clock, mixer.next_time());
    let mut hit = vec![Layers::default(); 512];
    mixer.render_layers(&mut hit)?;
    assert!(hit.iter().all(|layer| layer.hits > 0.20));
    mixer.update_mix(Plan::new(&first, controls))?;
    let mut tail = vec![Layers::default(); 4096];
    mixer.render_layers(&mut tail)?;
    assert!(tail[..3584].iter().all(|layer| layer.hits > 0.20));
    assert!(tail[3584..].iter().all(|layer| layer.hits == 0.0));
    Ok(())
}

#[test]
fn chart_and_skin_priority_resolves_each_hit_separately_even_after_a_decoder_failure() -> Result<()> {
    use crate::Sound;
    use crate::skins::Skin;
    use std::collections::BTreeMap;
    use urg_resources::mix::{Mix, Problem};
    use urg_resources::pack::Pack;
    use urg_resources::skin::Prefer;

    let mut player = sounding(Some(b"damaged".to_vec()))?;
    player.play(0.0);
    let info = b"hitFx: [1, 1]\nholdAtlas: [1, 1]\nholdAtlasMH: [1, 1]\n";
    let pack = Pack::from_files(vec![
        ("info.yml".into(), info.to_vec()),
        ("click.ogg".into(), steady(-16_384, 1638)),
        ("drag.ogg".into(), steady(8192, 1638)),
        ("flick.ogg".into(), b"bad".to_vec()),
    ])?;
    let mut skin = Skin::build(&Mix::whole("test"), &BTreeMap::from([("test".into(), pack)]))?;
    assert!(matches!(skin.sounds.sample(Sound::Flick), Some(Err(Problem::Invalid))));
    let controls = Controls {
        music: 0.0,
        hits: 1.0,
        guide: 0.0,
        ..Controls::default()
    };
    for (preference, first) in [(Prefer::Chart, 0.225), (Prefer::Player, -0.225)] {
        skin.sounds.prefer = preference;
        let mut mixer = Mixer::new(None, 8192)?;
        mixer.apply(Plan::with_hit_sounds(&player, controls, &skin.sounds), 0.0)?;
        let mut output = vec![Layers::default(); 8192 * 5];
        mixer.render_layers(&mut output)?;
        for (second, expected) in [(1, first), (2, 0.1125), (3, -0.225), (4, -0.225)] {
            let at = second * 8192;
            assert!(
                output[at..at + 1450].iter().all(|s| (s.hits - expected).abs() < 0.001),
                "wrong mix at {second}s for {preference:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn grouped_chords_keep_the_loudest_action_once_and_the_guide_independent() -> Result<()> {
    use urg_library::local::{HitGroup, HitLevels};
    let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1/2bx,1,2x,B1,4-8[4:2],,,,E\n", None, None)?;
    player.play(0.0);
    let controls = Controls {
        music: 0.0,
        hits: 1.0,
        guide: 1.0,
        ..Default::default()
    };
    let mut plan = Plan::new(&player, controls);
    let mut levels = HitLevels::default();
    for (group, percent) in [
        (HitGroup::Tap, 0),
        (HitGroup::Break, 50),
        (HitGroup::Ex, 200),
        (HitGroup::Touch, 25),
        (HitGroup::Slide, 0),
    ] {
        levels.set(group, Some(percent)).map_err(anyhow::Error::msg)?;
    }
    let render = |plan| -> Result<Vec<Layers>> {
        let mut mixer = Mixer::new(None, 8192)?;
        mixer.apply(plan, 0.0)?;
        let mut output = vec![Layers::default(); 8192 * 3];
        mixer.render_layers(&mut output)?;
        Ok(output)
    };
    let reference = render(plan.clone())?;
    plan.set_hit_levels(levels);
    let grouped = render(plan)?;
    assert!(grouped.iter().zip(&reference).all(|(a, b)| a.guide == b.guide));
    for (beat, gain) in [0.5, 0.0, 2.0, 0.25, 0.0, 0.0].into_iter().enumerate() {
        let start = beat * 4096;
        assert!(reference[start..start + 480].iter().any(|s| s.hits != 0.0), "{beat}");
        for i in start..start + 480 {
            if beat == 0 {
                assert_eq!(reference[i].hits, reference[i + 4096].hits, "shared Tap at {i}");
            }
            assert_eq!(grouped[i].hits, reference[i].hits * gain, "frame {i}");
        }
    }
    Ok(())
}

#[test]
fn firework_audio_is_one_voice_per_settlement_without_extra_guide_notes() -> Result<()> {
    use urg_library::local::{HitGroup, HitLevels};
    use urg_urc::PlayfieldKind::{Lines, Ring};
    let mut player = Player::read(b"&first=0\n&inote_5=(120){4}B1hf[1:1],D2f/E2f,Cf,,,,2,E\n", None, None)?;
    for field in [Ring, Lines] {
        player.switch(field)?;
        assert_eq!(player.view().firework_times(), [0.5, 1.0, 2.0]);
        let mut render = |at: f64, level: u8, offset: f64, auto: bool, solo: bool| -> Result<Vec<Layers>> {
            player.seek(0.0, at)?;
            player.play(0.0);
            player.set_auto(auto);
            let mut levels = HitLevels::default();
            for group in HitGroup::ALL {
                let gain = if group == HitGroup::Firework { level } else { 0 };
                levels.set(group, Some(gain)).map_err(anyhow::Error::msg)?;
            }
            let mut plan = Plan::new(
                &player,
                Controls {
                    hits: 1.0,
                    guide: if solo { 0.0 } else { 1.0 },
                    ..Controls::default()
                },
            );
            plan.set_output_profile(urg_audio::devices::Profile {
                hitsound_offset: offset,
                max_voices: if solo { 1 } else { urg_audio::devices::DEFAULT_VOICES },
                ..Default::default()
            })?;
            plan.set_hit_levels(levels);
            let mut mixer = Mixer::new(None, 8192)?;
            mixer.apply(plan, 0.0)?;
            let mut output = vec![Layers::default(); 8192 * 3];
            mixer.render_layers(&mut output)?;
            Ok(output)
        };
        let burst = render(0.0, 100, 0.0, true, false)?;
        let solo = render(0.0, 100, 0.0, true, true)?;
        let muted = render(0.0, 0, 0.0, true, false)?;
        let half = render(0.0, 50, 0.0, true, false)?;
        let early = render(0.0, 100, 0.125, true, false)?;
        let manual = render(0.0, 100, 0.0, false, false)?;
        assert!(muted.iter().chain(&manual).all(|s| s.hits == 0.0));
        assert!(burst[..4096].iter().all(|s| s.hits == 0.0));
        assert!(burst[4096..5000].iter().any(|s| s.hits.abs() > 0.05));
        for (i, s) in burst.iter().enumerate() {
            assert_eq!(s.hits, solo[i].hits, "solo {i}");
            assert_eq!(s.guide, manual[i].guide);
            assert_eq!(s.guide, early[i].guide);
            assert_eq!(s.hits * 0.5, half[i].hits);
            if i >= 1024 {
                assert_eq!(s.hits, early[i - 1024].hits);
            }
        }
        for i in 0..2048 {
            assert_eq!(burst[4096 + i].hits, burst[8192 + i].hits);
            assert_eq!(burst[4096 + i].hits, burst[16384 + i].hits);
            assert_eq!(burst[16384 + i].guide, 0.0);
        }
        let after = render(2.01, 100, 0.0, true, false)?;
        assert!(after.iter().all(|s| s.hits == 0.0));
    }
    Ok(())
}

#[test]
fn changing_hit_groups_fades_a_clip_and_cannot_revive_a_muted_tail() -> Result<()> {
    use urg_library::local::{HitGroup, HitLevels};
    let mut player = sounding_with_gestures(
        Some(steady(-8192, 1024)),
        r#", "hitsound": "keys/b.wav""#,
        r#", "hitsound": "tap.mp3""#,
    )?;
    player.play(0.0);
    let mut mixer = Mixer::new(None, 8192)?;
    let mut plan = Plan::new(&player, Controls::default());
    let mut levels = HitLevels::default();
    levels.set(HitGroup::Drag, Some(200)).map_err(anyhow::Error::msg)?;
    levels.set(HitGroup::Flick, Some(0)).map_err(anyhow::Error::msg)?;
    plan.set_hit_levels(levels);
    mixer.apply(plan.clone(), 0.0)?;
    let mut output = vec![Layers::default(); 8192 + 64];
    mixer.render_layers(&mut output)?;
    assert!((output[8192].hits - 0.225).abs() < 0.001);
    levels.set(HitGroup::Tap, Some(0)).map_err(anyhow::Error::msg)?;
    plan.set_hit_levels(levels);
    mixer.update_mix(plan.clone())?;
    let mut fade = [Layers::default(); 24];
    mixer.render_layers(&mut fade)?;
    assert!(fade[0].hits < 0.225 && fade[0].hits > 0.2);
    assert!(fade.windows(2).all(|pair| pair[1].hits <= pair[0].hits));
    assert_eq!(fade[16].hits, 0.0);
    levels.set(HitGroup::Tap, Some(100)).map_err(anyhow::Error::msg)?;
    plan.set_hit_levels(levels);
    mixer.update_mix(plan)?;
    let mut tail = vec![Layers::default(); 8192 * 3];
    mixer.render_layers(&mut tail)?;
    assert!(tail[..8000].iter().all(|s| s.hits == 0.0));
    assert!(
        (tail[8192].hits + 0.225).abs() < 0.001,
        "Drag uses the package clip at double level"
    );
    assert!(
        tail[15_000..20_000].iter().all(|s| s.hits == 0.0),
        "Flick names the Tap sound"
    );
    assert!(
        (tail.last().unwrap().hits + 0.1125).abs() < 0.001,
        "the next Tap still plays"
    );
    Ok(())
}

#[test]
fn audition_uses_the_hit_gain_without_the_song_guide_or_a_second_onset() -> Result<()> {
    let clip = crate::audio::Clip::decode(steady(-16384, 1024).into())?;
    assert!(Plan::audition(1.0, f32::NAN, clip.clone()).is_err());
    let (plan, duration) = Plan::audition(1.25, 0.5, clip)?;
    assert_eq!(duration, 0.125);
    let mut mixer = Mixer::new(Some(bed(8192)?), 8192)?;
    mixer.apply(plan, 1.25)?;
    let mut samples = vec![[0.0; 2]; 2048];
    mixer.render(&mut samples)?;
    assert!(samples[..1024].iter().flatten().all(|&s| (s + 0.1125).abs() < 0.001));
    assert!(samples[1024..].iter().flatten().all(|&s| s == 0.0));
    Ok(())
}

#[test]
fn a_single_touch_riser_survives_seek_rate_loops_and_cross_view_playback() -> Result<()> {
    use urg_library::local::{HitGroup, HitLevels};
    use urg_urc::PlayfieldKind::{Lines, Ring};
    let data = b"&first=0.25\n&inote_5=(120){4}B1h[1:1],Ch[1:1],,,,,,1,E\n";
    const RATE: usize = 8192;
    let mut player = Player::read(data, None, None)?;
    let render = |player: &Player, gain: u8, offset: f64| -> Result<Vec<f32>> {
        let mut levels = HitLevels::default();
        levels.set(HitGroup::Touch, Some(gain)).map_err(anyhow::Error::msg)?;
        let mut plan = Plan::new(
            player,
            Controls {
                hits: 1.0,
                ..Default::default()
            },
        );
        plan.set_hit_levels(levels);
        plan.set_output_profile(urg_audio::devices::Profile {
            hitsound_offset: offset,
            ..Default::default()
        })?;
        let mut mixer = Mixer::new(None, RATE as u32)?;
        mixer.apply(plan, 0.0)?;
        let mut output = vec![Layers::default(); RATE * 3];
        mixer.render_layers(&mut output)?;
        assert!(output.iter().all(|s| s.guide == 0.0));
        Ok(output.into_iter().map(|s| s.hits).collect())
    };
    for field in [Ring, Lines] {
        player.switch(field)?;
        player.set_loop(0.0, None)?;
        player.seek(0.0, 0.0)?;
        player.set_rate(0.0, 1.0)?;
        player.set_auto(true);
        player.play(0.0);
        assert_eq!(&*player.view().touch_holds(), &[[0.25, 2.75]]);
        let normal = render(&player, 100, 0.0)?;
        let early = render(&player, 100, 0.125)?;
        assert_eq!(&normal[RATE / 4..], &early[RATE / 8..RATE * 23 / 8]);
        assert!(normal[..RATE / 4].iter().all(|&s| s == 0.0));
        assert!(normal[RATE * 11 / 4..].iter().all(|&s| s == 0.0));
        let body = &normal[RATE..RATE * 2];
        assert!(body.chunks(256).all(|slice| slice.iter().any(|s| s.abs() > 0.03)));
        assert_eq!(body[RATE / 4..RATE / 2], body[RATE / 2..RATE * 3 / 4]);
        let half = render(&player, 50, 0.0)?;
        for i in RATE..RATE * 2 {
            assert_eq!(half[i], normal[i] * 0.5);
        }
        assert!(render(&player, 0, 0.0)?[RATE..].iter().all(|&s| s == 0.0));
        player.set_auto(false);
        assert!(render(&player, 100, 0.0)?.iter().all(|&s| s == 0.0));
        player.set_auto(true);
        player.seek(0.0, 1.0)?;
        assert_eq!(&render(&player, 100, 0.0)?[..RATE], body);
        player.set_rate(0.0, 2.0)?;
        player.seek(0.0, 1.75)?;
        assert_eq!(&render(&player, 100, 0.0)?[..RATE / 4], &body[..RATE / 4]);
        player.set_loop(0.0, Some((1.75, 2.25)))?;
        let looping = render(&player, 100, 0.0)?;
        for lap in looping.chunks(RATE / 4) {
            assert_eq!(lap, &body[..RATE / 4]);
        }
        player.pause(0.0);
        assert!(render(&player, 100, 0.0)?.iter().all(|&s| s == 0.0));
    }
    Ok(())
}
