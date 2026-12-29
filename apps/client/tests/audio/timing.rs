//! Per-output timing on the real desktop mixer without opening or changing a system device.

use super::*;
use urg_audio::devices::Profile;

const HZ: u32 = 8_000;

/// Give one native layout a note at 0.5 seconds and leave the other silent.
fn dual_view() -> Result<Player> {
    use urg_converter::Options;
    use urg_urc::PlayfieldKind::Lines;
    use urg_wasm::Chart;

    let (source, _) = Chart::read(b"&first=0\n&inote_5=(120){4},1,,E\n", None)?.convert(Lines, &Options::default())?;
    let mut document = source.document().clone();
    let lines = document.charts[0].lines.as_mut().context("native lines")?;
    for line in &mut lines.lines {
        line.notes.clear();
    }
    let mut player = Player::open(Chart::from_document(document), None)?;
    player.seek(0.0, 0.25)?;
    player.set_loop(0.0, Some((0.25, 0.75)))?;
    player.play(0.0);
    Ok(player)
}

#[test]
fn a_view_change_finishes_playing_tones_and_never_sounds_past_notes() -> Result<()> {
    use urg_urc::PlayfieldKind::{Lines, Ring};

    for offset in [0.0, 0.03125, -0.03125] {
        let mut player = dual_view()?;
        let gains = (1.0, 0.0);
        let reference = render(plan(&player, gains, offset)?, 12_000, 97)?;
        let first = onset(&reference).context("audible ring")?;
        let mut mixer = Mixer::new(None, HZ)?;
        mixer.apply(plan(&player, gains, offset)?, 0.0)?;
        let mut actual = vec![[0.0; 2]; reference.len()];
        let mut done = 0;
        // Change layouts inside the tone, visit both again before it fades, then switch back
        // just after a note which was absent from the silent layout on the second lap.
        for (stop, field) in [
            (first + 48, Lines),
            (first + 64, Ring),
            (first + 87, Lines),
            (first + 4048, Ring),
        ] {
            mixer.render(&mut actual[done..stop])?;
            done = stop;
            if let Some(request) = player.begin_switch(field) {
                assert!(player.finish_switch(request.prepare()?));
            }
            assert_eq!(player.view().field(), field);
            mixer.update_mix(plan(&player, gains, offset)?)?;
            assert_eq!(mixer.next_time(), Some(stop as f64 / f64::from(HZ)));
        }
        mixer.render(&mut actual[done..])?;
        assert_eq!(actual[..4000].iter().zip(&reference).position(|(a, b)| a != b), None);
        assert_eq!(onset(&actual[4000..8000]), None);
        assert_eq!(
            actual[8000..].iter().zip(&reference[8000..]).position(|(a, b)| a != b),
            None
        );
    }
    Ok(())
}

#[test]
fn a_view_change_does_not_join_the_middle_of_a_hit_or_replay_a_compensated_onset() -> Result<()> {
    use urg_urc::PlayfieldKind::{Lines, Ring};

    let mut player = dual_view()?;
    player.switch(Lines)?;
    let mut mixer = Mixer::new(None, HZ)?;
    let gains = (1.0, 1.0);
    let delay = 0.03125;
    mixer.apply(plan(&player, gains, delay)?, 0.0)?;
    // The hit would have started at sample 1750. The guide is due at sample 2000.
    mixer.render(&mut [[0.0; 2]; 1800])?;
    player.switch(Ring)?;
    mixer.update_mix(plan(&player, gains, delay)?)?;
    let mut output = [[0.0; 2]; 800];
    mixer.render(&mut output)?;
    assert_eq!(onset(&output), Some(201));
    let guide = render(plan(&player, (0.0, 1.0), delay)?, 2600, 103)?;
    assert_eq!(output, guide[1800..]);
    Ok(())
}

#[test]
fn a_view_change_at_the_first_sample_uses_the_new_view_and_discards_the_old_lap() -> Result<()> {
    use urg_urc::PlayfieldKind::{Lines, Ring};

    let mut player = dual_view()?;
    player.set_loop(0.0, Some((0.5, 0.53125)))?;
    player.seek(0.0, 0.5)?;
    player.switch(Lines)?;
    let mut mixer = Mixer::new(None, HZ)?;
    let gains = (1.0, 0.0);
    mixer.apply(plan(&player, gains, 0.0)?, 0.0)?;
    let mut data = [[0.0; 2]; 750];
    mixer.render(&mut data[..250])?;
    player.switch(Ring)?;
    mixer.update_mix(plan(&player, gains, 0.0)?)?;
    mixer.render(&mut data[250..266])?;
    player.switch(Lines)?;
    mixer.update_mix(plan(&player, gains, 0.0)?)?;
    mixer.render(&mut data[266..])?;
    assert_eq!(onset(&data), Some(251));
    assert!(data[375][0].abs() > 1e-6);
    assert_eq!(onset(&data[500..]), None);
    Ok(())
}

