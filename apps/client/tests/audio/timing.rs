//! Per-output timing on the real desktop mixer without opening or changing a system device.

use super::*;
use urg_audio::devices::Profile;

const HZ: u32 = 8_000;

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
