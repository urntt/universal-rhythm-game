use anyhow::Context;
use std::io::Read;
use std::path::Path;

use super::*;

use crate::music_source::{Work, mp4_edit};
use symphonia::core::codecs::{CODEC_TYPE_AAC, CodecParameters};
use symphonia::core::units::TimeBase;

fn work(track: &Track) -> Work {
    let Source::Live(reader) = &track.source else {
        unreachable!("expected a live decoder")
    };
    reader.stream.work
}

fn unary() -> Result<Arc<[u8]>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/songs/unary/Unary.adx");
    let mut package = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut music = Vec::new();
    package.by_name("Unary/track.ogg")?.read_to_end(&mut music)?;
    Ok(music.into())
}

#[test]
fn a_complete_unary_scan_applies_the_sample_peak_limit_and_survives_policy_changes() -> Result<()> {
    let music = Recording::open(unary()?, Loading::default())?;
    assert!(music.scan(|| true)?.is_none());
    assert_eq!(music.level(), None);
    music.scan(|| false)?.context("complete scan")?;
    let level = music.level().context("integrated music level")?;
    // Cross-checked against the independent FFmpeg ebur128 decoder.
    assert!((level.integrated_lufs() + 13.9).abs() < 0.11, "{level:?}");
    assert!((20.0 * level.sample_peak().log10() + 1.2).abs() < 0.11, "{level:?}");
    assert!((level.gain() * level.sample_peak() - 1.0).abs() < 1e-9);
    assert_eq!(
        music
            .with_loading(Loading {
                strategy: Some(Strategy::Stream),
                ..Loading::default()
            })
            .level(),
        Some(level)
    );
    Ok(())
}

fn visit(track: &mut Track, at: f64, bounds: Range<f64>) -> Result<Stereo> {
    let index = (at * f64::from(track.rate().get())) as usize;
    let window = track.window(at, bounds)?;
    Ok(window.frames[index - window.first])
}

#[test]
fn a_validated_song_waits_for_the_first_in_range_sample_to_decode_its_playback_window() -> Result<()> {
    let source = unary()?;
    let mut reference = Track::open(source.clone())?;
    let beginning = work(&reference);
    let first = visit(&mut reference, 0.0, 0.0..f64::INFINITY)?;
    let expected = visit(&mut reference, 68.25, 0.0..f64::INFINITY)?;
    for strategy in [
        None,
        Some(Strategy::Stream),
        Some(Strategy::Chunks),
        Some(Strategy::Decode),
    ] {
        let recording = Arc::new(Recording::open(
            source.clone(),
            Loading {
                strategy,
                ..Loading::default()
            },
        )?);
        let mut track = recording.track()?;
        assert_eq!(work(&track), Work::default());
        assert!(track.window(-0.5, -2.0..10.0)?.frames.is_empty());
        assert!(track.window(180.0, 0.0..f64::INFINITY)?.frames.is_empty());
        assert_eq!(work(&track), Work::default());
        assert_eq!(visit(&mut track, 68.25, 0.0..f64::INFINITY)?, expected);
        assert_eq!(work(&track).seeks, 1);
        assert_eq!(work(&track).frames, work(&reference).frames - beginning.frames);
        let mut start = recording.track()?;
        assert_eq!(visit(&mut start, 0.0, 0.0..f64::INFINITY)?, first);
        assert_eq!(work(&start), beginning);
    }
    Ok(())
}

