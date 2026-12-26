use super::*;

const RATE: u32 = 48_000;

fn tone(hz: f32, amplitude: f32, seconds: f32) -> Vec<f32> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a short test sound"
    )]
    let length = (seconds * RATE as f32) as usize;
    (0..length)
        .map(|i| amplitude * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin())
        .collect()
}

#[test]
fn the_fft_finds_a_pure_tone() {
    let mut values: Vec<(f32, f32)> = (0..64)
        .map(|i| ((std::f32::consts::TAU * 4.0 * i as f32 / 64.0).cos(), 0.0))
        .collect();
    fft(&mut values);
    let magnitudes: Vec<f32> = values.iter().map(|(re, im)| (re * re + im * im).sqrt()).collect();
    assert!((magnitudes[4] - 32.0).abs() < 1e-3);
    assert!((magnitudes[60] - 32.0).abs() < 1e-3);
    assert!(
        magnitudes
            .iter()
            .enumerate()
            .all(|(bin, m)| bin == 4 || bin == 60 || *m < 1e-3)
    );
}

#[test]
fn columns_show_the_loud_and_quiet_parts() {
    let mut sound = tone(440.0, 0.8, 1.0);
    sound.extend(std::iter::repeat_n(0.0, RATE as usize));
    let waveform = Waveform::new(&sound, 1, RATE);
    assert!((waveform.duration() - 2.0).abs() < 1e-9);
    let columns = waveform.columns(0.0, 2.0, 4);
    assert!(columns[0].max > 0.79 && columns[0].min < -0.79);
    assert!((columns[0].rms - 0.8 / 2.0_f32.sqrt()).abs() < 0.01);
    assert_eq!(columns[3], Peak::default());
    // Outside the sound, and with nothing to draw.
    assert_eq!(waveform.columns(-2.0, -1.0, 2), vec![Peak::default(); 2]);
    assert_eq!(waveform.columns(1.0, 1.0, 3), vec![Peak::default(); 3]);
    assert!(waveform.columns(0.0, 1.0, 0).is_empty());
}

#[test]
fn a_partial_last_bucket_survives_every_zoom_and_weighs_only_its_real_frames() {
    // A single stereo frame after a full group of four buckets.
    let mut samples = vec![0.0; BUCKET_SAMPLES * LEVEL_FACTOR * 2];
    samples.extend([1.0, -0.5, 0.75]); // An incomplete frame is not part of the sound.
    let waveform = Waveform::new(&samples, 2, RATE);
    let expected_rms = (1.25_f32 / 2050.0).sqrt();
    for width in [1, 2, 4, 5, 32, 1025] {
        let peaks = waveform.columns(0.0, waveform.duration(), width);
        assert_eq!(peaks[width - 1].max, 1.0, "{width}");
        assert_eq!(peaks[width - 1].min, -0.5);
        assert!(peaks[..width - 1].iter().all(|p| *p == Peak::default()));
    }
    for end in [waveform.duration(), 1.0] {
        let peak = waveform.columns(0.0, end, 1)[0];
        assert!((peak.rms - expected_rms).abs() < 1e-7, "{peak:?}");
    }
    let last = waveform.columns(1024.0 / f64::from(RATE), 1.0, 1)[0];
    assert!((last.rms - 0.625_f32.sqrt()).abs() < 1e-7, "{last:?}");
    assert_eq!(waveform.columns(waveform.duration(), 1.0, 1), [Peak::default()]);
}

#[test]
fn waveform_levels_weight_every_frame_once_including_short_tails() {
    for frames in [257, 513, 1023, 1025, 4097, 8186, 65_537] {
        let mut samples = vec![0.0; frames];
        samples[frames - 1] = 1.0;
        let waveform = Waveform::new(&samples, 1, RATE);
        let top = waveform.levels.last().expect("at least one level")[0];
        #[expect(clippy::cast_precision_loss, reason = "a short test sound")]
        let expected = 1.0 / (frames as f32).sqrt();
        assert!((top.rms - expected).abs() < 1e-7, "{frames}: {top:?}");
    }
}

