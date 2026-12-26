//! Desktop media decoding, seeking and output timing without requiring a sound device.

#![cfg(all(feature = "desktop", not(target_arch = "wasm32")))]

#[cfg(target_os = "linux")]
#[path = "audio/linux.rs"]
mod linux;

#[path = "audio/timing.rs"]
mod timing;

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use urg_audio::loading::Strategy;
use urg_audio::stretch::Stereo;
use urg_client::Player;
use urg_client::audio::{Controls, Mixer, Plan, Track};

fn unary() -> Result<Arc<[u8]>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/songs/unary/Unary.adx");
    let player = Player::read(&std::fs::read(path)?, None, Some("remaster"))?;
    let source = player.source();
    let music = source.media_paths(Some(player.id()))?.music.context("music")?;
    Ok(Arc::from(source.file_bytes(music).context("included track")?))
}

fn excerpt(track: &mut Track, at: f64) -> Result<Vec<Stereo>> {
    let rate = track.rate().get() as usize;
    let window = track.window(at, 0.0..f64::INFINITY)?;
    assert!(window.frames.len() < rate * 2);
    let offset = (at * rate as f64) as usize - window.first;
    let block = &window.frames[offset..offset + 1024];
    assert!(block.iter().any(|s| s[0].abs() > 0.003));
    Ok(block.to_vec())
}

#[test]
fn unary_seeks_match_the_signal_across_different_decode_windows() -> Result<()> {
    let mut track = Track::open(unary()?)?;
    assert_eq!(track.strategy(), Strategy::Stream);
    assert!(track.duration().is_some_and(|d| (155.0..180.0).contains(&d)));
    let first = excerpt(&mut track, 5.75)?;
    let middle = excerpt(&mut track, 68.25)?;
    let last = excerpt(&mut track, 145.125)?;
    assert_ne!(first, middle);
    assert_ne!(middle, last);
    for (at, expected) in [(68.25, middle), (5.75, first), (145.125, last)] {
        for i in (0..=5).rev() {
            track.window(at - 0.2 * f64::from(i), 0.0..f64::INFINITY)?;
        }
        let actual = excerpt(&mut track, at)?;
        let error = actual
            .iter()
            .flatten()
            .zip(expected.iter().flatten())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(error < 1e-5, "{at} differs by {error}");
    }
    let rate = track.rate().get() as usize;
    let window = track.window(4.5, 4.5..4.625)?;
    assert_eq!(window.first, (rate * 9).div_ceil(2));
    assert_eq!(window.frames.len(), (rate * 37).div_ceil(8) - window.first);
    assert!(track.window(-1.0, -1.0..2.0)?.frames.is_empty());
    assert!(track.window(200.0, 0.0..f64::INFINITY)?.frames.is_empty());
    Ok(())
}

fn wave(count: u32) -> Vec<u8> {
    let mut data = b"RIFF".to_vec();
    data.extend_from_slice(&(36 + count * 2).to_le_bytes());
    data.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    data.extend_from_slice(&8000u32.to_le_bytes());
    data.extend_from_slice(&16000u32.to_le_bytes());
    data.extend_from_slice(b"\x02\0\x10\0data");
    data.extend_from_slice(&(count * 2).to_le_bytes());
    for i in 0..count {
        data.extend_from_slice(&((i % 8192) as i16).to_le_bytes());
    }
    data
}

#[test]
fn short_mono_is_held_in_memory_and_long_pcm_streams_with_sample_accurate_seeks() -> Result<()> {
    for (count, strategy) in [(8000, Strategy::Decode), (240000, Strategy::Stream)] {
        let mut track = Track::open(wave(count).into())?;
        assert_eq!(track.strategy(), strategy);
        assert_eq!(track.duration(), Some(f64::from(count) / 8000.0));
        for i in [count - 2, count / 3, 0, 2001, count - 1, count, count / 2] {
            let window = track.window(f64::from(i) / 8000.0, 0.0..f64::INFINITY)?;
            if i == count {
                assert!(window.frames.is_empty());
            } else {
                assert_eq!(
                    window.frames[i as usize - window.first],
                    [(i % 8192) as f32 / 32768.0; 2]
                );
            }
        }
    }
    assert!(Track::open(wave(0).into()).is_err());
    assert!(Track::open(Arc::from(&b"invalid"[..])).is_err());
    Ok(())
}