#[test]
fn aac_noise_substitution_restarts_on_repeated_seeks_and_cache_eviction() -> Result<()> {
    // One synthetic 44.1 kHz mono ADTS frame. The AAC-LC single channel element
    // uses gain 172 and one long-window band with the noise codebook (13),
    // neutral energy delta, no pulse, TNS or gain control, then ID_END.
    const FRAME: [u8; 14] = [
        0xff, 0xf1, 0x50, 0x40, 0x01, 0xdf, 0xfc, 0x01, 0x58, 0x00, 0xb4, 0x30, 0x01, 0xc0,
    ];
    let data: Arc<[u8]> = FRAME.repeat(512).into();
    let segment = |track: &mut Track, at: f64| -> Result<Vec<Stereo>> {
        let first = (at * f64::from(track.rate().get())) as usize;
        let window = track.window(at, 0.0..f64::INFINITY)?;
        let offset = first - window.first;
        Ok(window.frames[offset..offset + 4096].to_vec())
    };
    let one_chunk = 2 * 44_100 * size_of::<Stereo>();
    for mut track in [Track::open(data.clone())?, Track::cached(data, one_chunk)?] {
        let intro = segment(&mut track, 0.0)?;
        let middle = segment(&mut track, 4.5)?;
        assert!(middle.iter().any(|frame| frame[0].abs() > 0.001));
        for away in [8.5, 2.375, 9.0] {
            segment(&mut track, away)?;
            let repeated = segment(&mut track, 4.5)?;
            let error = middle
                .iter()
                .zip(&repeated)
                .map(|(a, b)| (a[0] - b[0]).abs())
                .fold(0.0, f32::max);
            assert!(
                error < 1e-6,
                "after {away} s, {:?} changed by {error}",
                track.strategy()
            );
        }
        assert_eq!(segment(&mut track, 0.0)?, intro);
    }
    Ok(())
}

#[test]
fn retry_uses_the_warm_source_but_rebuilds_the_mix_at_the_audible_sample() -> Result<()> {
    // A typed rate can fall between the listed ones (D814).
    for speed in [1.5, 1.37, 0.83] {
        retry_at(speed)?;
    }
    Ok(())
}

fn retry_at(speed: f64) -> Result<()> {
    use crate::Player;
    use crate::audio::{Controls, Mixer, Plan};

    let recording = Arc::new(Recording::open(unary()?, Loading::default())?);
    let mut player = Player::read(b"&first=68.25\n&inote_5=(120){1}1,2,3,4,E\n", None, None)?;
    player.set_loop(0.0, Some((68.25, 72.25)))?;
    player.seek(0.0, 68.25)?;
    player.set_rate(0.0, speed)?;
    player.play(0.0);

    let mut old = Mixer::new(Some(recording.track()?), 48_000)?;
    old.apply(Plan::new(&player, Controls::default()), 0.0)?;
    old.render(&mut [[0.0; 2]; 2560])?;
    let mut current = old.into_track().context("missing playback cursor")?;
    let warm = work(&current);
    assert!(warm.frames > 0 && warm.seeks > 0);

    // Resume inside the prefetched audio. Include a rate fallback and keep
    // the same source cursor, without the old output clock, cues or grains.
    for rate in [48_000, 44_100] {
        player.seek(0.0, 68.255)?;
        let render = |track| -> Result<_> {
            let mut next = Mixer::new(Some(track), rate)?;
            next.apply(Plan::new(&player, Controls::default()), 0.0)?;
            let mut frames = [[0.0; 2]; 512];
            next.render(&mut frames)?;
            Ok((next.into_track().context("missing source after retry")?, frames))
        };
        let (resumed, actual) = render(current)?;
        assert_eq!(work(&resumed), warm);
        let (fresh, reference) = render(recording.track()?)?;
        assert!(work(&fresh).frames > 0);
        assert!(reference.iter().any(|f| *f != [0.0; 2]));
        assert_eq!(actual, reference);
        current = resumed;
    }
    Ok(())
}

#[test]
fn automatic_playback_keeps_a_warmed_practice_loop_without_redecoding_it() -> Result<()> {
    let source = unary()?;
    let recording = Arc::new(Recording::open(source.clone(), Loading::default())?);
    let mut track = recording.track()?;
    assert_eq!(track.strategy(), Strategy::Stream);
    let start = 68.25;
    let bounds = start..72.25;
    let first = visit(&mut track, start, bounds.clone())?;
    let rate = track.rate().get() as usize;
    // The first read must not decode the entire loop just to start playback.
    assert!(work(&track).frames < 2 * rate);
    let lap = |track: &mut Track| -> Result<Vec<Stereo>> {
        (0..256)
            .map(|i| visit(track, start + f64::from(i) / 64.0, bounds.clone()))
            .collect()
    };
    let expected = lap(&mut track)?;
    assert_eq!(expected[0], first);
    let warmed = work(&track);
    assert_eq!(lap(&mut track)?, expected);
    assert_eq!(work(&track), warmed);

    // Entering halfway cannot force the decoder to read everything before the seek.
    let mut halfway = Track::open(source)?;
    assert_eq!(visit(&mut halfway, 70.25, bounds.clone())?, expected[128]);
    assert!(work(&halfway).frames < 2 * rate);
    assert_eq!(lap(&mut halfway)?, expected);
    let warmed = work(&halfway);
    assert_eq!(lap(&mut halfway)?, expected);
    assert_eq!(work(&halfway), warmed);
    Ok(())
}