#[test]
fn waveform_columns_cover_precisely_the_intersecting_finest_buckets() {
    // At 2560 Hz every fine bucket is one tenth of a second.
    let mut samples = vec![0.0; BUCKET_SAMPLES * 100];
    for (index, bucket) in samples.as_chunks_mut::<BUCKET_SAMPLES>().0.iter_mut().enumerate() {
        if index % 2 == 1 {
            bucket.fill(0.5);
        }
    }
    samples[BUCKET_SAMPLES * 8] = 1.0;
    samples[BUCKET_SAMPLES * 37] = -1.0;
    let waveform = Waveform::new(&samples, 1, 2560);
    assert_eq!(waveform.columns(0.0, 10.0, 100), waveform.levels[0]);
    // Both outer edges cut through a coarse bucket. No sound from
    // its invisible part may be borrowed to fill a visible column.
    let columns = waveform.columns(0.9, 3.7, 2);
    for peak in columns {
        assert_eq!((peak.min, peak.max), (0.0, 0.5));
        assert!((peak.rms - 0.125_f32.sqrt()).abs() < 1e-7);
    }
    assert_eq!(waveform.columns(0.89, 0.91, 1)[0].max, 1.0);
    assert_eq!(waveform.columns(3.69, 3.71, 1)[0].min, -1.0);
    assert_eq!(waveform.columns(-0.1, 0.1, 2), [Peak::default(); 2]);
}

#[test]
fn pre_roll_does_not_shift_waveform_columns_at_common_sample_rates() {
    let samples = (0..129)
        .flat_map(|i| std::iter::repeat_n(if i % 2 == 0 { 1.0 } else { -0.5 }, BUCKET_SAMPLES))
        .collect::<Vec<_>>();
    for rate in [44_100, 48_000, 96_000] {
        let waveform = Waveform::new(&samples, 1, rate);
        let start = -32_768.0 / f64::from(rate);
        let columns = waveform.columns(start, waveform.duration(), 257);
        assert!(columns[..128].iter().all(|p| *p == Peak::default()));
        for (i, peak) in columns.into_iter().skip(128).enumerate() {
            assert_eq!(peak, waveform.levels[0][i], "{rate} Hz, bucket {i}");
        }
    }
}

#[test]
fn multilevel_ranges_match_the_original_frames_for_every_alignment() {
    let frames = 263 * BUCKET_SAMPLES + 17;
    let samples: Vec<_> = (0..frames).map(|i| ((i * 37 % 127) as f32 - 40.0) / 88.0).collect();
    let waveform = Waveform::new(&samples, 1, RATE);
    for first in 0..LEVEL_FACTOR.pow(2) {
        for skip in 0..LEVEL_FACTOR.pow(2) {
            let end = waveform.levels[0].len() - skip;
            let raw = &samples[first * BUCKET_SAMPLES..frames.min(end * BUCKET_SAMPLES)];
            let expected = WaveformBuilder::peak(raw);
            let actual = waveform.summarize(first, end);
            assert_eq!((actual.min, actual.max), (expected.min, expected.max));
            assert!((actual.rms - expected.rms).abs() < 1e-6, "{first}..{end}");
        }
    }
}

#[test]
fn any_zoom_gives_the_same_peaks() {
    let sound = tone(100.0, 0.5, 4.0);
    let waveform = Waveform::new(&sound, 1, RATE);
    assert!(waveform.levels.len() > 3);
    for columns in [1, 7, 100, 3000] {
        let peaks = waveform.columns(0.0, 4.0, columns);
        assert_eq!(peaks.len(), columns);
        assert!(peaks.iter().all(|peak| peak.max <= 0.5 && peak.min >= -0.5));
        if columns <= 100 {
            assert!(peaks.iter().all(|peak| peak.max > 0.49), "{columns}");
        }
    }
    // Columns narrower than a bucket repeat the bucket.
    let fine = waveform.columns(0.0, 0.001, 4);
    assert!(fine.iter().all(|peak| *peak == fine[0]));
}

