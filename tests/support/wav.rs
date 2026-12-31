//! Build 16-bit PCM WAV files for the audio tests, so no recording needs to be kept in the repository.

/// Return a WAV file with `channels` interleaved 16-bit channels at `rate` Hz that holds `samples`.
///
/// The header is always 44 bytes, so a test can change the samples in place after that offset.
pub(crate) fn pcm16(rate: u32, channels: u16, samples: impl IntoIterator<Item = i16>) -> Vec<u8> {
    let body: Vec<u8> = samples.into_iter().flat_map(i16::to_le_bytes).collect();
    let size = u32::try_from(body.len()).expect("a test recording under 4 GiB");
    let block = channels * 2;
    let mut data = b"RIFF".to_vec();
    data.extend_from_slice(&(36 + size).to_le_bytes());
    data.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0");
    data.extend_from_slice(&channels.to_le_bytes());
    data.extend_from_slice(&rate.to_le_bytes());
    data.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
    data.extend_from_slice(&block.to_le_bytes());
    data.extend_from_slice(b"\x10\0data");
    data.extend_from_slice(&size.to_le_bytes());
    data.extend(body);
    data
}
