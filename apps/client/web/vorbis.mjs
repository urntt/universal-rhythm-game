// A standalone Vorbis excerpt needs both header pages and one preceding
// audio packet for the overlap. Leave chains, continued packets, other source
// rates and ambiguous layouts to the original whole-file decoder.
const HEADER = 27;
const OGG = 0x4f676753; // OggS
const VORBIS = new TextEncoder().encode("vorbis");
const MAX_PAGES = 4096;
const MAX_BYTES = 2 * 1024 * 1024;

// Ogg uses the unreflected CRC-32 polynomial and zeroes the checksum field
// during the calculation (RFC 3533, section 6).
const TABLE = Uint32Array.from({ length: 256 }, (_, i) => {
    let value = i << 24;
    for (let bit = 0; bit < 8; ++bit) value = (value << 1) ^ (value < 0 ? 0x04c11db7 : 0);
    return value;
});

function checksum(page) {
    let crc = 0;
    for (let i = 0; i < page.length; ++i) {
        const byte = i >= 22 && i < 26 ? 0 : page[i];
        crc = (crc << 8) ^ TABLE[(crc >>> 24) ^ byte];
    }
    return crc >>> 0;
}

function signature(bytes, offset, kind) {
    return bytes[offset] === kind && VORBIS.every((value, i) => bytes[offset + 1 + i] === value);
}

// Inspect the bytes already in memory during waveform analysis. Keep only
// byte and sample positions. A granule is the end of the last complete packet.
export function vorbisLayout(bytes, rate) {
    const id = HEADER + 1;
    if (bytes.length < id + 30 || !signature(bytes, id, 1)) return;
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const small = bytes[id + 28] & 15;
    const large = bytes[id + 28] >>> 4;
    if (bytes[26] !== 1 || bytes[HEADER] !== 30 || view.getUint32(id + 7, true) ||
        view.getUint32(id + 12, true) !== rate ||
        small < 6 || large < small || large > 13 || bytes[id + 29] !== 1) return;
    const serial = view.getUint32(14, true);
    const pages = [];
    let previous = 0;
    for (let at = 0; at < bytes.length;) {
        const sequence = pages.length;
        if (sequence >= MAX_PAGES || at + HEADER > bytes.length || view.getUint32(at) !== OGG ||
            bytes[at + 4] !== 0 || view.getUint32(at + 14, true) !== serial ||
            view.getUint32(at + 18, true) !== sequence || view.getUint32(at + 10, true)) return;
        const frame = view.getUint32(at + 6, true);
        const count = bytes[at + 26];
        const table = at + HEADER;
        let end = table + count;
        if (!count || end > bytes.length || bytes[end - 1] === 255) return;
        let start = end;
        let packets = 0;
        for (let i = table; i < table + count; ++i) {
            end += bytes[i];
            if (end > bytes.length) return;
            if (bytes[i] === 255) continue;
            if (start === end) return;
            if (sequence === 1 && (end - start < 7 || !signature(bytes, start, packets ? 5 : 3))) return;
            if (sequence >= 2 && (bytes[start] & 1)) return;
            ++packets;
            start = end;
        }
        const last = end === bytes.length;
        if (bytes[at + 5] !== (sequence === 0 ? 2 : last ? 4 : 0)) return;
        if (sequence < 2) {
            if (frame || packets !== sequence + 1) return;
            if (checksum(bytes.subarray(at, end)) !== view.getUint32(at + 22, true)) return;
        } else {
            const overlaps = sequence === 2 ? packets - 1 : packets;
            const span = frame - previous;
            if (span <= 0 || span > overlaps * (1 << (large - 1)) ||
                (!last && span < overlaps * (1 << (small - 1)))) return;
        }
        pages.push({ at, end, frame });
        previous = frame;
        at = end;
    }
    if (pages.length > 3) {
        // A media element may include the initial half-block in its duration.
        return { vorbis: pages, frames: previous, channels: bytes[id + 11], overlap: 1 << (small - 1) };
    }
}

// A full-song fallback must not turn missing or corrupt pages into a playable, mistimed copy.
export function intactPages(bytes, pages) {
    return pages.every(({ at, end }) => {
        const page = bytes.subarray(at, end);
        return new DataView(page.buffer, page.byteOffset, page.length).getUint32(22, true) === checksum(page);
    });
}

function primer(page) {
    const payload = HEADER + page[26];
    let first = payload - 1;
    while (first > HEADER && page[first - 1] === 255) --first;
    const count = payload - first;
    const size = (count - 1) * 255 + page[payload - 1];
    const packet = new Uint8Array(HEADER + count + size);
    packet.set(page.subarray(0, HEADER));
    packet[26] = count;
    packet.set(page.subarray(first, payload), HEADER);
    packet.set(page.subarray(page.length - size), HEADER + count);
    return packet;
}

function stamp(page, sequence, frame, last) {
    const view = new DataView(page.buffer, page.byteOffset, page.byteLength);
    page[5] = last ? 4 : 0;
    view.setUint32(6, frame, true);
    view.setUint32(18, sequence, true);
    view.setUint32(22, checksum(page), true);
}

// Package complete pages on either side of [start, end). The primer emits
// no samples. Every following page then ends at its original frame minus base.
export async function vorbisCut(blob, pages, [start, end], current) {
    if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || start < 0 || start >= end) return;
    const first = pages.findIndex((page) => page.frame > start);
    let last = pages.findIndex((page) => page.frame >= end);
    if (first < 2 || last < first) return;
    // With only one audio page, a decoder may mistake the initial overlap
    // for end trimming. Retain another granule to fix the start position.
    if (last === 2) ++last;
    if (first === 2 && last === pages.length - 1) return;
    const base = pages[first - 1].frame;
    const header = pages[2].at;
    const from = Math.max(2, first - 1);
    const begin = pages[from].at;
    const stop = pages[last].end;
    if (stop - begin + header > MAX_BYTES || blob.size !== pages.at(-1).end || !current()) return;
    const bytes = new Uint8Array(await blob.slice(begin, stop).arrayBuffer());
    if (bytes.length !== stop - begin || !current()) return;
    const parts = [blob.slice(0, header)];
    for (let i = from; i <= last; ++i) {
        const { at, end: next, frame } = pages[i];
        const page = bytes.subarray(at - begin, next - begin);
        // Never turn a damaged source page into one with a valid checksum.
        if (new DataView(page.buffer, page.byteOffset, page.byteLength).getUint32(22, true) !== checksum(page)) return;
        const output = i < first ? primer(page) : page;
        stamp(output, parts.length + 1, frame - base, i === last);
        parts.push(output);
    }
    const buffer = await new Blob(parts).arrayBuffer();
    if (current()) return { buffer, base, frames: pages[last].frame - base };
}