#[test]
fn stereo_buckets_take_both_channels() {
    let left = tone(200.0, 0.2, 0.1);
    let stereo: Vec<f32> = left.iter().flat_map(|sample| [*sample, -0.9]).collect();
    let waveform = Waveform::new(&stereo, 2, RATE);
    assert!((waveform.duration() - 0.1).abs() < 1e-6);
    assert!(waveform.columns(0.0, 0.1, 1)[0].min <= -0.9);
}

#[test]
fn bands_follow_the_pitch() {
    for (hz, band) in [(80.0, 0), (1000.0, 1), (8000.0, 2)] {
        let features = Features::new(&tone(hz, 0.5, 0.5), 1, RATE);
        let frame = features.at(0.25);
        let levels = [frame.low, frame.mid, frame.high];
        let loudest = levels.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert_eq!(levels[band], loudest, "{hz} Hz: {levels:?}");
        // Half of full scale is about -6 dB in its band, and its root mean square about -9 dB.
        assert!((levels[band] + 6.0).abs() < 1.5, "{hz} Hz: {levels:?}");
        assert!((frame.loudness + 9.0).abs() < 0.5, "{hz} Hz: {}", frame.loudness);
    }
}

#[test]
fn stereo_and_mono_give_the_same_features() {
    let mono = tone(500.0, 0.3, 0.2);
    let stereo: Vec<f32> = mono.iter().flat_map(|sample| [*sample, *sample]).collect();
    assert_eq!(Features::new(&mono, 1, RATE), Features::new(&stereo, 2, RATE));
}

#[test]
fn silence_reads_as_the_floor() {
    let features = Features::new(&vec![0.0; 4096], 1, RATE);
    assert_eq!(features.frames.len(), 8);
    assert!(
        features
            .frames
            .iter()
            .all(|frame| frame.loudness == FLOOR_DB && frame.onset == 0.0)
    );
    assert!(features.onsets(0.1).is_empty());
    let empty = Features::new(&[], 1, RATE);
    assert_eq!(empty.at(1.0).loudness, FLOOR_DB);
    assert!(empty.onsets(0.0).is_empty());
}

#[test]
fn onsets_find_each_click() {
    // A short burst every half second, with quiet noise between.
    let mut sound = vec![0.0_f32; RATE as usize * 2];
    for (i, sample) in sound.iter_mut().enumerate() {
        let phase = i % (RATE as usize / 2);
        #[expect(clippy::cast_precision_loss, reason = "a short test sound")]
        let noise = ((i * 7919 % 1000) as f32 / 1000.0 - 0.5) * 0.002;
        *sample = if phase < 480 {
            if i % 2 == 0 { 0.9 } else { -0.9 }
        } else {
            noise
        };
    }
    let features = Features::new(&sound, 1, RATE);
    let onsets = features.onsets(0.3);
    assert_eq!(onsets.len(), 4, "{onsets:?}");
    for (onset, expected) in onsets.iter().zip([0.0, 0.5, 1.0, 1.5]) {
        // The window that first takes in the burst is centred up to a window before it.
        assert!((onset - expected).abs() <= 0.05, "{onsets:?}");
    }
    // The strongest start is 1.
    let strongest = features.frames.iter().map(|frame| frame.onset).fold(0.0, f32::max);
    assert!((strongest - 1.0).abs() < 1e-6);
}

#[test]
fn features_between_frames_are_mixed() {
    let mut sound = tone(1000.0, 0.5, 0.5);
    sound.extend(tone(1000.0, 0.05, 0.5));
    let features = Features::new(&sound, 1, RATE);
    let (loud, quiet) = (features.at(0.2).loudness, features.at(0.8).loudness);
    assert!(loud - quiet > 19.0, "{loud} {quiet}");
    let between = features.at(features.first_seconds + features.hop_seconds * 10.5);
    let (a, b) = (features.frames[10], features.frames[11]);
    assert!((between.loudness - f32::midpoint(a.loudness, b.loudness)).abs() < 1e-4);
    assert_eq!(features.at(-1.0), features.frames[0]);
    assert_eq!(features.at(100.0), *features.frames.last().unwrap());
}

