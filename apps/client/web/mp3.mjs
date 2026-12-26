// Read only the first Layer III frame, after an optional ID3v2 tag. The browser
// may trim the Xing/LAME delay in one decoder but retain it in another.
const RATES = [44100, 48000, 32000];
const MPEG1_KBPS = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
const MPEG2_KBPS = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
// Layer III synthesis delay plus the first output sample, as used by Symphonia.
const DECODER_DELAY = 529;
const ROUNDING_FRAMES = 1.5;

function firstFrame(bytes) {
    if (bytes[0] !== 0x49 || bytes[1] !== 0x44 || bytes[2] !== 0x33) return 0;
    if (bytes.length < 10 || bytes[3] < 2 || bytes[3] > 4) return;
    let length = 0;
    for (const part of bytes.subarray(6, 10)) {
        if (part >= 128) return;
        length = length * 128 + part;
    }
    const footer = bytes[3] === 4 && (bytes[5] & 0x10);
    return 10 + length + (footer ? 10 : 0);
}

export function mp3Timing(bytes) {
    const start = firstFrame(bytes);
    if (start == null || bytes.length < start + 4) return;
    const frame = bytes.subarray(start);
    // Skip protected, free-format and reserved headers. The side information
    // size depends on the MPEG version and mono vs. dual-channel coding.
    if (frame[0] !== 0xff || (frame[1] & 0xe7) !== 0xe3) return;
    const version = (frame[1] >> 3) & 3;
    if (version === 1) return;
    const full = version === 3;
    const rate = RATES[(frame[2] >> 2) & 3] / (full ? 1 : version === 2 ? 2 : 4);
    const rates = full ? MPEG1_KBPS : MPEG2_KBPS;
    const kbps = rates[frame[2] >> 4];
    if (!rate || !kbps) return;
    const samples = full ? 1152 : 576;
    const size = Math.floor(samples * 125 * kbps / rate) + ((frame[2] >> 1) & 1);
    const mono = frame[3] >> 6 === 3;
    const tag = 4 + (full ? (mono ? 17 : 32) : (mono ? 9 : 17));
    if (frame.length < size || size < tag + 12) return;
    const view = new DataView(frame.buffer, frame.byteOffset, size);
    const word = (at) => String.fromCharCode(...frame.subarray(at, at + 4));
    if (!["Xing", "Info"].includes(word(tag))) return;
    const flags = view.getUint32(tag + 4);
    if (!(flags & 1) || flags > 15) return;
    const count = view.getUint32(tag + 8);
    const encoder = tag + 12 + (flags & 2 ? 4 : 0) + (flags & 4 ? 100 : 0) + (flags & 8 ? 4 : 0);
    if (encoder + 24 > size || !["LAME", "Lavc", "Lavf"].includes(word(encoder))) return;
    const length = flags & 2 ? view.getUint32(tag + 12) : frame.length;
    const smallest = Math.floor(samples * 125 * rates[1] / rate);
    if (length > frame.length || length < size + count * smallest) return;
    const delay = view.getUint16(encoder + 21) >> 4;
    const padding = view.getUint16(encoder + 22) & 0xfff;
    const total = samples * count;
    if (delay + padding >= total || padding < DECODER_DELAY) return;
    const duration = (total - delay - padding) / rate;
    const payload = [start + size, start + length];
    return { rate, raw: total / rate, start: (delay + DECODER_DELAY) / rate, duration, payload };
}

// Allow rounding in both sample rates. An unknown length or a decoder
// already returning song time is not evidence that padding should be removed.
export function retainedPadding(timing, seconds, rate = timing?.rate) {
    if (timing && Math.abs(seconds - timing.raw) * Math.min(rate, timing.rate) <= ROUNDING_FRAMES) return timing;
}

// Firefox can remove the end padding of a VBR track more than once.
// Omit the metadata frame only for an unexpectedly short decode. Every
// audio frame must be accounted for before we can trim the raw samples.
export async function retryShortMp3(context, bytes, timing, decoded) {
    const rate = Math.min(decoded.sampleRate, timing.rate);
    const missing = (timing.duration - decoded.duration) * rate;
    if (!Number.isFinite(missing) || missing <= ROUNDING_FRAMES) return;
    try {
        const raw = await context.decodeAudioData(bytes.slice(...timing.payload).buffer);
        if (raw.numberOfChannels === decoded.numberOfChannels && raw.sampleRate === decoded.sampleRate &&
            retainedPadding(timing, raw.duration, rate)) return raw;
    } catch {
        // A browser may need the metadata to recognize the stream. Keep
        // its first result, with the actual decoded duration.
    }
}