fn preview() -> Result<Player> {
    Ok(Player::read(
        b"&first=0\n&inote_5=(120){4}1h[4:2],2,3,4,E\n",
        None,
        None,
    )?)
}

#[test]
fn a_loop_in_the_middle_of_an_output_buffer_has_no_samples_beyond_b() -> Result<()> {
    let mut player = preview()?;
    player.seek(0.0, 0.5)?;
    player.set_loop(0.0, Some((0.5, 0.625)))?;
    player.play(0.0);
    let track = Track::open(wave(8000).into())?;
    let mut mixer = Mixer::new(Some(track), 8000)?;
    let controls = Controls {
        music: 1.0,
        hits: 0.0,
        ..Default::default()
    };
    let mut plan = Plan::new(&player, controls);
    mixer.apply(plan.clone(), 0.0)?;
    let mut data = vec![[0.0; 2]; 2183];
    for chunk in data.chunks_mut(127) {
        mixer.render(chunk)?;
    }
    for (i, frame) in data.iter().enumerate() {
        let expected = (4000 + i % 1000) as f32 / 32768.0;
        assert!((frame[0] - expected).abs() < 1e-6, "frame {i}: {frame:?}");
        assert_eq!(frame[0], frame[1]);
    }
    assert_eq!(mixer.next_time(), Some(2183.0 / 8000.0));
    player.pause(1.0);
    plan.update(&player, controls);
    mixer.apply(plan, 1.0)?;
    mixer.render(&mut data)?;
    assert_eq!(mixer.next_time(), None);
    assert!(data.iter().all(|s| s == &[0.0, 0.0]));
    Ok(())
}

#[test]
fn hits_follow_onsets_and_the_guide_works_without_autoplay_or_music() -> Result<()> {
    let mut player = preview()?;
    let mut mixer = Mixer::new(None, 8000)?;
    let settings = Controls::default();
    let cues = player.view().cues();
    assert_eq!(cues[0].start, 0.0);
    assert!(cues[0].judged > cues[1].start);
    player.set_rate(0.0, 2.0)?;
    player.play(0.0);
    let mut plan = Plan::new(&player, settings);
    mixer.apply(plan.clone(), 0.0)?;
    let mut data = [[0.0; 2]; 2400];
    mixer.render(&mut data)?;
    let audible = |s: &Stereo| s[0].abs() > 0.00001;
    assert!(data[..480].iter().any(audible));
    assert!(!data[480..2000].iter().any(audible));
    assert!(data[2000..].iter().any(audible));
    player.set_auto(false);
    plan.update(&player, settings);
    mixer.apply(plan.clone(), 0.0)?;
    mixer.render(&mut data)?;
    assert!(!data.iter().any(audible));
    plan.update(&player, Controls { guide: 0.5, ..settings });
    mixer.apply(plan.clone(), 0.0)?;
    mixer.render(&mut data)?;
    assert!(data[..480].iter().any(audible));
    mixer.apply(plan, 0.001)?;
    mixer.render(&mut data[..1024])?;
    assert!(!data[..1024].iter().any(audible));
    assert!(Mixer::new(None, 0).is_err());
    let bad = Plan::new(
        &player,
        Controls {
            guide: f32::NAN,
            ..settings
        },
    );
    assert!(mixer.apply(bad, 0.0).is_err());
    Ok(())
}