#[test]
fn levels_become_shares() {
    assert_eq!(level(0.0, -60.0), 1.0);
    assert_eq!(level(-30.0, -60.0), 0.5);
    assert_eq!(level(-90.0, -60.0), 0.0);
    assert_eq!(level(6.0, -60.0), 1.0);
    assert_eq!(level(-10.0, 0.0), 0.0);
    assert_eq!(level(f32::NAN, -60.0), 0.0);
}

#[test]
fn broken_samples_count_as_silence() {
    let sound = vec![f32::NAN, f32::INFINITY, 0.5, -0.5];
    let waveform = Waveform::new(&sound, 1, RATE);
    let peak = waveform.columns(0.0, waveform.duration(), 1)[0];
    assert_eq!((peak.min, peak.max), (-0.5, 0.5));
    assert!(
        Features::new(&sound, 1, RATE)
            .frames
            .iter()
            .all(|frame| frame.loudness.is_finite())
    );
}

#[test]
fn samples_far_beyond_full_scale_stay_finite() {
    let loud: Vec<f32> = (0..8192).map(|i| if i % 2 == 0 { 3.0e38 } else { -3.0e38 }).collect();
    let waveform = Waveform::new(&loud, 1, 8000);
    for peak in waveform.columns(0.0, waveform.duration(), 3) {
        assert!(peak.rms.is_finite() && peak.rms > 1.0e38, "{peak:?}");
        assert_eq!((peak.min, peak.max), (-3.0e38, 3.0e38));
    }
    let features = Features::new(&loud, 1, 8000);
    let frame = features.at(0.5);
    for decibels in [frame.loudness, frame.low, frame.mid, frame.high] {
        // A full-scale square wave carries a little more power than the full-scale sine that reads as 0 dB.
        assert!(decibels.is_finite() && decibels <= 6.0, "{frame:?}");
    }
    // Clipped to full scale, the square wave is as loud as full-scale samples of ±1.
    let clipped: Vec<f32> = loud.iter().map(|sample| sample.signum()).collect();
    assert_eq!(Features::new(&clipped, 1, 8000).at(0.5), frame);
    assert!((0.0..=1.0).contains(&frame.onset));
}

/// A click every beat at `bpm` from `offset` seconds, with quiet noise between, at `rate` frames a second.
fn clicks(bpm: f64, offset: f64, seconds: f64, rate: u32) -> Vec<f32> {
    clicks_of(bpm, offset, seconds, rate, 400)
}

fn clicks_of(bpm: f64, offset: f64, seconds: f64, rate: u32, width: usize) -> Vec<f32> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a short test sound"
    )]
    let length = (seconds * f64::from(rate)) as usize;
    let mut sound: Vec<f32> = (0..length)
        .map(|i| {
            #[expect(clippy::cast_precision_loss, reason = "a short test sound")]
            let noise = ((i * 7919 % 1000) as f32 / 1000.0 - 0.5) * 0.002;
            noise
        })
        .collect();
    let mut beat = offset;
    while beat < seconds {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a short test sound"
        )]
        let at = (beat * f64::from(rate)).round() as usize;
        for (i, sample) in sound.iter_mut().skip(at).take(width).enumerate() {
            *sample = if i % 2 == 0 { 0.9 } else { -0.9 };
        }
        beat += 60.0 / bpm;
    }
    sound
}

#[test]
fn the_tempo_of_steady_clicks_is_found() {
    for (bpm, offset, rate) in [(128.0, 0.3, 44_100), (175.0, 0.05, 48_000), (100.5, 0.41, 48_000)] {
        let features = Features::new(&clicks(bpm, offset, 30.0, rate), 1, rate);
        let tempo = features.tempo(0.0, 30.0, 100.0).expect("a tempo");
        assert!((tempo.bpm - bpm).abs() < 0.01, "{bpm}: {tempo:?}");
        let period = 60.0 / bpm;
        let off = (tempo.offset - offset).rem_euclid(period);
        assert!(off.min(period - off) < 0.003, "{bpm}: {tempo:?}");
        assert!(tempo.first >= 0.0 && tempo.first < period + 0.01, "{tempo:?}");
        assert!(tempo.strength > 3.0, "{tempo:?}");
    }
}

