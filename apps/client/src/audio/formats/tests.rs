use super::*;
use cpal::SampleFormat::{DsdU8, F32, I16};
use cpal::SupportedBufferSize::{Range, Unknown};

fn devices() -> OutputFormats {
    let default = SupportedStreamConfig::new(2, 48000, Range { min: 96, max: 1024 }, F32);
    let range = SupportedStreamConfigRange::new;
    OutputFormats::new(
        default,
        [
            range(2, 44100, 44100, Range { min: 441, max: 441 }, F32),
            range(2, 44100, 44100, Range { min: 1, max: 4096 }, I16),
            range(2, 44056, 44056, Unknown, I16),
            range(2, 88000, 96000, Range { min: 32, max: 257 }, I16),
            range(2, 192000, 384000, Range { min: 1, max: u32::MAX }, F32),
            range(2, u32::MAX, u32::MAX, Unknown, F32),
            range(1, 8000, 8000, Unknown, F32),
            range(2, 32000, 32000, Unknown, DsdU8),
        ],
    )
}

fn request(sample_rate: Option<u32>, buffer_frames: Option<u32>) -> Profile {
    Profile {
        sample_rate,
        buffer_frames,
        ..Profile::default()
    }
}

fn format(sample_rate: u32, buffer_frames: Option<u32>) -> StreamFormat {
    StreamFormat {
        sample_rate,
        buffer_frames,
    }
}

#[test]
fn options_keep_the_default_channels_and_use_the_same_pcm_format_as_playback() {
    let formats = devices();
    assert_eq!(formats.default_rate(), 48000);
    assert_eq!(
        formats.sample_rates(),
        [44056, 44100, 48000, 88200, 96000, 192000, 352800, 384000]
    );
    assert_eq!(formats.buffer_sizes(None), [96, 128, 256, 512, 1024]);
    assert_eq!(formats.buffer_sizes(Some(44100)), [441]);
    assert_eq!(formats.buffer_sizes(Some(96000)), [32, 64, 128, 256, 257]);
    assert_eq!(formats.buffer_sizes(Some(384000)).first(), Some(BUFFER_FRAMES.start()));
    assert_eq!(formats.buffer_sizes(Some(384000)).last(), Some(BUFFER_FRAMES.end()));
    assert!(formats.buffer_sizes(Some(44056)).is_empty());
    assert!(formats.buffer_sizes(Some(1920010)).is_empty());
    let unlimited = SupportedStreamConfigRange::new(2, 0, u32::MAX, Unknown, F32);
    let formats = OutputFormats::new(formats.default, [unlimited]);
    assert_eq!(formats.sample_rates(), RATES);
    let narrow = SupportedStreamConfigRange::new(2, 47000, 47999, Unknown, F32);
    assert_eq!(
        OutputFormats::new(formats.default, [narrow]).sample_rates(),
        [47000, 47999, 48000]
    );
}

#[test]
fn fallback_drops_only_the_unavailable_parts_and_never_duplicates_a_pair() {
    let formats = devices();
    let attempts = |hz, size| formats.attempts(request(hz, size));
    let auto = format(48000, None);
    let fixed = format(48000, Some(256));
    assert_eq!(attempts(None, None), [auto]);
    assert_eq!(attempts(None, Some(256)), [fixed, auto]);
    assert_eq!(attempts(Some(48000), Some(256)), [fixed, auto]);
    assert_eq!(attempts(Some(999999), Some(256)), [fixed, auto]);
    assert_eq!(attempts(Some(44100), Some(256)), [format(44100, None), fixed, auto]);
    assert_eq!(attempts(Some(44056), Some(256)), [format(44056, None), fixed, auto]);
    assert_eq!(
        attempts(Some(96000), Some(64)),
        [format(96000, Some(64)), format(96000, None), auto]
    );
    assert_eq!(attempts(None, Some(16384)), [auto]);
}

#[test]
fn low_latency_chooses_a_short_supported_period_for_each_rate() {
    let formats = devices();
    let profile = |sample_rate| Profile {
        sample_rate,
        is_low_latency: true,
        ..Profile::default()
    };
    let auto = format(48000, None);
    let short = format(48000, Some(128));
    assert_eq!(formats.attempts(profile(None)), [short, auto]);
    assert!(!short.differs_from(profile(None)));
    assert!(auto.differs_from(profile(None)));
    assert!(format(48000, Some(256)).differs_from(profile(None)));
    assert_eq!(
        formats.attempts(profile(Some(96000))),
        [format(96000, Some(256)), format(96000, None), short, auto]
    );
    for rate in [44056, 44100] {
        // An unknown period or a fixed 10 ms minimum should not appear as a short request.
        let expected = format(rate, None);
        assert_eq!(formats.attempts(profile(Some(rate))), [expected, short, auto]);
        assert!(expected.differs_from(profile(Some(rate))));
        assert!(short.differs_from(profile(Some(rate))));
    }
    assert_eq!(formats.attempts(profile(Some(192000)))[0], format(192000, Some(512)));
}