#[test]
fn a_view_change_only_carries_the_layers_that_sounded_before_the_change() -> Result<()> {
    use urg_urc::PlayfieldKind::Lines;

    for gains in [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0)] {
        let mut player = dual_view()?;
        let mut mixer = Mixer::new(None, HZ)?;
        let initial = plan(&player, gains, 0.0)?;
        let reference = render(initial.clone(), 2600, 104)?;
        mixer.apply(initial, 0.0)?;
        mixer.render(&mut [[0.0; 2]; 2048])?;
        player.switch(Lines)?;
        mixer.update_mix(plan(&player, (1.0, 1.0), 0.0)?)?;
        let mut actual = [[0.0; 2]; 552];
        mixer.render(&mut actual)?;
        assert!(actual == reference[2048..], "old gains {gains:?}");
    }
    Ok(())
}

fn plan(player: &Player, gain: (f32, f32), delay: f64) -> Result<Plan> {
    let mut plan = Plan::new(
        player,
        Controls {
            music: 0.0,
            hits: gain.0,
            guide: gain.1,
            ..Controls::default()
        },
    );
    plan.set_output_profile(Profile {
        hitsound_offset: delay,
        ..Profile::default()
    })?;
    Ok(plan)
}

fn render(plan: Plan, length: usize, block: usize) -> Result<Vec<Stereo>> {
    let mut mixer = Mixer::new(None, HZ)?;
    mixer.apply(plan, 0.0)?;
    let mut data = vec![[0.0; 2]; length];
    for chunk in data.chunks_mut(block) {
        mixer.render(chunk)?;
    }
    Ok(data)
}

fn onset(data: &[Stereo]) -> Option<usize> {
    data.iter().position(|s| s[0].abs() > 1e-6)
}

#[test]
fn only_the_hits_move_by_wall_clock_samples_at_any_speed() -> Result<()> {
    for speed in [0.5, 1.0, 2.0, 4.0] {
        let mut player = preview()?;
        player.seek(0.0, 0.125)?;
        player.set_rate(0.0, speed)?;
        player.play(0.0);
        let expected = (3000.0 / speed) as usize;
        let length = expected + 600;
        let reference = render(plan(&player, (0.0, 1.0), 0.0)?, length, 257)?;
        // The first sample of each tone is a zero crossing.
        assert_eq!(onset(&reference), Some(expected + 1));
        for delta in [-250_i32, 0, 250] {
            let delay = f64::from(delta) / f64::from(HZ);
            let hits = render(plan(&player, (1.0, 0.0), delay)?, length, 73)?;
            assert_eq!(onset(&hits), Some((expected as i32 - delta + 1) as usize));
            let guide = render(plan(&player, (0.0, 1.0), delay)?, length, 128)?;
            assert_eq!(guide, reference);
            let both = render(plan(&player, (1.0, 1.0), delay)?, length, 83)?;
            for ((hit, tick), mixed) in hits.iter().zip(&reference).zip(both) {
                assert_eq!(mixed[0], hit[0] + tick[0]);
            }
        }
    }
    Ok(())
}

#[test]
fn only_in_range_onsets_can_sound_and_boundary_notes_are_not_lost() -> Result<()> {
    let mut player = preview()?;
    // The notes at 0 and 1 second are outside this interval even if shifted into it.
    player.seek(0.0, 0.25)?;
    player.set_loop(0.0, Some((0.25, 0.75)))?;
    player.play(0.0);
    let plain = render(plan(&player, (1.0, 0.0), 0.0)?, 13_018, 271)?;
    assert_eq!(onset(&plain), Some(2001));
    for delay in [0.375, -0.375] {
        let samples = render(plan(&player, (1.0, 0.0), delay)?, 13_018, 129)?;
        assert_eq!(samples, plain);
    }
    // Start just before a note whose corrected onset would precede the seek. On later laps it fits.
    player.seek(0.0, 0.46875)?;
    let shifted = plan(&player, (1.0, 0.0), 0.125)?;
    let frames = render(shifted.clone(), 12_000, 101)?;
    assert_eq!(frames, render(shifted, 12_000, 12_000)?);
    assert_eq!(onset(&frames), Some(251));
    for lap in frames[2250..].as_chunks::<4000>().0 {
        assert_eq!(onset(lap), Some(1001));
        assert!(onset(&lap[1500..]).is_none());
    }
    // A seek beyond B opts out of this loop. The note at 1.5 s can still sound early.
    player.seek(0.0, 1.125)?;
    let after = render(plan(&player, (1.0, 0.0), 0.125)?, 2600, 256)?;
    assert_eq!(onset(&after), Some(2001));
    Ok(())
}