#[test]
fn a_tempo_outside_the_octave_is_halved_or_doubled() {
    let features = Features::new(&clicks(90.0, 0.2, 20.0, RATE), 1, RATE);
    let tempo = features.tempo(0.0, 20.0, 100.0).expect("a tempo");
    assert!((tempo.bpm - 180.0).abs() < 0.05, "{tempo:?}");
    let tempo = features.tempo(0.0, 20.0, 60.0).expect("a tempo");
    assert!((tempo.bpm - 90.0).abs() < 0.05, "{tempo:?}");
}

#[test]
fn a_stretch_gives_the_first_beat_in_it() {
    let features = Features::new(&clicks(120.0, 0.25, 20.0, RATE), 1, RATE);
    let tempo = features.tempo(5.1, 20.0, 100.0).expect("a tempo");
    assert!((tempo.first - 5.25).abs() < 0.003, "{tempo:?}");
    assert!((tempo.offset - 0.25).abs() < 0.003, "{tempo:?}");
}

#[test]
fn no_tempo_without_enough_music_or_with_bad_arguments() {
    let features = Features::new(&clicks(120.0, 0.0, 6.0, RATE), 1, RATE);
    // Eight beats at 100 BPM take 4.8 seconds.
    assert!(features.tempo(0.0, 4.0, 100.0).is_none());
    assert!(features.tempo(0.0, 6.0, 100.0).is_some());
    assert!(features.tempo(0.0, 6.0, 0.0).is_none());
    assert!(features.tempo(6.0, 0.0, 100.0).is_none());
    assert!(features.tempo(0.0, f64::NAN, 100.0).is_none());
    let silence = Features::new(&vec![0.0; RATE as usize * 10], 1, RATE);
    assert!(silence.tempo(0.0, 10.0, 100.0).is_none());
}

#[test]
fn noise_has_a_weaker_beat_than_clicks() {
    let mut state = 12_345_u32;
    let noise: Vec<f32> = (0..RATE as usize * 20)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            #[expect(clippy::cast_precision_loss, reason = "a test sound")]
            let value = (state >> 8) as f32 / (1 << 24) as f32 - 0.5;
            value * 0.5
        })
        .collect();
    let features = Features::new(&noise, 1, RATE);
    let heard = features.tempo(0.0, 20.0, 100.0).map_or(0.0, |tempo| tempo.strength);
    let clicked = Features::new(&clicks(120.0, 0.0, 20.0, RATE), 1, RATE)
        .tempo(0.0, 20.0, 100.0)
        .expect("a tempo");
    assert!(heard < 2.0 && clicked.strength > 3.0 * heard, "{heard} {clicked:?}");
}

#[test]
fn packet_boundaries_do_not_change_the_waveform_or_the_last_partial_frame() {
    let mut samples = tone(440.0, 0.75, 0.1);
    samples.extend_from_slice(&[f32::NAN, -0.5, 1.0, f32::INFINITY, 0.25]);
    for channels in [1, 2, 3, 6] {
        let expected = Waveform::new(&samples, channels, RATE);
        for size in [1, 13, BUCKET_SAMPLES, 511, 8192] {
            let mut builder = WaveformBuilder::new(channels, RATE);
            for packet in samples.chunks(size) {
                builder.push(packet);
                builder.push(&[]);
                assert!(builder.pending.len() < BUCKET_SAMPLES * usize::from(channels));
            }
            assert_eq!(builder.finish(), expected);
        }
    }
    let mut partial = WaveformBuilder::new(2, RATE);
    partial.push(&[1.0]);
    assert_eq!(partial.finish().duration(), 0.0);
}
