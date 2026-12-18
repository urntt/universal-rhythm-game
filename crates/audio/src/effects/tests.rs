use super::*;

const RATE: u32 = 48_000;

fn tone(hz: f32, seconds: f32) -> Vec<f32> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a short test sound"
    )]
    let length = (seconds * RATE as f32) as usize;
    (0..length)
        .map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin())
        .collect()
}

fn rms(samples: &[f32]) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "short test sounds")]
    let count = samples.len() as f32;
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / count).sqrt()
}

fn run(effects: &[Effect], samples: &mut [f32]) {
    Chain::new(effects, RATE, 1).expect("valid effects").process(samples);
}

#[test]
fn a_low_pass_keeps_bass_and_cuts_treble() {
    let effect = Effect::LowPass {
        cutoff: 500.0,
        resonance: 0.707,
    };
    let (mut low, mut high) = (tone(100.0, 0.5), tone(5000.0, 0.5));
    run(&[effect], &mut low);
    run(&[effect], &mut high);
    let steady = 4800..;
    assert!((rms(&low[steady.clone()]) - rms(&tone(100.0, 0.5)[steady.clone()])).abs() < 0.01);
    // Two octaves past the cutoff of a second-order filter is about 40 dB down.
    assert!(rms(&high[steady]) < 0.005);
}

#[test]
fn a_high_pass_keeps_treble_and_cuts_bass() {
    let effect = Effect::HighPass {
        cutoff: 2000.0,
        resonance: 0.707,
    };
    let (mut low, mut high) = (tone(100.0, 0.5), tone(8000.0, 0.5));
    run(&[effect], &mut low);
    run(&[effect], &mut high);
    assert!(rms(&low[4800..]) < 0.002);
    assert!((rms(&high[4800..]) - 0.5 / 2.0_f32.sqrt()).abs() < 0.01);
}

#[test]
fn a_flat_filter_passes_the_cutoff_at_minus_three_decibels() {
    let mut at_cutoff = tone(1000.0, 0.5);
    run(
        &[Effect::LowPass {
            cutoff: 1000.0,
            resonance: std::f64::consts::FRAC_1_SQRT_2,
        }],
        &mut at_cutoff,
    );
    let ratio = rms(&at_cutoff[4800..]) / (0.5 / 2.0_f32.sqrt());
    assert!((20.0 * ratio.log10() + 3.01).abs() < 0.1, "{ratio}");
}

#[test]
fn an_echo_repeats_a_click_more_quietly_each_time() {
    let mut samples = vec![0.0_f32; RATE as usize];
    samples[0] = 1.0;
    run(
        &[Effect::Echo {
            delay: 0.1,
            feedback: 0.5,
            mix: 0.5,
        }],
        &mut samples,
    );
    assert_eq!(samples[0], 0.5);
    let step = (RATE / 10) as usize;
    assert_eq!(samples[step], 0.5);
    assert_eq!(samples[step * 2], 0.25);
    assert_eq!(samples[step * 3], 0.125);
    assert_eq!(samples[step + 1], 0.0);
}

#[test]
fn a_reverb_rings_on_and_dies_away() {
    let mut samples = vec![0.0_f32; RATE as usize * 4];
    samples[..480].copy_from_slice(&tone(440.0, 0.01));
    run(
        &[Effect::Reverb {
            size: 0.5,
            damping: 0.5,
            mix: 1.0,
        }],
        &mut samples,
    );
    let second = RATE as usize;
    // Half a second after the burst the room still rings, and it fades as it goes on.
    let early = rms(&samples[second / 2..second]);
    let late = rms(&samples[second * 3..]);
    assert!(early > 1e-4, "{early}");
    assert!(late < early / 10.0, "{early} {late}");
    assert!(samples.iter().all(|sample| sample.abs() < 1.0));
}

#[test]
fn a_dry_mix_changes_nothing() {
    let original = tone(300.0, 0.1);
    for effect in [
        Effect::Echo {
            delay: 0.01,
            feedback: 0.9,
            mix: 0.0,
        },
        Effect::Reverb {
            size: 1.0,
            damping: 0.0,
            mix: 0.0,
        },
    ] {
        let mut samples = original.clone();
        run(&[effect], &mut samples);
        assert_eq!(samples, original, "{effect:?}");
    }
}

