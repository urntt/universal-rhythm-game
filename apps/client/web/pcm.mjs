import { retainedPadding, verifiedMp3 } from "./mp3.mjs";

// Some media elements reject a local stream that the independent Web Audio decoder
// can read. Give the element a seekable PCM file with an explicit sample count.
const RATE = 48000;
const HEADER = 44;
const LIMIT = 64 * 1024 * 1024;
const CHUNK = 65536;

function fits(channels, frames) {
    return (channels === 1 || channels === 2) && Number.isSafeInteger(frames)
        && frames > 0 && HEADER + frames * channels * 2 <= LIMIT;
}

export function fitsPreview(channels, duration) {
    return fits(channels, Math.ceil(duration * RATE));
}

function header(output, channels) {
    const view = new DataView(output.buffer);
    const text = (at, word) => output.set(new TextEncoder().encode(word), at);
    text(0, "RIFF");
    view.setUint32(4, output.length - 8, true);
    text(8, "WAVEfmt ");
    view.setUint32(16, 16, true);
    view.setUint16(20, 1, true);
    view.setUint16(22, channels, true);
    view.setUint32(24, RATE, true);
    view.setUint32(28, RATE * channels * 2, true);
    view.setUint16(32, channels * 2, true);
    view.setUint16(34, 16, true);
    text(36, "data");
    view.setUint32(40, output.length - HEADER, true);
    return view;
}

export async function temporaryPcm(bytes, analysis, current) {
    // Check the existing low-rate analysis before requesting a second, full-rate
    // decode. A resampler can round the length, so check the real frame count too.
    const { decodedDuration = analysis.duration, channels, end: editEnd = Infinity } = analysis;
    if (!current() || !fitsPreview(channels, decodedDuration)) return;
    const context = new OfflineAudioContext(channels, 1, RATE);
    const input = analysis.framesOnly ? bytes.slice(...analysis.mp3.payload) : bytes.slice();
    const decoded = await context.decodeAudioData(input.buffer);
    if (!current() || decoded.sampleRate !== RATE || decoded.numberOfChannels !== channels
        || !fits(channels, decoded.length)) return;
    const trim = retainedPadding(analysis.mp3, decoded.duration, RATE);
    if (analysis.framesOnly && !trim) return;
    if (analysis.seekCopy && !verifiedMp3(analysis.mp3, decoded)) return;
    const first = Math.round((trim?.start ?? 0) * RATE);
    const frames = Math.min(decoded.length - first, Math.round((trim?.duration ?? editEnd) * RATE));
    if (!fits(channels, frames)) return;
    const tracks = Array.from({ length: channels }, (_, i) => decoded.getChannelData(i));
    const output = new Uint8Array(HEADER + frames * channels * 2);
    const view = header(output, channels);
    for (let start = 0; start < frames; start += CHUNK) {
        if (start) {
            // Let a new selection cancel the work before committing a large Blob.
            if (globalThis.scheduler?.yield) await globalThis.scheduler.yield();
            else await new Promise((resume) => setTimeout(resume, 0));
            if (!current()) return;
        }
        const end = Math.min(start + CHUNK, frames);
        for (let channel = 0; channel < channels; ++channel) {
            const track = tracks[channel];
            let offset = HEADER + (start * channels + channel) * 2;
            for (let i = start; i < end; ++i) {
                const value = Math.round(track[first + i] * 32768);
                view.setInt16(offset, value > 32767 ? 32767 : value < -32768 ? -32768 : value, true);
                offset += channels * 2;
            }
        }
    }
    return output;
}
