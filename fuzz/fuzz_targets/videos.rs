#![no_main]

use std::num::NonZeroU32;

use libfuzzer_sys::fuzz_target;
use urg_video::{mp4, webm};

/// The most pictures the web player indexes, as the hosts pass it.
const LIMIT: usize = 1 << 16;

// A chart's video or MP4 song is untrusted. Reading its container must not crash, every time it reports is a
// finite number (an open end reads as infinity), pictures come in increasing order, and every patch it offers
// fits inside the file (D805, D824).
fuzz_target!(|data: &[u8]| {
    for seconds in [mp4::duration(data), webm::duration(data)].into_iter().flatten() {
        assert!(seconds.is_finite() && seconds > 0.0, "a length of {seconds} seconds");
    }
    for delay in [mp4::video_delay(data), webm::video_delay(data)].into_iter().flatten() {
        assert!(delay.is_finite(), "a delay of {delay} seconds");
    }
    if let Some((frames, period)) = webm::presentation_times(data, LIMIT) {
        assert!(period.is_finite(), "a picture period of {period} seconds");
        assert!(
            frames.iter().all(|at| at.is_finite()),
            "a picture time that is not a number"
        );
    }
    if let Some(timing) = mp4::video_timing(data, LIMIT) {
        let values = [timing.period, timing.offset, timing.delay];
        assert!(values.iter().all(|n| n.is_finite()), "{values:?}");
        assert!(!timing.end.is_nan() && timing.end > 0.0, "an end at {}", timing.end);
        assert!(timing.frames.len() <= LIMIT, "more pictures than the limit");
        assert!(timing.frames.iter().all(|at| at.is_finite() && *at < timing.end));
        assert!(
            timing.frames.windows(2).all(|pair| pair[0] < pair[1]),
            "pictures out of order"
        );
        if let Some((at, bytes)) = &timing.replacement {
            assert!(
                at.checked_add(bytes.len()).is_some_and(|end| end <= data.len()),
                "a patch past the end"
            );
        }
    }
    if let Some(timing) = mp4::web_timing(data) {
        assert!(timing.end.is_none_or(|end| end.is_finite() && end > 0.0));
        if let Some(segment) = timing.aac {
            assert!(segment.duration.is_finite() && segment.duration > 0.0);
            let end = segment.offset.checked_add(segment.segment.len());
            assert!(end.is_some_and(|end| end <= data.len()), "a patch past the end");
        }
    }
    for rate in [44_100, 48_000].map(NonZeroU32::new).into_iter().flatten() {
        for track in 0..2 {
            // The track length is what Symphonia would report. Take it from the last eight bytes, which a reader
            // ignores as an incomplete box, so the fuzzer can match the media header and reach every branch.
            let tail = data.len().saturating_sub(8);
            let frames = data[tail..].try_into().map_or(0, u64::from_be_bytes);
            if let Some(range) = mp4::audio_edit(data, track, rate, frames) {
                assert!(
                    !range.is_empty() && range.end as u64 <= frames,
                    "{range:?} of {frames} samples"
                );
            }
        }
    }
});
