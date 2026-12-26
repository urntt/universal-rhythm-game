// The browser may trim the Xing/LAME delay in one decoder but retain it in another.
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

function layer3(bytes, offset) {
    // Skip protected, free-format and reserved headers.
    if (offset + 4 > bytes.length || bytes[offset] !== 0xff || (bytes[offset + 1] & 0xe7) !== 0xe3) return;
    const version = (bytes[offset + 1] >> 3) & 3;
    if (version === 1) return;
    const full = version === 3;
    const code = bytes[offset + 2];
    const rate = RATES[(code >> 2) & 3] / (full ? 1 : version === 2 ? 2 : 4);
    const rates = full ? MPEG1_KBPS : MPEG2_KBPS;
    const kbps = rates[code >> 4];
    if (!rate || !kbps) return;
    const samples = full ? 1152 : 576;
    const size = Math.floor(samples * 125 * kbps / rate) + ((code >> 1) & 1);
    if (offset + size > bytes.length) return;
    return { rate, samples, kbps, size };
}

// Read only the metadata frame during load. Inspect the payload after
// waveform analysis and only for songs that fit the local copy budget.
export function mp3Timing(bytes) {
    const start = firstFrame(bytes);
    if (start == null) return;
    const header = layer3(bytes, start);
    if (!header) return;
    const { rate, samples, size } = header;
    const frame = bytes.subarray(start);
    const full = samples === 1152;
    const mono = frame[3] >> 6 === 3;
    const tag = 4 + (full ? (mono ? 17 : 32) : (mono ? 9 : 17));
    if (size < tag + 12) return;
    const view = new DataView(frame.buffer, frame.byteOffset, size);
    const word = (at) => String.fromCharCode(...frame.subarray(at, at + 4));
    if (!["Xing", "Info"].includes(word(tag))) return;
    const flags = view.getUint32(tag + 4);
    if (!(flags & 1) || flags > 15) return;
    const count = view.getUint32(tag + 8);
    const encoder = tag + 12 + (flags & 2 ? 4 : 0) + (flags & 4 ? 100 : 0) + (flags & 8 ? 4 : 0);
    if (encoder + 24 > size || !["LAME", "Lavc", "Lavf"].includes(word(encoder))) return;
    const length = flags & 2 ? view.getUint32(tag + 12) : frame.length;
    const smallest = Math.floor(samples * 125 * (full ? MPEG1_KBPS : MPEG2_KBPS)[1] / rate);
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

// A Xing tag alone does not prove VBR. Check that the audio frames
// account for both the declared byte range and the raw sample count.
// A changing padding slot at a fixed bitrate is still CBR.
export function variableMp3(bytes, timing) {
    const [start, end] = timing.payload;
    let kbps, variable = false, samples = 0;
    for (let offset = start; offset < end;) {
        const frame = layer3(bytes, offset);
        if (!frame || frame.rate !== timing.rate || offset + frame.size > end) return false;
        kbps ??= frame.kbps;
        if (kbps !== frame.kbps) variable = true;
        samples += frame.samples;
        offset += frame.size;
    }
    return variable && samples === Math.round(timing.raw * timing.rate);
}

export function verifiedMp3(timing, decoded) {
    const error = Math.abs(decoded.duration - timing.duration) * Math.min(decoded.sampleRate, timing.rate);
    return error <= ROUNDING_FRAMES || !!retainedPadding(timing, decoded.duration, decoded.sampleRate);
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
