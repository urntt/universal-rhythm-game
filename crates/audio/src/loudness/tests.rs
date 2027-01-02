use std::f64::consts::TAU;

use super::*;

fn tone(meter: &mut LoudnessMeter, rate: u32, hz: f64, amplitude: f64, right: f32) {
    for i in 0..rate {
        let sample = (amplitude * (TAU * hz * f64::from(i) / f64::from(rate)).sin()) as f32;
        meter.push([sample, sample * right]);
    }
}

#[test]
fn independent_ffmpeg_ebur128_readings_at_eight_sample_rates() {
    // One second of mono floating-point PCM, amplitude 0.1, FFmpeg 7.1 ebur128, to 0.1 LU.
    for (rate, expected) in [
        (8000, [-27.7, -23.0, -19.5]),
        (11025, [-27.8, -23.0, -19.7]),
        (12000, [-27.8, -23.0, -19.7]),
        (22050, [-27.9, -23.0, -19.9]),
        (44100, [-27.9, -23.0, -19.9]),
        (48000, [-27.9, -23.0, -20.0]),
        (96000, [-27.9, -23.0, -20.0]),
        (192000, [-27.9, -23.0, -20.0]),
    ] {
        for (hz, reference) in [48.0, 997.0, 2850.0].into_iter().zip(expected) {
            let mut meter = LoudnessMeter::new(rate).unwrap();
            tone(&mut meter, rate, hz, 0.1, 0.0);
            let result = meter.finish().unwrap();
            let db = result.integrated_lufs();
            assert!(
                (db - reference).abs() < 0.11,
                "{rate} Hz, {hz} Hz, got {db}, expected {reference}"
            );
            assert!((result.sample_peak() - 0.1).abs() < 0.0001);
            assert!((db + 20.0 * result.gain().log10() - TARGET_LUFS).abs() < 1e-9);
        }
    }
}

#[test]
fn stereo_energy_adds_even_when_the_channels_cancel_in_mono() {
    let measure = |right| {
        let mut meter = LoudnessMeter::new(48000).unwrap();
        tone(&mut meter, 48000, 997.0, 0.5, right);
        meter.finish().unwrap()
    };
    let mono = measure(0.0);
    let stereo = measure(1.0);
    assert_eq!(measure(-1.0), stereo);
    assert!((stereo.integrated_lufs() - mono.integrated_lufs() - 10.0 * 2.0_f64.log10()).abs() < 1e-8);
    assert!(stereo.gain() < 1.0);
}

#[test]
fn a_final_partial_block_changes_only_the_peak_limit() {
    let mut meter = LoudnessMeter::new(48000).unwrap();
    tone(&mut meter, 48000, 997.0, 0.1, 0.0);
    meter.push([0.0, -0.8]);
    let level = meter.finish().unwrap();
    assert!((level.integrated_lufs() + 23.0).abs() < 0.1);
    assert!((level.gain() - 1.25).abs() < 1e-6);
    assert_eq!(level.gain() * level.sample_peak(), 1.0);
}

#[test]
fn silence_short_audio_and_invalid_samples_do_not_request_amplification() {
    for rate in [0, 1, 7999, 384001, u32::MAX] {
        assert!(LoudnessMeter::new(rate).is_none());
    }
    let mut meter = LoudnessMeter::new(11025).unwrap();
    for _ in 0..44100 {
        meter.push([f32::NAN, f32::INFINITY]);
    }
    tone(&mut meter, 11025, 997.0, 0.00001, 0.0);
    assert!(meter.finish().is_none());
    for count in [4409, 4410, 5512, 5513, 11025] {
        let mut meter = LoudnessMeter::new(11025).unwrap();
        for i in 0..count {
            meter.push([if i % 10 > 4 { 0.2 } else { -0.2 }, 0.0]);
        }
        assert_eq!(
            meter.powers.len(),
            [4410, 5513, 6615, 7718, 8820, 9923, 11025]
                .iter()
                .filter(|&&at| at <= count)
                .count()
        );
        assert_eq!(meter.finish().is_some(), count >= 4410);
    }
}

#[test]
fn both_gates_are_applied_to_block_energy_before_the_logarithm() {
    let measure = |volume: f64| {
        let mut meter = LoudnessMeter::new(8000).unwrap();
        for _ in 0..5 {
            tone(&mut meter, 8000, 997.0, 0.3, 0.0);
        }
        for _ in 0..5 {
            tone(&mut meter, 8000, 997.0, volume, 0.0);
        }
        meter.finish().unwrap().integrated_lufs()
    };
    let quiet = measure(0.0);
    assert!((measure(0.01) - quiet).abs() < 0.01);
    assert!(measure(0.1) < quiet - 1.0);
}
