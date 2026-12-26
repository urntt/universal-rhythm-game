//! Check AAC timing against the signal before encoding, independently of the device clock.

use std::f64::consts::TAU;
use std::process::Command;

use super::*;

const RATE: usize = 44_100;
const SECONDS: usize = 12;

fn signal(index: usize) -> f64 {
    let t = index as f64 / RATE as f64;
    0.65 * (TAU * (375.0 + 42.0 * t) * t).sin()
}

fn encode() -> Result<Arc<[u8]>> {
    let dir = tempfile::tempdir()?;
    let raw = dir.path().join("input.pcm");
    let encoded = dir.path().join("track.m4a");
    let pcm: Vec<u8> = (0..RATE * SECONDS)
        .flat_map(|i| ((signal(i) * f64::from(i16::MAX)) as i16).to_le_bytes())
        .collect();
    std::fs::write(&raw, pcm)?;
    let result = Command::new("ffmpeg")
        .env_remove("FFREPORT")
        .args(["-nostdin", "-v", "error", "-f", "s16le", "-ar"])
        .arg(RATE.to_string())
        .args(["-ac", "1", "-i"])
        .arg(&raw)
        .args([
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-aac_pns",
            "0",
            "-movflags",
            "+faststart",
            "-movie_timescale",
            "1000",
        ])
        .arg(&encoded)
        .output()?;
    anyhow::ensure!(
        result.status.success(),
        "encoding failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(std::fs::read(encoded)?.into())
}

fn check_samples(track: &mut Track, first: usize, original: usize) -> Result<()> {
    let strategy = track.strategy();
    let window = track.window(first as f64 / RATE as f64, 0.0..f64::INFINITY)?;
    let offset = first - window.first;
    let samples = &window.frames[offset..offset + 1024];
    let error: f64 = samples
        .iter()
        .enumerate()
        .map(|(i, s)| (signal(original + i) - f64::from(s[0])).abs())
        .sum();
    let mean = error / samples.len() as f64;
    assert!(
        mean < 0.05,
        "{strategy:?} at frame {first} differs from source frame {original} by {mean}"
    );
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with its native AAC encoder on PATH"]
fn aac_edit_matches_uncompressed_song_time_across_seeks_and_the_waveform() -> Result<()> {
    let bytes = encode()?;
    for strategy in [Strategy::Stream, Strategy::Chunks, Strategy::Decode] {
        let loading = Loading {
            strategy: Some(strategy),
            ..Loading::default()
        };
        let recording = Arc::new(Recording::open(bytes.clone(), loading)?);
        assert_eq!(recording.duration(), Some(SECONDS as f64));
        if strategy == Strategy::Decode {
            let peaks = recording.scan(|| false)?.context("waveform")?;
            assert_eq!(peaks.duration(), SECONDS as f64);
            assert_eq!(recording.status(), LoadStatus::Ready);
        }
        let mut track = recording.track()?;
        for second in [8, 0, 10, 1, 8] {
            check_samples(&mut track, second * RATE, second * RATE)?;
        }
        let end = SECONDS * RATE;
        let tail = track.window((end - 1) as f64 / RATE as f64, 0.0..f64::INFINITY)?;
        assert_eq!(tail.first + tail.frames.len(), end);
        assert!(track.window(SECONDS as f64, 0.0..f64::INFINITY)?.frames.is_empty());
        assert_eq!(track.duration(), Some(SECONDS as f64));
    }

    // Rewrite the known edit in this fixture to cut inside two AAC packets.
    let mut bytes = bytes.to_vec();
    let at = bytes.windows(4).position(|t| t == b"elst").context("AAC edit list")?;
    let list = &mut bytes[at + 4..at + 24];
    assert_eq!(&list[..8], &[0, 0, 0, 0, 0, 0, 0, 1]);
    let priming = u32::from_be_bytes(list[12..16].try_into()?) as usize;
    let start = 2 * RATE + 137;
    list[8..12].copy_from_slice(&3000_u32.to_be_bytes());
    list[12..16].copy_from_slice(&u32::try_from(start + priming)?.to_be_bytes());
    let cut: Arc<[u8]> = Arc::from(bytes.as_slice());
    let mut decoded = Track::open(cut.clone())?;
    assert_eq!(decoded.strategy(), Strategy::Decode);
    let mut stream = Track::cached(cut.clone(), 0)?;
    let waveform = Track::waveform(cut, || false)?.context("cropped waveform")?;
    assert_eq!(waveform.duration(), 3.0);
    for track in [&mut decoded, &mut stream] {
        assert_eq!(track.duration(), Some(3.0));
        for first in [2 * RATE, 0, RATE, 3 * RATE - 1024] {
            check_samples(track, first, first + start)?;
        }
        assert!(track.window(3.0, 0.0..f64::INFINITY)?.frames.is_empty());
    }

    // Without a declared edit, the decoder must preserve the raw media timeline.
    bytes[at..at + 4].copy_from_slice(b"free");
    let mut raw = Track::open(bytes.into())?;
    assert_eq!(raw.duration(), Some((SECONDS * RATE + priming) as f64 / RATE as f64));
    check_samples(&mut raw, priming + RATE, RATE)?;
    Ok(())
}