#[test]
fn short_period_policy_respects_limits_and_unusual_intervals() {
    let usual = [16, 32, 64, 128, 256, 512, 1024];
    for (rate, expected) in [(8000, 16), (44100, 128), (48000, 128), (96000, 256), (384000, 1024)] {
        assert_eq!(low_latency_buffer(rate, &usual), Some(expected));
    }
    assert_eq!(low_latency_buffer(48000, &[150, 106]), Some(106));
    assert_eq!(low_latency_buffer(44100, &[220, 221]), Some(220));
    assert_eq!(low_latency_buffer(44100, &[221, 0, 1, u32::MAX]), None);
    assert_eq!(low_latency_buffer(48000, &[240]), Some(240));
    assert_eq!(low_latency_buffer(48000, &[241]), None);
    assert_eq!(low_latency_buffer(48000, &[]), None);
    assert_eq!(low_latency_buffer(0, &usual), None);
    assert_eq!(low_latency_buffer(u32::MAX, &usual), None);
}

#[test]
fn a_rejected_short_request_keeps_the_rate_and_reports_fallback() -> Result<()> {
    let saved = Profile {
        sample_rate: Some(96000),
        is_low_latency: true,
        ..Profile::default()
    };
    let (_, chosen) = devices().open(saved, |config, _| {
        ensure!(config.buffer_size == BufferSize::Default, "short period rejected");
        Ok(())
    })?;
    assert_eq!(chosen, format(96000, None));
    assert!(chosen.differs_from(saved));
    for frames in [128, 1024] {
        let manual = Profile {
            buffer_frames: Some(frames),
            sample_rate: None,
            ..saved
        };
        let first = devices().attempts(manual)[0];
        assert_eq!(first, format(48000, Some(frames)));
        assert_eq!(first.differs_from(manual), frames == 1024);
    }
    Ok(())
}

#[test]
fn unsupported_exclusive_streams_cannot_be_reported_as_accepted() {
    assert!(format(48000, None).differs_from(Profile {
        is_exclusive: true,
        ..Profile::default()
    }));
}

#[test]
fn a_driver_rejection_retries_without_changing_the_saved_profile() -> Result<()> {
    let formats = devices();
    let saved = request(Some(96000), Some(256));
    let mut tried = Vec::new();
    for accept in 1..=4 {
        tried.clear();
        let (rate, chosen) = formats.open(saved, |config, sample| {
            tried.push((config.sample_rate, config.buffer_size, sample));
            ensure!(tried.len() == accept, "device rejected option");
            Ok(config.sample_rate)
        })?;
        assert_eq!(tried.len(), accept);
        assert_eq!(rate, chosen.sample_rate);
        assert_eq!(chosen, formats.attempts(saved)[accept - 1]);
        assert_eq!(chosen.differs_from(saved), accept != 1);
    }
    assert_eq!(
        tried,
        [
            (96000, BufferSize::Fixed(256), I16),
            (96000, BufferSize::Default, I16),
            (48000, BufferSize::Fixed(256), F32),
            (48000, BufferSize::Default, F32),
        ]
    );
    assert!(!format(48000, Some(256)).differs_from(request(None, Some(256))));
    assert!(!format(48000, None).differs_from(Profile::default()));
    let error = formats
        .open::<()>(saved, |_, _| anyhow::bail!("output lost"))
        .unwrap_err();
    assert_eq!(error.to_string(), "output lost");
    Ok(())
}

#[test]
fn invalid_profile_and_impossible_device_formats_never_reach_the_driver() {
    let fail = |_, _| -> Result<()> { panic!("bad option reached the driver") };
    for bad in [
        request(Some(0), None),
        request(None, Some(0)),
        request(None, Some(16385)),
    ] {
        assert!(devices().open(bad, fail).is_err());
    }
    for (channels, rate) in [(0, 48000), (2, 0), (2, u32::MAX)] {
        let default = SupportedStreamConfig::new(channels, rate, Unknown, F32);
        assert!(OutputFormats::new(default, []).open(Profile::default(), fail).is_err());
    }
    let dsd = SupportedStreamConfig::new(2, 44100, Unknown, DsdU8);
    assert!(OutputFormats::new(dsd, []).open(Profile::default(), fail).is_err());
}