#[test]
fn unary_mixed_music_does_not_depend_on_device_buffer_size() -> Result<()> {
    let mut player = preview()?;
    player.set_audio_length(0.0, Some(160.0))?;
    player.seek(0.0, 68.25)?;
    player.set_rate(0.0, 0.75)?;
    player.play(0.0);
    let track = Track::open(unary()?)?;
    let mut mixer = Mixer::new(Some(track), 48000)?;
    let mut expected = vec![[0.0; 2]; 48000];
    let plan = Plan::new(&player, Controls::default());
    mixer.apply(plan.clone(), 0.0)?;
    mixer.render(&mut expected)?;
    assert!(expected.iter().flatten().all(|s| (-1.0..=1.0).contains(s)));
    assert!(expected.iter().any(|s| s[1].abs() > 0.01));
    let mut actual = vec![[0.0; 2]; expected.len()];
    mixer.apply(plan, 0.0)?;
    for chunk in actual.chunks_mut(233) {
        mixer.render(chunk)?;
    }
    let error = expected
        .iter()
        .flatten()
        .zip(actual.iter().flatten())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(
        error < 1e-5,
        "buffer size or repeated seek changed the output by {error}"
    );
    Ok(())
}

#[test]
fn cached_mixing_matches_streaming_across_chunk_and_loop_boundaries() -> Result<()> {
    let bytes: Arc<[u8]> = wave(240_000).into();
    let block_bytes = 2 * 8000 * size_of::<Stereo>();
    let small = Track::cached(bytes.clone(), block_bytes - 1)?;
    assert_eq!(small.strategy(), Strategy::Stream);
    let track = Track::cached(bytes.clone(), 4 * block_bytes)?;
    assert_eq!(track.strategy(), Strategy::Chunks);
    let mut cached = Mixer::new(Some(track), 8000)?;
    let mut streaming = Mixer::new(Some(Track::open(bytes)?), 8000)?;
    let mut player = preview()?;
    player.set_audio_length(0.0, Some(30.0))?;
    player.set_loop(0.0, Some((1.75, 4.25)))?;
    player.seek(0.0, 1.75)?;
    player.play(0.0);
    let controls = Controls {
        music: 1.0,
        hits: 0.0,
        guide: 0.0,
        ..Default::default()
    };
    for speed in [0.25, 0.75, 1.0, 1.5, 4.0] {
        player.set_rate(0.0, speed)?;
        let plan = Plan::new(&player, controls);
        cached.apply(plan.clone(), 0.0)?;
        streaming.apply(plan, 0.0)?;
        let mut expected = vec![[0.0; 2]; (48_000.0 / speed) as usize];
        let mut actual = expected.clone();
        streaming.render(&mut expected)?;
        for chunk in actual.chunks_mut(237) {
            cached.render(chunk)?;
        }
        assert!(expected.iter().any(|s| s[0].abs() > 0.01));
        let max = expected
            .iter()
            .flatten()
            .zip(actual.iter().flatten())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(max < 1e-5, "speed {speed} differs by {max}");
    }
    Ok(())
}

#[test]
fn waveform_matches_the_played_channels_and_can_be_cancelled() -> Result<()> {
    let bytes: Arc<[u8]> = wave(92001).into();
    assert!(Track::waveform(bytes.clone(), || true)?.is_none());
    let waveform = Track::waveform(bytes, || false)?.context("waveform")?;
    assert_eq!(waveform.duration(), 92001.0 / 8000.0);
    let peaks = waveform.columns(0.0, waveform.duration(), 64);
    assert!(peaks.iter().all(|p| p.max > 0.0 && p.max < 0.25 && p.min >= 0.0));
    Ok(())
}