#[test]
fn changing_a_live_stream_trims_a_warm_loop_and_can_keep_it_again() -> Result<()> {
    let song = Arc::new(Recording::open(unary()?, Loading::default())?);
    let mut track = song.track()?;
    let rate = track.rate().get() as usize;
    let bounds = 68.25..72.25;
    let lap = |track: &mut Track| -> Result<Vec<Stereo>> {
        (0..256)
            .map(|i| visit(track, bounds.start + f64::from(i) / 64.0, bounds.clone()))
            .collect()
    };
    let reference = lap(&mut track)?;
    for loading in [
        Loading {
            strategy: Some(Strategy::Stream),
            ..Loading::default()
        },
        Loading {
            strategy: None,
            budget: (4 * rate - 1) * size_of::<Stereo>(),
        },
    ] {
        let warm = work(&track);
        assert_eq!(lap(&mut track)?, reference);
        assert_eq!(work(&track), warm);

        // Shrink around a cache hit in the middle, keeping both time-stretch grains.
        let middle = (bounds.start + bounds.end) / 2.0;
        let sample = visit(&mut track, middle, bounds.clone())?;
        track.update_stream_loading(loading);
        let window = track.window(middle, bounds.clone())?;
        assert!(window.frames.len() < 4 * rate);
        assert!(window.first <= ((middle - OVERLAP) * rate as f64).ceil() as usize);
        assert!(window.first + window.frames.len() > ((middle + OVERLAP) * rate as f64) as usize);
        assert_eq!(visit(&mut track, middle, bounds.clone())?, sample);
        assert_eq!(work(&track), warm);
        assert_eq!(lap(&mut track)?, reference);
        let once = work(&track);
        assert!(once.seeks > warm.seeks);
        assert_eq!(lap(&mut track)?, reference);
        assert!(work(&track).seeks > once.seeks);

        track.update_stream_loading(Loading::default());
        assert_eq!(lap(&mut track)?, reference);
    }
    let warm = work(&track);
    assert_eq!(lap(&mut track)?, reference);
    assert_eq!(work(&track), warm);
    Ok(())
}

#[test]
fn automatic_loops_stop_at_the_short_track_limit_or_the_pcm_budget() -> Result<()> {
    let song = Arc::new(Recording::open(unary()?, Loading::default())?);
    let rate = song.track()?.rate().get() as usize;
    let bytes = |frames: usize| frames * size_of::<Stereo>();
    let limit = (Limits::default().decode_seconds * rate as f64) as usize;
    for (span, budget, retained) in [
        (limit, bytes(limit), true),
        (limit + 1, bytes(limit + 1), false),
        (4 * rate, bytes(4 * rate), true),
        (4 * rate, bytes(4 * rate) - 1, false),
        (2 * rate, 0, true),
    ] {
        let loading = Loading { strategy: None, budget };
        let mut track = Arc::new(song.with_loading(loading)).track()?;
        let start = 64 * rate;
        let seconds = |frame: usize| frame as f64 / rate as f64;
        let bounds = seconds(start)..seconds(start + span);
        let first = visit(&mut track, bounds.start, bounds.clone())?;
        for frame in (start..start + span).step_by(rate / 4) {
            visit(&mut track, seconds(frame), bounds.clone())?;
        }
        let warmed = work(&track);
        assert_eq!(visit(&mut track, bounds.start, bounds)?, first);
        assert_eq!(work(&track) == warmed, retained, "span={span}, budget={budget}");
    }
    Ok(())
}