#[test]
fn effects_run_in_order_and_remember_between_calls() {
    let effects = [
        Effect::Echo {
            delay: 0.01,
            feedback: 0.3,
            mix: 0.4,
        },
        Effect::LowPass {
            cutoff: 3000.0,
            resonance: 1.0,
        },
    ];
    let mut whole = tone(700.0, 0.2);
    let mut split = whole.clone();
    Chain::new(&effects, RATE, 1).unwrap().process(&mut whole);
    let mut chain = Chain::new(&effects, RATE, 1).unwrap();
    let (first, second) = split.split_at_mut(1234);
    chain.process(first);
    chain.process(second);
    assert_eq!(whole, split);
}

#[test]
fn channels_are_kept_apart() {
    let left = tone(200.0, 0.1);
    let mut stereo: Vec<f32> = left.iter().flat_map(|sample| [*sample, 0.0]).collect();
    let mut chain = Chain::new(
        &[Effect::Echo {
            delay: 0.002,
            feedback: 0.5,
            mix: 0.5,
        }],
        RATE,
        2,
    )
    .unwrap();
    chain.process(&mut stereo);
    assert!(stereo.iter().skip(1).step_by(2).all(|sample| *sample == 0.0));
    let mut mono = left.clone();
    run(
        &[Effect::Echo {
            delay: 0.002,
            feedback: 0.5,
            mix: 0.5,
        }],
        &mut mono,
    );
    assert!(stereo.iter().step_by(2).zip(&mono).all(|(a, b)| a == b));
    // A trailing half frame stays as it is.
    let mut odd = vec![0.5_f32; 3];
    chain.process(&mut odd);
    assert_eq!(odd[2], 0.5);
}

#[test]
fn settings_out_of_range_are_refused() {
    let bad = [
        (
            Effect::LowPass {
                cutoff: 5.0,
                resonance: 1.0,
            },
            "low-pass",
            "cutoff",
        ),
        (
            Effect::HighPass {
                cutoff: 100.0,
                resonance: 0.0,
            },
            "high-pass",
            "resonance",
        ),
        (
            Effect::Echo {
                delay: 5.0,
                feedback: 0.5,
                mix: 0.5,
            },
            "echo",
            "delay",
        ),
        (
            Effect::Echo {
                delay: 0.5,
                feedback: 1.0,
                mix: 0.5,
            },
            "echo",
            "feedback",
        ),
        (
            Effect::Reverb {
                size: f64::NAN,
                damping: 0.5,
                mix: 0.5,
            },
            "reverb",
            "size",
        ),
        (
            Effect::Reverb {
                size: 0.5,
                damping: 0.5,
                mix: 1.5,
            },
            "reverb",
            "mix",
        ),
    ];
    for (effect, name, field) in bad {
        let error = effect.check().unwrap_err();
        assert_eq!((error.effect, error.field), (name, field));
        assert!(Chain::new(&[effect], RATE, 1).is_err());
    }
    assert_eq!(
        Effect::Echo {
            delay: 0.5,
            feedback: 1.0,
            mix: 0.5
        }
        .check()
        .unwrap_err()
        .to_string(),
        "the echo feedback is out of range"
    );
}

#[test]
fn a_cutoff_above_half_the_rate_still_works() {
    let mut samples = tone(1000.0, 0.1);
    let mut chain = Chain::new(
        &[Effect::LowPass {
            cutoff: 20_000.0,
            resonance: 0.707,
        }],
        22_050,
        1,
    )
    .unwrap();
    chain.process(&mut samples);
    assert!(samples.iter().all(|sample| sample.is_finite() && sample.abs() < 1.0));
}

#[test]
fn broken_samples_become_silence() {
    let mut samples = vec![f32::NAN, f32::INFINITY, 0.25];
    run(
        &[Effect::LowPass {
            cutoff: 1000.0,
            resonance: 0.707,
        }],
        &mut samples,
    );
    assert!(samples.iter().all(|sample| sample.is_finite()));
}

