import { retainedPadding, verifiedMp3 } from "./mp3.mjs";
import options from "./options.mjs";
import { intactPages, vorbisCut, vorbisLayout } from "./vorbis.mjs";

// Some media elements reject a local stream that the independent Web Audio decoder
// can read. Give the element a seekable PCM file with an explicit sample count.
export const RATE = 48000;
const HEADER = 44;
const MAX_WAVE_CHUNKS = 64;
// WebKit on macOS rejects a WAV data chunk of eight bytes or less, even with additional metadata.
const MIN_WAVE_DATA_BYTES = 10;
const LIMIT = options.previewAudioBytes;
const CHUNK = 65536;
const PCM_SCALE = 32768;
// Bound both the source sent to the worker and its potentially longer, stretched result.
const MAX_LOOP_FRAMES = 30 * RATE;

function fits(channels, frames) {
    return (channels === 1 || channels === 2) && Number.isSafeInteger(frames)
        && frames > 0 && HEADER + frames * channels * 2 <= LIMIT;
}

export function fitsPreview(channels, duration) {
    return fits(channels, Math.ceil(duration * RATE));
}

// Only accept uncompressed, interleaved PCM with a single data chunk.
// Unknown chunks may describe an edit, another track or a non-linear layout.
function waveLayout(bytes) {
    const word = (at) => String.fromCharCode(...bytes.subarray(at, at + 4));
    if (bytes.length < HEADER || word(0) !== "RIFF" || word(8) !== "WAVE" || word(12) !== "fmt ") return;
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const channels = view.getUint16(22, true);
    const stride = channels * Int16Array.BYTES_PER_ELEMENT;
    if (view.getUint32(4, true) !== bytes.length - 8 || view.getUint32(16, true) !== 16 ||
        view.getUint16(20, true) !== 1 ||
        view.getUint32(24, true) !== RATE || view.getUint32(28, true) !== RATE * stride ||
        view.getUint16(32, true) !== stride || view.getUint16(34, true) !== 16) return;
    let data;
    for (let at = 36, count = 0; at < bytes.length; ++count) {
        const start = at + 8;
        if (count >= MAX_WAVE_CHUNKS || start > bytes.length) return;
        const tag = word(at);
        const size = view.getUint32(at + 4, true);
        at = start + size + size % 2;
        if (at > bytes.length) return;
        if (tag === "JUNK" || (tag === "LIST" && size >= 4 && word(start) === "INFO")) continue;
        const frames = size / stride;
        if (data || tag !== "data" || !fits(channels, frames)) return;
        data = { wave: { start, stride, size: bytes.length }, channels, frames, overlap: 0 };
    }
    return data;
}

// An early layout can authorize a bounded excerpt while the independent
// decoder builds the waveform. It never authorizes a full-rate song decode.
export function previewLayout(bytes) {
    if (bytes.length > LIMIT) return;
    const layout = waveLayout(bytes) ?? vorbisLayout(bytes, RATE);
    if (layout && fits(layout.channels, layout.frames)) return layout;
}

export function verifiedLayout(layout, decoded) {
    if (!layout || decoded.numberOfChannels !== layout.channels ||
        !fitsPreview(decoded.numberOfChannels, decoded.duration)) return;
    // The low-rate waveform may round its last sample in either direction.
    if (Math.abs(decoded.duration * RATE - layout.frames) <= Math.ceil(RATE / decoded.sampleRate)) return layout;
}

export function fitsLoop(frames, tempo) {
    return Number.isSafeInteger(frames) && frames > 0 && frames <= MAX_LOOP_FRAMES &&
        Number.isFinite(tempo) && tempo > 0 && Math.round(frames / tempo) <= MAX_LOOP_FRAMES;
}

// Find the first sample whose timestamp is at least the boundary. Multiplication
// alone can round an exact sample up, or hide a time just after the sample.
function atOrAfter(seconds) {
    const near = Math.round(seconds * RATE);
    return near / RATE < seconds ? near + 1 : near;
}

export function loopRange(start, stop, tempo) {
    const first = atOrAfter(start);
    const last = atOrAfter(stop);
    if (start >= 0 && Number.isSafeInteger(last) && fitsLoop(last - first, tempo)) return [first, last];
}