#[test]
fn streaming_keeps_short_loops_in_the_window_but_long_loops_still_slide() -> Result<()> {
    let source = unary()?;
    let mut reference = Track::open(source.clone())?;
    let streaming = Loading {
        strategy: Some(Strategy::Stream),
        ..Loading::default()
    };
    let mut track = Arc::new(Recording::open(source, streaming)?).track()?;
    assert_eq!(track.strategy(), Strategy::Stream);
    for (start, ticks) in [(68.25, 56), (5.75, 128), (105.5, 8), (53.25, 129)] {
        let bounds = start..start + f64::from(ticks) / 64.0;
        let lap = |track: &mut Track| -> Result<Vec<Stereo>> {
            (0..ticks)
                .map(|i| visit(track, start + f64::from(i) / 64.0, bounds.clone()))
                .collect()
        };
        let first = lap(&mut track)?;
        let warmed = work(&track);
        assert_eq!(lap(&mut track)?, first);
        if bounds.end - bounds.start <= Limits::default().chunk_seconds {
            assert_eq!(work(&track), warmed, "started at {start}");
        } else {
            assert!(work(&track).seeks > warmed.seeks);
        }
        // Releasing the loop restores the samples on both sides of the old bounds.
        for at in [bounds.end + 0.0625, bounds.start - 0.125] {
            let actual = visit(&mut track, at, 0.0..f64::INFINITY)?;
            let expected = visit(&mut reference, at, 0.0..f64::INFINITY)?;
            for (a, b) in actual.into_iter().zip(expected) {
                assert!((a - b).abs() < 1e-5, "at {at}: {a} vs {b}");
            }
        }
    }
    Ok(())
}

#[test]
fn repeated_unary_seeks_and_loops_need_no_more_packets_after_warmup() -> Result<()> {
    let source = unary()?;
    for looping in [false, true] {
        let mut track = Track::cached(source.clone(), 8 * 1024 * 1024)?;
        let sample = |track: &mut Track| -> Result<Vec<Stereo>> {
            if looping {
                (0..128)
                    .map(|tick| visit(track, 67.5 + f64::from(tick) / 64.0, 67.5..69.5))
                    .collect()
            } else {
                [5.75, 68.25, 145.125, 68.25]
                    .into_iter()
                    .map(|at| visit(track, at, 0.0..f64::INFINITY))
                    .collect()
            }
        };
        let expected = sample(&mut track)?;
        assert!(expected.iter().flatten().any(|s| s.abs() > 0.001));
        let warm = work(&track);
        assert_eq!(warm.seeks, if looping { 1 } else { 3 });
        for _ in 1..5 {
            assert_eq!(sample(&mut track)?, expected);
            assert_eq!(work(&track), warm);
        }
    }
    Ok(())
}

#[test]
fn disjoint_regions_do_not_fill_gaps_until_the_missing_frames_arrive() -> Result<()> {
    let mut cache = Cache::new(NonZeroU32::new(8).context("rate")?, size_of::<Stereo>() * 32).context("two blocks")?;
    let samples: Vec<Stereo> = (0..32).map(|i| [i as f32; 2]).collect();
    let mut out = Vec::new();
    cache.save(12, &samples[12..23])?;
    cache.save(4, &samples[4..8])?;
    cache.append(4..20, &mut out);
    assert_eq!(out, samples[4..8]);
    cache.append(9..23, &mut out);
    assert_eq!(out.len(), 4);
    cache.save(7, &samples[7..14])?;
    cache.append(8..31, &mut out);
    assert_eq!(out, samples[4..23]);
    Ok(())
}

#[test]
fn a_recently_read_chunk_survives_eviction_and_recycled_frames_stay_hidden() -> Result<()> {
    let mut cache =
        Cache::new(NonZeroU32::new(4).context("rate")?, size_of::<Stereo>() * 23).context("two whole blocks")?;
    let mut out = Vec::new();
    cache.save(0, &[[1.0; 2]; 8])?;
    cache.save(8, &[[2.0; 2]; 8])?;
    cache.append(0..2, &mut out);
    cache.save(18, &[[3.0; 2]; 3])?;
    cache.append(8..16, &mut out);
    cache.append(16..24, &mut out);
    cache.append(0..1, &mut out);
    assert_eq!(out, [[1.0; 2]; 3]);
    cache.append(18..24, &mut out);
    assert_eq!(&out[3..], [[3.0; 2]; 3]);
    Ok(())
}