#[test]
fn effects_read_and_write_as_tagged_json() {
    let effect: Effect =
        serde_json::from_str(r#"{"kind": "echo", "delay": 0.25, "feedback": 0.4, "mix": 0.3}"#).unwrap();
    assert_eq!(
        effect,
        Effect::Echo {
            delay: 0.25,
            feedback: 0.4,
            mix: 0.3
        }
    );
    assert_eq!(
        serde_json::to_string(&Effect::HighPass {
            cutoff: 80.0,
            resonance: 0.707
        })
        .unwrap(),
        r#"{"kind":"high_pass","cutoff":80.0,"resonance":0.707}"#
    );
}

#[test]
fn streams_beyond_any_device_are_refused() {
    let echo = [Effect::Echo {
        delay: MAX_DELAY,
        feedback: 0.5,
        mix: 0.5,
    }];
    assert!(Chain::new(&echo, MAX_SAMPLE_RATE, MAX_CHANNELS).is_ok());
    let error = Chain::new(&echo, MAX_SAMPLE_RATE + 1, 2).unwrap_err();
    assert_eq!(error.to_string(), "the stream sample rate is out of range");
    let error = Chain::new(&echo, 48_000, MAX_CHANNELS + 1).unwrap_err();
    assert_eq!(error.to_string(), "the stream channel count is out of range");
    assert!(Chain::new(&echo, 0, 0).is_ok());
}

/// An effect with settings anywhere in their ranges.
fn effect() -> impl proptest::strategy::Strategy<Value = Effect> {
    use proptest::prelude::*;
    let filter = (MIN_CUTOFF..=MAX_CUTOFF, MIN_RESONANCE..=MAX_RESONANCE, any::<bool>()).prop_map(
        |(cutoff, resonance, is_low)| {
            if is_low {
                Effect::LowPass { cutoff, resonance }
            } else {
                Effect::HighPass { cutoff, resonance }
            }
        },
    );
    // Delays are kept short so that a short sound hears its echo.
    let echo = (MIN_DELAY..=0.05, 0.0..=MAX_FEEDBACK, 0.0..=1.0).prop_map(|(delay, feedback, mix)| Effect::Echo {
        delay,
        feedback,
        mix,
    });
    let reverb =
        (0.0..=1.0, 0.0..=1.0, 0.0..=1.0).prop_map(|(size, damping, mix)| Effect::Reverb { size, damping, mix });
    prop_oneof![filter, echo, reverb]
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]

    /// However a stream is cut into calls at frame boundaries, the effects give the same sound, and a sound within
    /// full scale never comes out as anything but numbers.
    #[test]
    fn a_stream_cut_into_pieces_sounds_the_same(
        effects in proptest::collection::vec(effect(), 0..4),
        sample_rate in proptest::prop_oneof![1u32..200, 8_000u32..=MAX_SAMPLE_RATE],
        channels in 1u16..=3,
        frames in proptest::collection::vec(-1.0f32..=1.0, 1..1500),
        cuts in proptest::collection::vec(0usize..1500, 0..4),
    ) {
        let channels_count = usize::from(channels);
        let samples: Vec<f32> = frames.iter().flat_map(|&value| std::iter::repeat_n(value, channels_count)).collect();
        let mut whole = samples.clone();
        Chain::new(&effects, sample_rate, channels).expect("valid effects").process(&mut whole);
        proptest::prop_assert!(whole.iter().all(|sample| sample.is_finite()));

        let mut cuts: Vec<usize> = cuts.into_iter().map(|cut| cut.min(frames.len()) * channels_count).collect();
        cuts.sort_unstable();
        let mut pieces = samples;
        let mut chain = Chain::new(&effects, sample_rate, channels).expect("valid effects");
        let mut start = 0;
        for end in cuts.into_iter().chain([pieces.len()]) {
            chain.process(&mut pieces[start..end]);
            start = end;
        }
        proptest::prop_assert_eq!(pieces, whole);
    }
}