function header(output, channels, size = output.length) {
    const view = new DataView(output.buffer);
    const text = (at, word) => output.set(new TextEncoder().encode(word), at);
    text(0, "RIFF");
    view.setUint32(4, size - 8, true);
    text(8, "WAVEfmt ");
    view.setUint32(16, 16, true);
    view.setUint16(20, 1, true);
    view.setUint16(22, channels, true);
    view.setUint32(24, RATE, true);
    view.setUint32(28, RATE * channels * 2, true);
    view.setUint16(32, channels * 2, true);
    view.setUint16(34, 16, true);
    text(36, "data");
    view.setUint32(40, size - HEADER, true);
    return view;
}

// Aim for 5 ms bins when zooming. Keep short clips detailed without empty bins and cap storage at 150 KiB.
export function peakCount(frames, duration) {
    return Math.min(Math.max(1, frames), 38_400, Math.max(2400, Math.ceil(duration * 200)));
}

// A short-lived worker takes the expensive path only when neither browser decoder accepts the track.
export function vorbisPreview(bytes, decode) {
    const layout = previewLayout(bytes);
    if (!layout?.vorbis || !intactPages(bytes, layout.vorbis)) return;
    const { channels, frames } = layout;
    const samples = decode(bytes, RATE, channels, frames);
    const stride = channels * Int16Array.BYTES_PER_ELEMENT;
    if (samples?.length !== frames * stride) return;
    const duration = frames / RATE;
    const peaks = new Float32Array(peakCount(frames, duration));
    const view = new DataView(samples.buffer, samples.byteOffset, samples.length);
    let offset = 0;
    for (let i = 0; i < peaks.length; ++i) {
        const stop = Math.ceil((i + 1) * frames / peaks.length) * stride;
        let peak = 0;
        for (; offset < stop; offset += 2) peak = Math.max(peak, Math.abs(view.getInt16(offset, true)));
        peaks[i] = peak / PCM_SCALE;
    }
    return { samples, channels, duration, peaks };
}

// Only the header needs new storage before creating the local Blob. The worker transferred the samples.
export function vorbisPcm({ samples, channels, duration }) {
    const stride = channels * Int16Array.BYTES_PER_ELEMENT;
    const frames = samples.length / stride;
    if (!fits(channels, frames) || duration !== frames / RATE) throw Error("Invalid Vorbis preview");
    const prefix = new Uint8Array(HEADER);
    header(prefix, channels, HEADER + samples.length);
    return new Blob([prefix, samples], { type: "audio/wav" });
}

async function decodePreview(bytes, analysis, current) {
    // Check the existing low-rate analysis before requesting a second, full-rate
    // decode. A resampler can round the length, so check the real frame count too.
    const { decodedDuration = analysis.duration, channels, end: editEnd = Infinity } = analysis;
    if (!current() || !fitsPreview(channels, decodedDuration)) return;
    const context = new OfflineAudioContext(channels, 1, RATE);
    const input = analysis.framesOnly ? bytes.slice(...analysis.mp3.payload) : bytes.slice();
    const buffer = input.buffer ?? await input.arrayBuffer();
    if (!current()) return;
    const decoded = await context.decodeAudioData(buffer);
    if (!current() || decoded.sampleRate !== RATE || decoded.numberOfChannels !== channels
        || !fits(channels, decoded.length)) return;
    const trim = retainedPadding(analysis.mp3, decoded.duration, RATE);
    if (analysis.framesOnly && !trim) return;
    if (analysis.seekCopy && !verifiedMp3(analysis.mp3, decoded)) return;
    const first = Math.round((trim?.start ?? 0) * RATE);
    const frames = Math.min(decoded.length - first, Math.round((trim?.duration ?? editEnd) * RATE));
    if (!fits(channels, frames)) return;
    return { decoded, first, frames };
}

// Keep only the selected samples after either decode. The stretcher must
// never see material before A or at and after B, even when playback is paused.
function crop(decoded, start, end) {
    return Array.from({ length: decoded.numberOfChannels }, (_, channel) =>
        decoded.getChannelData(channel).slice(start, end));
}