#[test]
fn a_cached_tail_ends_at_the_last_sample_and_a_partial_hit_continues_at_the_gap() -> Result<()> {
    let source = unary()?;
    let mut track = Track::cached(source.clone(), 8 * 1024 * 1024)?;
    let mut stream = Track::open(source)?;
    let tail = track.duration().context("duration")? - 0.08;
    for at in [tail, 5.5, tail, 5.5, 5.875, 6.0, 6.375, 7.0, tail] {
        let actual = visit(&mut track, at, 0.0..f64::INFINITY)?;
        let expected = visit(&mut stream, at, 0.0..f64::INFINITY)?;
        for (a, b) in actual.into_iter().zip(expected) {
            assert!((a - b).abs() < 1e-5, "at {at}: {a} vs {b}");
        }
        assert_eq!(track.duration(), stream.duration());
    }
    let end = track.duration().context("known endpoint")?;
    assert!(track.window(end, 0.0..f64::INFINITY)?.frames.is_empty());
    Ok(())
}

#[test]
fn streaming_spreads_packet_work_without_losing_the_stretch_overlap() -> Result<()> {
    let song = Arc::new(Recording::open(unary()?, Loading::default())?);
    let mut track = song.track()?;
    let rate = track.rate().get() as usize;
    // This Ogg has packets of at most 1,024 frames. Leave headroom for a final
    // packet, but never decode another tenth of a second for a single refill.
    let overlap = (OVERLAP * rate as f64).ceil() as usize;
    let mut peak = 0;
    for at in (0..rate * 12).step_by(256) {
        let before = work(&track);
        let seconds = at as f64 / rate as f64;
        let window = track.window(seconds, 0.0..f64::INFINITY)?;
        let sample = (seconds * rate as f64) as usize;
        assert!(window.first <= sample.saturating_sub(overlap));
        assert!(window.first + window.frames.len() > sample + overlap);
        let decoded = work(&track).frames - before.frames;
        if at == 0 {
            assert!(decoded <= overlap + rate / 10, "initially decoded {decoded} frames");
        } else {
            peak = peak.max(decoded);
        }
    }
    assert_eq!(work(&track).seeks, 0);
    assert!(peak > 0 && peak <= rate / 10, "decoded {peak} frames in one refill");
    Ok(())
}

#[test]
fn an_mp4_edit_applies_only_to_aac_that_symphonia_does_not_already_compensate() {
    let atom = |kind: &[u8; 4], body: &[u8]| [(body.len() as u32 + 8).to_be_bytes().as_slice(), kind, body].concat();
    let mut movie = vec![0; 12];
    movie.extend(1000_u32.to_be_bytes());
    let mut media = vec![1];
    media.extend([0; 19]);
    media.extend(44_100_u32.to_be_bytes());
    media.extend(200_000_u64.to_be_bytes());
    let mut list = vec![0, 0, 0, 0, 0, 0, 0, 1];
    for word in [2000, 512, 1 << 16] {
        list.extend(u32::to_be_bytes(word));
    }
    let header = [atom(b"mdhd", &media), atom(b"hdlr", b"\0\0\0\0\0\0\0\0soun")].concat();
    let track = [atom(b"mdia", &header), atom(b"edts", &atom(b"elst", &list))].concat();
    let bytes = atom(b"moov", &[atom(b"mvhd", &movie), atom(b"trak", &track)].concat());
    let rate = NonZeroU32::new(44_100).unwrap();
    let mut params = CodecParameters::new();
    params.codec = CODEC_TYPE_AAC;
    params
        .with_time_base(TimeBase::new(1, rate.get()))
        .with_n_frames(200_000);
    assert_eq!(mp4_edit(&bytes, 0, &params, rate), Some(512..88_712));
    assert_eq!(mp4_edit(&bytes, 0, &params, NonZeroU32::new(48_000).unwrap()), None);
    params.delay = Some(512);
    assert_eq!(mp4_edit(&bytes, 0, &params, rate), None);
    params.delay = None;
    params.padding = Some(100);
    assert_eq!(mp4_edit(&bytes, 0, &params, rate), None);
    params.padding = None;
    params.start_ts = 1;
    assert_eq!(mp4_edit(&bytes, 0, &params, rate), None);
    params.start_ts = 0;
    params.codec = symphonia::core::codecs::CODEC_TYPE_MP3;
    assert_eq!(mp4_edit(&bytes, 0, &params, rate), None);
}