#[test]
fn mix_updates_keep_the_same_next_sample_across_views_volume_changes_and_pitch() -> Result<()> {
    use urg_audio::speed::Pitch;
    use urg_urc::PlayfieldKind;

    let mut player = preview()?;
    player.set_rate(0.0, 0.75)?;
    player.play(4.0);
    let mut settings = Controls {
        music: 1.0,
        hits: 0.0,
        ..Default::default()
    };
    let mut mixer = Mixer::new(Some(Track::open(wave(8000).into())?), 8000)?;
    let mut reference = Mixer::new(Some(Track::open(wave(8000).into())?), 8000)?;
    for source in [&mut mixer, &mut reference] {
        source.apply(Plan::new(&player, settings), 4.0)?;
    }
    let mut expected = vec![[0.0; 2]; 8000];
    reference.render(&mut expected)?;
    mixer.render(&mut [[0.0; 2]; 1234])?;
    player.switch(PlayfieldKind::Lines)?;
    settings.music = 0.5;
    mixer.update_mix(Plan::new(&player, settings))?;
    // A paused or stale transport in an update must never alter the sample cursor.
    player.pause(4.2);
    let bad = Plan::new(
        &player,
        Controls {
            hits: -0.01,
            ..settings
        },
    );
    assert!(mixer.update_mix(bad).is_err());
    let mut actual = [[0.0; 2]; 1337];
    mixer.render(&mut actual)?;
    for (sample, original) in actual.iter().zip(&expected[1234..]) {
        assert_eq!(sample, &original.map(|s| s * 0.5));
    }
    settings.pitch = Pitch::FollowSpeed;
    mixer.update_mix(Plan::new(&player, settings))?;
    assert_eq!(mixer.next_time(), Some(4.0 + 2571.0 / 8000.0));
    mixer.render(&mut actual)?;
    assert_eq!(mixer.next_time(), Some(4.0 + 3908.0 / 8000.0));
    assert!(actual.iter().all(|s| s[0] > 0.0));
    Ok(())
}

#[test]
fn changing_hits_does_not_restart_a_tone_or_replay_a_skipped_onset() -> Result<()> {
    let mut player = preview()?;
    let mut mixer = Mixer::new(None, 8000)?;
    player.play(0.0);
    mixer.apply(Plan::new(&player, Controls::default()), 0.0)?;
    let mut data = [[0.0; 2]; 80];
    mixer.render(&mut data)?;
    assert!(data.iter().any(|s| s[0] != 0.0));
    player.set_auto(false);
    mixer.update_mix(Plan::new(&player, Controls::default()))?;
    mixer.render(&mut data)?;
    assert!(data.iter().all(|s| s[0] == 0.0));
    player.set_auto(true);
    mixer.apply(Plan::new(&player, Controls::default()), 0.501)?;
    mixer.update_mix(Plan::new(&player, Controls::default()))?;
    mixer.render(&mut data)?;
    assert!(data.iter().all(|s| s[0] == 0.0));
    Ok(())
}

#[test]
fn calibration_clicks_use_the_device_clock_and_stop_without_a_chart() -> Result<()> {
    use urg_client::calibration::pattern;

    let start = 123.25;
    assert!(Plan::calibration(f64::NAN, 1.0).is_err());
    assert!(Plan::calibration(start, -0.1).is_err());
    for (rate, block) in [(44_100, 311), (48_000, 1024)] {
        let mut mixer = Mixer::new(None, rate)?;
        mixer.apply(Plan::calibration(start, 0.5)?, start)?;
        let mut frames = vec![[0.0; 2]; ((pattern().duration + 0.1) * f64::from(rate)) as usize];
        for chunk in frames.chunks_mut(block) {
            mixer.render(chunk)?;
        }
        assert!(mixer.next_time().is_none());
        let mut peaks = Vec::new();
        let mut last = None;
        for (index, [left, right]) in frames.iter().copied().enumerate() {
            assert_eq!(left, right);
            if left.abs() > 1e-5 {
                let at = index as f64 / f64::from(rate);
                if last.is_none_or(|previous| at - previous > 0.1) {
                    peaks.push(at);
                }
                last = Some(at);
            }
        }
        assert_eq!(peaks.len(), pattern().beats.len());
        for (time, beat) in peaks.into_iter().zip(pattern().beats) {
            assert!((0.0..0.001).contains(&(time - beat)));
        }
    }
    Ok(())
}