#[test]
fn enabling_auto_or_guide_on_a_shared_plan_does_not_join_a_missed_tone() -> Result<()> {
    let both = Controls {
        music: 0.0,
        hits: 1.0,
        guide: 1.0,
        ..Controls::default()
    };
    for shift in [-250, 0, 250] {
        let delay = f64::from(shift) / f64::from(HZ);
        let mut player = dual_view()?;
        let reference = render(plan(&player, (1.0, 1.0), delay)?, 8000, 97)?;
        for (enable_auto, onset) in [(true, (2000 - shift) as usize), (false, 2000)] {
            player.set_auto(!enable_auto);
            let before = plan(&player, (1.0, if enable_auto { 1.0 } else { 0.0 }), delay)?;
            let original = render(before.clone(), 4000, 127)?;
            player.set_auto(true);
            for at in [onset, onset + 48] {
                let mut mixer = Mixer::new(None, HZ)?;
                let mut shared = before.clone();
                mixer.apply(shared.clone(), 0.0)?;
                let mut actual = vec![[0.0; 2]; reference.len()];
                mixer.render(&mut actual[..at])?;
                // The desktop reuses the same cue list for both controls.
                shared.update(&player, both);
                mixer.update_mix(shared)?;
                mixer.render(&mut actual[at..])?;
                let mut expected = reference.clone();
                if at > onset {
                    expected[..4000].copy_from_slice(&original);
                }
                let wrong = actual.iter().zip(expected).position(|(a, b)| *a != b);
                assert_eq!(wrong, None, "enable auto {enable_auto}, shift {shift}, at {at}");
                assert_eq!(mixer.next_time(), Some(1.0));
            }
        }
    }
    Ok(())
}

#[test]
fn invalid_settings_and_live_gain_changes_do_not_retime_the_transport() -> Result<()> {
    let mut player = preview()?;
    player.seek(0.0, 0.125)?;
    player.play(0.0);
    let mut initial = plan(&player, (1.0, 0.0), 0.125)?;
    for bad in [
        Profile {
            max_voices: 0,
            ..Profile::default()
        },
        Profile {
            hitsound_offset: f64::NAN,
            ..Profile::default()
        },
    ] {
        assert!(initial.set_output_profile(bad).is_err());
    }
    let mut mixer = Mixer::new(None, HZ)?;
    mixer.apply(initial.clone(), 0.0)?;
    let mut data = vec![[0.0; 2]; 3500];
    mixer.render(&mut data[..250])?;
    initial.update(
        &player,
        Controls {
            hits: 0.0,
            guide: 1.0,
            ..Controls::default()
        },
    );
    mixer.update_mix(initial.clone())?;
    mixer.render(&mut data[250..500])?;
    initial.update(
        &player,
        Controls {
            hits: 1.0,
            guide: 1.0,
            ..Controls::default()
        },
    );
    mixer.update_mix(initial)?;
    mixer.render(&mut data[500..])?;
    assert_eq!(onset(&data), Some(2001));
    assert_eq!(onset(&data[2500..]), Some(501));
    assert_eq!(mixer.next_time(), Some(3500.0 / 8000.0));
    Ok(())
}

#[test]
fn one_voice_keeps_the_latest_hit_and_common_latency_does_not_rewrite_pcm() -> Result<()> {
    let mut player = Player::read(b"&first=0\n&inote_5=(120){64}1,2,,,,E\n", None, None)?;
    player.play(0.0);
    let mut plan = plan(&player, (1.0, 0.0), 0.0)?;
    let chord = render(plan.clone(), 740, 11)?;
    plan.set_output_profile(Profile {
        audio_offset: 0.3,
        ..Profile::default()
    })?;
    assert_eq!(chord, render(plan.clone(), 740, 43)?);
    plan.set_output_profile(Profile {
        max_voices: 1,
        ..Profile::default()
    })?;
    let single = render(plan, 740, 23)?;
    assert_eq!(single[..250], chord[..250]);
    assert_ne!(single[250..480], chord[250..480]);
    assert_eq!(single[250..500], single[..250]);
    assert_eq!(single[480..], chord[480..]);
    Ok(())
}

#[test]
fn a_cue_on_b_is_not_pulled_into_the_loop_and_calibration_uses_raw_tones() -> Result<()> {
    let mut player = preview()?;
    player.seek(0.0, 0.25)?;
    player.set_loop(0.0, Some((0.25, 0.5)))?;
    player.play(0.0);
    let at_end = plan(&player, (1.0, 1.0), 0.125)?;
    assert_eq!(onset(&render(at_end, 12000, 77)?), None);

    let mut trial = Plan::calibration(0.0, 0.8)?;
    let reference = render(trial.clone(), 16_000, 31)?;
    assert!(onset(&reference).is_some());
    trial.set_output_profile(Profile {
        hitsound_offset: -0.25,
        audio_offset: 0.2,
        ..Profile::default()
    })?;
    assert_eq!(reference, render(trial, 16_000, 333)?);
    Ok(())
}
