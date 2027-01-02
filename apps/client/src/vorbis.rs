//! A bounded, offline fallback when both browser decoders reject a Vorbis track.

use std::io::{Cursor, ErrorKind};

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::CODEC_TYPE_VORBIS;
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;

use crate::choices::CHOICES;

/// The browser worker checks page boundaries and the final granule before calling this.
/// Require the independent demuxer and every decoded packet to agree with that layout.
pub(crate) fn decode(bytes: Vec<u8>, rate: u32, channels: usize, frames: usize) -> Option<Vec<u8>> {
    let size = frames.checked_mul(channels)?.checked_mul(size_of::<i16>())?;
    if size == 0
        || size > CHOICES.preview_audio_bytes
        || bytes.len() > CHOICES.preview_audio_bytes
        || !bytes.starts_with(b"OggS")
        || !matches!(channels, 1 | 2)
        || rate != 48_000
    {
        return None;
    }
    let media = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let options = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };
    let mut source = symphonia::default::get_probe()
        .format(&Default::default(), media, &options, &Default::default())
        .ok()?
        .format;
    let [track] = source.tracks() else { return None };
    let params = &track.codec_params;
    if params.codec != CODEC_TYPE_VORBIS
        || params.sample_rate != Some(rate)
        || params.channels?.count() != channels
        || params.n_frames != Some(frames as u64)
    {
        return None;
    }
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(params, &Default::default())
        .ok()?;
    let mut output = Vec::new();
    output.try_reserve_exact(size).ok()?;
    loop {
        let packet = match source.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => break,
            Err(_) => return None,
        };
        if packet.track_id() != id {
            return None;
        }
        let audio = decoder.decode(&packet).ok()?;
        let spec = *audio.spec();
        let remaining = (size - output.len()) / (channels * size_of::<i16>());
        if spec.rate != rate || spec.channels.count() != channels || audio.frames() > remaining {
            return None;
        }
        // The first Vorbis packet primes the overlap but has no samples to interleave.
        if audio.frames() == 0 {
            continue;
        }
        let mut chunk = SampleBuffer::<i16>::new(audio.frames() as u64, spec);
        chunk.copy_interleaved_ref(audio);
        for sample in chunk.samples() {
            output.extend_from_slice(&sample.to_le_bytes());
        }
    }
    (output.len() == size).then_some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RPE: &[u8] = include_bytes!("../../../tests/player-checks/audio/rpe.ogg");
    const FRAMES: usize = 16 * 48_000;

    #[test]
    fn exact_vorbis_frames_keep_the_stereo_source_in_little_endian_pcm() {
        let samples = decode(RPE.to_vec(), 48_000, 2, FRAMES).unwrap();
        assert_eq!(samples.len(), FRAMES * 4);
        assert!(samples.as_chunks::<2>().0.iter().any(|s| i16::from_le_bytes(*s) > 500));
    }

    #[test]
    fn vorbis_rejects_disagreeing_lengths_or_channels_and_bounded_output_cannot_overflow() {
        for (channels, frames) in [(2, 0), (2, usize::MAX), (1, FRAMES), (3, FRAMES), (2, FRAMES + 1)] {
            assert!(decode(RPE.to_vec(), 48_000, channels, frames).is_none());
        }
        assert!(decode(RPE.to_vec(), 44_100, 2, FRAMES).is_none());
        assert!(decode(RPE[..RPE.len() - 1].to_vec(), 48_000, 2, FRAMES).is_none());
        assert!(decode(vec![0; 1000], 48_000, 2, FRAMES).is_none());
    }
}