// Browsers scale positive PCM samples differently. Keep their exact
// conversion by giving the same decoder an unmodified range of source bytes.
async function waveCut(blob, { channels, wave, frames }, [start, end], current) {
    if (wave.size !== blob.size || end > frames || end - start === frames || !current()) return;
    const from = wave.start + start * wave.stride;
    const size = (end - start) * wave.stride;
    const data = blob.slice(from, from + size);
    if (data.size !== size) return;
    // Pad the decoder input to whole frames. Never read a neighboring sample from the source.
    // sectionSamples trims this synthetic tail before exposing the selection to playback.
    const framesToDecode = Math.max(end - start, Math.ceil(MIN_WAVE_DATA_BYTES / wave.stride));
    const payload = framesToDecode * wave.stride;
    const prefix = new Uint8Array(HEADER);
    header(prefix, channels, HEADER + payload);
    const parts = [prefix, data];
    if (payload > size) parts.push(new Uint8Array(payload - size));
    const buffer = await new Blob(parts).arrayBuffer();
    if (current()) return { buffer, base: start, frames: framesToDecode };
}

async function sectionSamples(blob, layout, range, current) {
    const { channels, wave, vorbis } = layout;
    const [start, end] = range;
    const cut = wave
        ? await waveCut(blob, layout, range, current)
        : await vorbisCut(blob, vorbis, range, current);
    if (!cut || !current() || !fits(channels, cut.frames)) return;
    const context = new OfflineAudioContext(channels, 1, RATE);
    const decoded = await context.decodeAudioData(cut.buffer);
    // Some decoders round the final page differently. Never infer which
    // end to trim if even one sample is unaccounted for.
    if (!current() || decoded.sampleRate !== RATE || decoded.numberOfChannels !== channels ||
        decoded.length !== cut.frames) return;
    return crop(decoded, start - cut.base, end - cut.base);
}

export async function loopSamples(blob, analysis, range, current) {
    const [start, end] = range;
    if (blob.size > LIMIT || !fitsLoop(end - start, 1) || !Number.isSafeInteger(start) || start < 0) return;
    if (analysis.layout) {
        try {
            const tracks = await sectionSamples(blob, analysis.layout, range, current);
            if (tracks && current()) return tracks;
        } catch (error) {
            if (current()) console.warn("Unable to decode a section, using the regular music path", error?.name);
        }
    }
    if (analysis.sectionOnly) return;
    const preview = await decodePreview(blob, analysis, current);
    if (!preview || !current() || end > preview.frames) return;
    const { first, decoded } = preview;
    if (analysis.mp3 && !verifiedMp3(analysis.mp3, decoded)) return;
    return crop(decoded, first + start, first + end);
}

// Only for a Blob made by temporaryPcm below. Its fixed-size header, channel
// order and frame count are known, and all padding and edits are already applied.
export async function pcmSamples(blob, channels, [start, end], current) {
    const stride = channels * Int16Array.BYTES_PER_ELEMENT;
    const frames = (blob.size - HEADER) / stride;
    if (!current() || !fits(channels, frames) || !Number.isSafeInteger(start) || start < 0 ||
        end > frames || !fitsLoop(end - start, 1)) return;
    const tracks = Array.from({ length: channels }, () => new Float32Array(end - start));
    // Read one chunk at a time. A new selection can discard the result without
    // reading the rest of the song or allocating another full-rate buffer.
    for (let first = start; first < end; first += CHUNK) {
        const last = Math.min(end, first + CHUNK);
        const bytes = await blob.slice(HEADER + first * stride, HEADER + last * stride).arrayBuffer();
        if (!current() || bytes.byteLength !== (last - first) * stride) return;
        const view = new DataView(bytes);
        for (let channel = 0; channel < channels; ++channel) {
            const track = tracks[channel];
            let offset = channel * Int16Array.BYTES_PER_ELEMENT;
            for (let i = first; i < last; ++i) {
                track[i - start] = view.getInt16(offset, true) / PCM_SCALE;
                offset += stride;
            }
        }
    }
    return tracks;
}

export async function temporaryPcm(bytes, analysis, current) {
    const preview = await decodePreview(bytes, analysis, current);
    if (!preview || !current()) return;
    const { decoded, first, frames } = preview;
    const { channels } = analysis;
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
                const value = Math.round(track[first + i] * PCM_SCALE);
                view.setInt16(offset, Math.min(PCM_SCALE - 1, Math.max(-PCM_SCALE, value)), true);
                offset += channels * 2;
            }
        }
    }
    return output;
}
