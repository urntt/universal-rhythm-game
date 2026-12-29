//! Desktop media decoding, seeking and output timing without requiring a sound device.

#![cfg(all(feature = "desktop", not(target_arch = "wasm32")))]

#[cfg(target_os = "linux")]
#[path = "audio/linux.rs"]
mod linux;

#[path = "audio/mp4.rs"]
mod mp4;

#[path = "audio/timing.rs"]
mod timing;

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use urg_audio::loading::Strategy;
use urg_audio::stretch::Stereo;
use urg_client::Player;
use urg_client::audio::{Controls, LoadStatus, Loading, Mixer, Plan, Recording, Track};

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

#[test]
fn aligned_loop_edges_include_a_and_exclude_b_at_every_loading_strategy() -> Result<()> {
    let bytes: Arc<[u8]> = wave(8000).into();
    for mut track in [
        Track::open(bytes.clone())?,
        Track::cached(bytes.clone(), 0)?,
        Track::cached(bytes, 1024 * 1024)?,
    ] {
        // At 8 kHz, multiplying 2007 / 8000 back up rounds above frame
        // 2007. A naive ceiling drops A or keeps B on the preceding loop.
        for i in 1..7999 {
            let start = f64::from(i) / 8000.0;
            let end = f64::from(i + 1) / 8000.0;
            let window = track.window(start, start..end)?;
            assert_eq!(window.first, i as usize);
            assert_eq!(window.frames, &[[i as f32 / 32768.0; 2]], "frame {i}");
        }
        let start = 2006.25 / 8000.0;
        let end = 2007.25 / 8000.0;
        let window = track.window(start, start..end)?;
        assert_eq!(window.first, 2007);
        assert_eq!(window.frames, &[[2007.0 / 32768.0; 2]]);
    }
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
fn a_fractional_loop_start_holds_the_first_in_range_sample_until_its_timestamp() -> Result<()> {
    use urg_audio::speed::Pitch;

    let mut bytes = wave(8000);
    let first = 1001;
    let span = 128;
    // Leave the ramp on both sides. Padding or mixing either neighbour breaks the constant signal.
    bytes[44 + 2 * first..44 + 2 * (first + span)]
        .as_chunks_mut::<2>()
        .0
        .fill(16384_i16.to_le_bytes());
    let bytes: Arc<[u8]> = bytes.into();
    let start = (first as f64 - 0.75) / 8000.0;
    let stop = start + span as f64 / 8000.0;
    for (rate, output, pitch) in [
        (0.25, 48_000, Pitch::Keep),
        (1.0, 8000, Pitch::FollowSpeed),
        (1.5, 44_100, Pitch::Keep),
        (2.0, 48_000, Pitch::FollowSpeed),
    ] {
        let mut player = preview()?;
        player.begin_loop(0.0, start, stop)?;
        player.set_rate(0.0, rate)?;
        player.play(0.0);
        let controls = Controls {
            music: 1.0,
            hits: 0.0,
            pitch,
            ..Default::default()
        };
        let plan = Plan::new(&player, controls);
        for track in [
            Track::open(bytes.clone())?,
            Track::cached(bytes.clone(), 0)?,
            Track::cached(bytes.clone(), 1024 * 1024)?,
        ] {
            let strategy = track.strategy();
            let mut mixer = Mixer::new(Some(track), output)?;
            mixer.apply(plan.clone(), 0.0)?;
            let count = (3.0 * (stop - start) * f64::from(output) / rate).round() as usize;
            let mut data = vec![[0.0; 2]; count];
            for block in data.chunks_mut(127) {
                mixer.render(block)?;
            }
            let silent = data.iter().filter(|s| **s == [0.0; 2]).count();
            let wrong = data.iter().position(|s| *s != [0.5; 2]);
            assert_eq!(wrong, None, "{strategy:?} {output} Hz at {rate}x, {silent} silent");
        }
    }
    Ok(())
}

#[test]
fn fractional_loop_edges_preserve_the_sample_grid_and_empty_ranges_stay_silent() -> Result<()> {
    let mut player = preview()?;
    let mut mixer = Mixer::new(Some(Track::open(wave(8000).into())?), 32_000)?;
    let controls = Controls {
        music: 1.0,
        hits: 0.0,
        ..Default::default()
    };
    let mut render = |a: f64, b: f64| -> Result<_> {
        player.begin_loop(0.0, a / 8000.0, b / 8000.0)?;
        player.play(0.0);
        mixer.apply(Plan::new(&player, controls), 0.0)?;
        let mut data = [[0.0; 2]; 24];
        mixer.render(&mut data)?;
        Ok(data)
    };
    // The first and last partial frame periods must not move the intervening samples.
    for (i, frame) in render(1000.25, 1003.25)?.into_iter().enumerate() {
        let at = 1000.25 + (i % 12) as f32 / 4.0;
        assert_eq!(frame, [at.clamp(1001.0, 1003.0) / 32768.0; 2], "frame {i}");
    }
    for a in [1000.25, 7999.25, 8000.25] {
        assert_eq!(render(a, a + 0.5)?, [[0.0; 2]; 24]);
    }
    Ok(())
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
fn a_loop_with_decimal_endpoints_repeats_the_exact_frame_sequence() -> Result<()> {
    let start = 1001.0 / 8000.0;
    let end = 2007.0 / 8000.0;
    let controls = Controls {
        music: 1.0,
        hits: 0.0,
        pitch: urg_audio::speed::Pitch::FollowSpeed,
        ..Default::default()
    };
    for (speed, output, since) in [
        (1.0, 8000, 0.0),
        (0.5, 44100, 12345.125),
        (1.25, 11025, 37.5),
        (2.0, 48000, 123.4),
        (4.0, 8000, 0.0),
    ] {
        // One note at A and one just before B make a stale visual position observable in the score.
        let mut player = Player::read(b"&first=0.125125\n&inote_5=(480){4}1,2,3,4,E\n", None, None)?;
        player.seek(since, start)?;
        player.set_loop(since, Some((start, end)))?;
        player.set_rate(since, speed)?;
        player.play(since);
        player.use_sample_clock(std::num::NonZeroU32::new(output).context("sample rate")?);
        let track = Track::open(wave(8000).into())?;
        let mut mixer = Mixer::new(Some(track), output)?;
        mixer.apply(Plan::new(&player, controls), since)?;
        // Compute the reference in integer units so it cannot pick up the
        // same rounding error as the transport. B is excluded even when
        // resampling halfway through the last source frame.
        let span = 1006 * output as usize;
        let step = (speed * 8000.0) as usize;
        let mut data = vec![[0.0; 2]; span * 32 / step + 1];
        for chunk in data.chunks_mut(127) {
            mixer.render(chunk)?;
        }
        for (i, frame) in data.iter().enumerate() {
            let offset = (i * step % span) as f64 / f64::from(output);
            let expected = (1001.0 + offset.min(1005.0)) as f32 / 32768.0;
            assert!(
                (frame[0] - expected).abs() < 1e-6,
                "speed {speed}, frame {i}: {frame:?}"
            );
            let at = since + i as f64 / f64::from(output);
            let head = player.transport().position(at);
            assert_eq!(head.laps, (i * step / span) as u64, "speed {speed}, frame {i}");
            if (i * step).is_multiple_of(span) {
                let sample = player.sample(at, None, 0.0);
                assert_eq!((sample.at, sample.visual), (start, start));
                assert_eq!(player.view().demo().at(sample.visual).combo, 1);
                assert_eq!(player.frame(at), player.frame_at(start));
            }
        }
    }
    Ok(())
}

#[test]
fn pitch_preserving_loops_repeat_the_same_signal_when_the_sample_phase_repeats() -> Result<()> {
    // A sweep exposes different overlap choices that can sound identical on a steady tone.
    let mut bytes = wave(8000);
    for (i, sample) in bytes[44..].as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let t = i as f64 / 8000.0;
        let phase = std::f64::consts::TAU * (260.0 + 500.0 * t) * t;
        *sample = ((phase.sin() * 16384.0) as i16).to_le_bytes();
    }
    let bytes: Arc<[u8]> = bytes.into();
    let controls = Controls {
        music: 1.0,
        hits: 0.0,
        guide: 0.0,
        ..Default::default()
    };
    // Each period is a whole number of output frames, spanning 1, 3, 2 and 1 laps respectively.
    for (speed, output, period) in [
        (0.5, 8000, 4000),
        (1.5, 8000, 4000),
        (0.5, 11025, 11025),
        (0.75, 48000, 16000),
    ] {
        let mix = |track, since| -> Result<_> {
            let mut player = preview()?;
            player.begin_loop(since, 0.2, 0.45)?;
            player.set_rate(since, speed)?;
            player.play(since);
            let mut mixer = Mixer::new(Some(track), output)?;
            mixer.apply(Plan::new(&player, controls), since)?;
            Ok(mixer)
        };
        let mut expected = vec![[0.0; 2]; period];
        mix(Track::open(bytes.clone())?, 0.0)?.render(&mut expected)?;
        assert!(expected.iter().any(|s| s[0] > 0.4));
        for (since, block) in [(0.0, 127), (34_678.125, 512)] {
            let mut mixer = mix(Track::cached(bytes.clone(), 0)?, since)?;
            let mut music = vec![[0.0; 2]; period * 8];
            for chunk in music.chunks_mut(block) {
                mixer.render(chunk)?;
            }
            for (cycle, actual) in music.chunks_exact(period).enumerate() {
                let wrong = actual.iter().zip(&expected).position(|(a, b)| a != b);
                assert_eq!(wrong, None, "{speed}x at {output} Hz, {since}, cycle {cycle}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_paused_seek_and_a_muted_lap_keep_the_fractional_first_sample_on_resume() -> Result<()> {
    let mut player = preview()?;
    player.begin_loop(0.0, 1600.0 / 8000.0, 3601.0 / 8000.0)?;
    player.set_rate(0.0, 0.5)?;
    player.play(0.0);
    let mut mixer = Mixer::new(Some(Track::cached(wave(8000).into(), 0)?), 11025)?;
    let mut controls = Controls {
        music: 1.0,
        hits: 0.0,
        ..Default::default()
    };
    mixer.apply(Plan::new(&player, controls), 0.0)?;
    mixer.render(&mut [[0.0; 2]; 513])?;
    player.pause(513.0 / 11025.0);
    player.seek(1.0, 3563.0 / 8000.0)?;
    player.set_rate(1.0, 1.5)?;
    mixer.apply(Plan::new(&player, controls), 1.0)?;
    let mut paused = [[1.0; 2]; 13];
    mixer.render(&mut paused)?;
    assert_eq!(paused, [[0.0; 2]; 13]);

    player.play(12345.125);
    for muted in [0, 2101] {
        controls.music = if muted == 0 { 1.0 } else { 0.0 };
        mixer.apply(Plan::new(&player, controls), 12345.125)?;
        let mut data = vec![[0.0; 2]; 20000];
        mixer.render(&mut data[..muted])?;
        assert!(data[..muted].iter().all(|frame| *frame == [0.0; 2]));
        controls.music = 1.0;
        mixer.update_mix(Plan::new(&player, controls))?;
        for chunk in data[muted..].chunks_mut(239) {
            mixer.render(chunk)?;
        }
        // Each lap resets the grains at the true resampling phase. Calculate it
        // independently in integer units, including the first partial lap.
        let step = 12000;
        let span = 2001_usize * 11025;
        let elapsed = ((3563 - 1600) * 11025 + muted * step) % span;
        let resumed = (1600.0 + elapsed as f64 / 11025.0) as f32 / 32768.0;
        assert_eq!(data[muted], [resumed; 2]);
        for lap in 0..10 {
            let boundary = 38 * 11025 + lap * span;
            let first = boundary.div_ceil(step);
            if first >= muted {
                let overshoot = (first * step - boundary) as f64 / 11025.0;
                let expected = (1600.0 + overshoot) as f32 / 32768.0;
                assert_eq!(data[first], [expected; 2], "muted {muted} frames, lap {lap}");
            }
        }
    }
    Ok(())
}

#[test]
fn an_early_output_clock_cannot_move_music_ahead_of_the_transport() -> Result<()> {
    let mut player = preview()?;
    player.begin_loop(0.0, 0.2, 0.45)?;
    player.play(1.0);
    let mut mixer = Mixer::new(Some(Track::open(wave(8000).into())?), 8000)?;
    let controls = Controls {
        music: 1.0,
        hits: 0.0,
        ..Default::default()
    };
    for early in [8.0, 0.25] {
        mixer.apply(Plan::new(&player, controls), 1.0 - early / 8000.0)?;
        let mut data = [[0.0; 2]; 24];
        mixer.render(&mut data)?;
        for (i, frame) in data.iter().enumerate() {
            let expected = (1600.0 + (i as f64 - early).max(0.0)) as f32 / 32768.0;
            assert_eq!(*frame, [expected; 2], "early {early}, output frame {i}");
        }
    }
    Ok(())
}

#[test]
fn an_explicit_seek_just_before_b_still_plays_the_final_sample() -> Result<()> {
    let mut player = preview()?;
    let end = 2007.0_f64 / 8000.0;
    let mut mixer = Mixer::new(Some(Track::open(wave(8000).into())?), 8000)?;
    let controls = Controls {
        music: 1.0,
        hits: 0.0,
        ..Default::default()
    };
    for (time, expected) in [(end.next_down(), 2006.0), (end, 2007.0)] {
        player.set_loop(0.0, Some((1001.0 / 8000.0, end)))?;
        player.seek(0.0, time)?;
        player.play(0.0);
        player.use_sample_clock(std::num::NonZeroU32::new(8000).context("sample rate")?);
        assert_eq!(player.sample(0.0, None, 0.0).at, time);
        mixer.apply(Plan::new(&player, controls), 0.0)?;
        let mut frame = [[0.0; 2]];
        mixer.render(&mut frame)?;
        assert_eq!(frame[0], [expected / 32768.0; 2]);
    }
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
    let mut automatic = Mixer::new(Some(Track::open(bytes.clone())?), 8000)?;
    let loading = Loading {
        strategy: Some(Strategy::Stream),
        ..Loading::default()
    };
    let song = Arc::new(Recording::open(bytes, loading)?);
    let mut streaming = Mixer::new(Some(song.track()?), 8000)?;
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
        streaming.apply(plan.clone(), 0.0)?;
        let mut expected = vec![[0.0; 2]; (48_000.0 / speed) as usize];
        let mut actual = expected.clone();
        streaming.render(&mut expected)?;
        assert!(expected.iter().any(|s| s[0].abs() > 0.01));
        for (name, mixer) in [("cached", &mut cached), ("automatic", &mut automatic)] {
            mixer.apply(plan.clone(), 0.0)?;
            for chunk in actual.chunks_mut(237) {
                mixer.render(chunk)?;
            }
            let max = expected
                .iter()
                .flatten()
                .zip(actual.iter().flatten())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(max < 1e-5, "{name} at speed {speed} differs by {max}");
        }
    }
    Ok(())
}

#[test]
fn streamed_loop_edges_and_seeks_match_a_complete_track_at_different_rates() -> Result<()> {
    let bytes: Arc<[u8]> = wave(96_000).into();
    let loaded = Arc::new(Recording::open(
        bytes.clone(),
        Loading {
            strategy: Some(Strategy::Decode),
            ..Loading::default()
        },
    )?);
    loaded.scan(|| false)?.context("waveform")?;
    let mut expected = Mixer::new(Some(loaded.track()?), 8000)?;
    let mut streaming = Mixer::new(Some(Track::open(bytes)?), 8000)?;
    let mut player = preview()?;
    player.set_audio_length(0.0, Some(12.0))?;
    for (start, span, speed, at) in [
        (4.5, 0.875, 0.75, 4.5),
        (4.5, 2.0, 4.0, 6.25),
        (5.21503, 0.333, 0.25, 5.37),
        (4.375, 2.25, 1.5, 4.25),
        (3.21503, 4.0, 1.5, 4.71503),
        (0.25, 10.0, 4.0, 0.25),
        (0.25, 10.000125, 2.0, 0.25),
        (11.5, 0.5, 1.0, 11.5),
        (0.0, 0.125, 0.5, 0.0),
    ] {
        player.set_loop(0.0, None)?;
        player.seek(0.0, at)?;
        player.set_loop(0.0, Some((start, start + span)))?;
        player.set_rate(0.0, speed)?;
        player.play(0.0);
        let plan = Plan::new(&player, Controls::default());
        expected.apply(plan.clone(), 0.0)?;
        streaming.apply(plan, 0.0)?;
        let mut reference = vec![[0.0; 2]; (3.0 * span * 8000.0 / speed).ceil() as usize];
        let mut actual = reference.clone();
        expected.render(&mut reference)?;
        for block in actual.chunks_mut(257) {
            streaming.render(block)?;
        }
        assert!(reference.iter().any(|v| v[0] > 0.01));
        for (i, (a, b)) in actual.iter().flatten().zip(reference.iter().flatten()).enumerate() {
            assert!(
                (a - b).abs() < 1e-5,
                "start {start}, rate {speed}, sample {i}: {a} vs {b}"
            );
        }
    }
    Ok(())
}

#[test]
fn the_waveform_worker_publishes_one_complete_track_without_restarting_playback() -> Result<()> {
    let bytes: Arc<[u8]> = wave(96_000).into();
    let mut options = Loading {
        strategy: Some(Strategy::Decode),
        budget: 96_000 * size_of::<Stereo>(),
    };
    let song = Arc::new(Recording::open(bytes.clone(), options)?);
    assert_eq!(song.status(), LoadStatus::Preparing);
    let mut early = song.track()?;
    assert_eq!(early.strategy(), Strategy::Stream);
    early.window(1.0, 0.0..12.0)?;
    assert!(song.scan(|| true)?.is_none());
    assert_eq!(song.status(), LoadStatus::Preparing);
    let peaks = song.scan(|| false)?.context("waveform")?;
    assert_eq!(peaks.duration(), 12.0);
    assert_eq!(song.status(), LoadStatus::Ready);
    let mut reopened = song.track()?;
    assert_eq!(reopened.strategy(), Strategy::Decode);
    let expected = reopened.window(11.5, 3.25..12.0)?;
    let actual = early.window(11.5, 3.25..12.0)?;
    assert_eq!(actual.first, 26_000);
    assert_eq!(actual.frames.len(), 70_000);
    assert!(std::ptr::eq(actual.frames, expected.frames));
    assert_eq!(actual.frames[66_000], [(92_000 % 8192) as f32 / 32768.0; 2]);
    assert_eq!(early.strategy(), Strategy::Decode);
    options.budget -= 1;
    let limited = Arc::new(song.with_loading(options));
    assert_eq!(limited.status(), LoadStatus::TooLarge);
    assert_eq!(
        limited.scan(|| false)?.context("waveform")?.duration(),
        peaks.duration()
    );
    assert_eq!(limited.track()?.strategy(), Strategy::Stream);
    assert_eq!(song.status(), LoadStatus::Ready);
    assert!(song.uses(&bytes));
    assert!(!song.uses(&Arc::from(bytes.as_ref())));
    Ok(())
}

#[test]
fn automatic_preloading_stays_short_and_each_explicit_choice_reaches_the_decoder() -> Result<()> {
    let short = Recording::open(wave(80_000).into(), Loading::default())?;
    let long = Recording::open(wave(80_001).into(), Loading::default())?;
    assert_eq!(short.status(), LoadStatus::Preparing);
    assert_eq!(long.status(), LoadStatus::Streaming);
    for (strategy, status) in [
        (Strategy::Stream, LoadStatus::Streaming),
        (Strategy::Chunks, LoadStatus::Cached),
    ] {
        let setting = Loading {
            strategy: Some(strategy),
            ..Loading::default()
        };
        let configured = Arc::new(short.with_loading(setting));
        assert!(configured.scan(|| false)?.is_some());
        assert_eq!(configured.status(), status);
        assert_eq!(configured.track()?.strategy(), strategy);
    }
    Ok(())
}

#[test]
fn an_in_progress_unary_loop_can_switch_to_the_scanned_music_between_output_blocks() -> Result<()> {
    let music = Arc::new(Recording::open(
        unary()?,
        Loading {
            strategy: Some(Strategy::Decode),
            ..Loading::default()
        },
    )?);
    let mut player = preview()?;
    player.set_audio_length(0.0, music.duration())?;
    player.set_loop(0.0, Some((68.25, 69.125)))?;
    player.seek(0.0, 68.25)?;
    player.set_rate(0.0, 0.75)?;
    player.play(0.0);
    let plan = Plan::new(&player, Controls::default());
    let mut early = Mixer::new(Some(music.track()?), 48_000)?;
    early.apply(plan.clone(), 0.0)?;
    let mut actual = vec![[0.0; 2]; 96_000];
    early.render(&mut actual[..16_381])?;
    let wave = music.scan(|| false)?.context("waveform")?;
    assert_eq!(music.status(), LoadStatus::Ready);
    assert_eq!(music.duration(), Some(wave.duration()));
    for chunk in actual[16_381..].chunks_mut(227) {
        early.render(chunk)?;
    }
    let mut late = Mixer::new(Some(music.track()?), 48_000)?;
    late.apply(plan, 0.0)?;
    let mut expected = vec![[0.0; 2]; actual.len()];
    late.render(&mut expected)?;
    assert_eq!(early.next_time(), late.next_time());
    assert!(actual.iter().flatten().any(|v| v.abs() > 0.01));
    for (i, (a, b)) in actual.iter().flatten().zip(expected.iter().flatten()).enumerate() {
        assert!((a - b).abs() < 1e-5, "sample {i}: {a} vs {b}");
    }
    Ok(())
}

#[test]
fn waveform_includes_the_final_audible_frame_for_both_short_and_streamed_music() -> Result<()> {
    for count in [1025, 131_073] {
        let mut bytes = wave(count);
        let end = bytes.len();
        bytes[end - count as usize * 2..].fill(0);
        bytes[end - 2..].copy_from_slice(&(-16384_i16).to_le_bytes());
        let music: Arc<[u8]> = bytes.into();
        let waveform = Track::waveform(music.clone(), || false)?.context("waveform")?;
        let at = f64::from(count - 1) / 8000.0;
        let mut track = Track::open(music)?;
        let window = track.window(at, at..waveform.duration())?;
        assert_eq!(window.frames.last(), Some(&[-0.5, -0.5]));
        let peak = waveform.columns(0.0, waveform.duration(), 1)[0];
        assert_eq!((peak.min, peak.max), (-0.5, 0.0));
        assert!((peak.rms - 0.5 / (count as f32).sqrt()).abs() < 1e-7);
        assert_eq!(waveform.columns(at, waveform.duration(), 1)[0].rms, 0.5);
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

#[test]
fn the_output_test_plays_exactly_two_guide_clicks_at_the_music_gain() -> Result<()> {
    let start = 12.5;
    let pattern = urg_client::calibration::pattern();
    assert!(Plan::output_test(f64::NAN, 0.5).is_err());
    assert!(Plan::output_test(start, 1.01).is_err());
    for rate in [44_100, 48_000] {
        let (test, duration) = Plan::output_test(start, 0.5)?;
        assert!((duration - pattern.beats[2]).abs() < 1e-9);
        let mut mixer = Mixer::new(None, rate)?;
        mixer.apply(test, start)?;
        let frame = |time: f64| (time * f64::from(rate)).round() as usize;
        let mut actual = vec![[0.0; 2]; frame(pattern.beats[3])];
        mixer.render(&mut actual)?;
        mixer.apply(Plan::calibration(start, 1.0)?, start)?;
        let mut reference = vec![[0.0; 2]; actual.len()];
        mixer.render(&mut reference)?;
        for index in 0..2 {
            let span = frame(pattern.beats[index])..frame(pattern.beats[index + 1]);
            assert!(actual[span].iter().any(|s| s[0].abs() > 0.01));
        }
        for (sample, tone) in actual[..frame(duration)].iter().zip(&reference) {
            assert_eq!(*sample, tone.map(|s| s * 0.5));
        }
        assert!(actual[frame(duration)..].iter().all(|s| *s == [0.0; 2]));
        assert!(reference[frame(duration)..].iter().any(|s| s[0].abs() > 0.01));
    }
    Ok(())
}
