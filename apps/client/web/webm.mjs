// WebM stores presentation times on blocks relative to their cluster. A decoder
// can treat DefaultDuration as the full extent of a picture and skip the gap
// before the next block on seek. Index timestamps in the worker, without
// retaining compressed samples or depending on a frame callback's clock.
export const MAX_FRAMES = 131_072; // At most 1 MiB of timestamps sent to the player.
const MAX_ELEMENTS = 524_288;
const UNSUPPORTED = Symbol();

function requireValue(valid) {
    if (!valid) throw UNSUPPORTED;
}

function index(bytes) {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    let budget = MAX_ELEMENTS;
    const uint = (start, end, initial = 0) => {
        requireValue(end >= start && end - start <= 8);
        let value = initial;
        for (let i = start; i < end; ++i) value = value * 256 + bytes[i];
        requireValue(Number.isSafeInteger(value));
        return value;
    };
    // An EBML element ID keeps the length bit. A size or track number drops
    // it. Unknown lengths cannot establish the end of a complete local file.
    const read = (start, limit, id = false) => {
        const width = Math.clz32(bytes[start]) - 23;
        const end = start + width;
        requireValue(width <= (id ? 4 : 8) && end <= limit);
        const value = id ? uint(start, end) : uint(start + 1, end, bytes[start] & (255 >> width));
        return [value, end];
    };
    function* elements(start, limit) {
        while (start < limit) {
            requireValue(--budget >= 0);
            const [id, next] = read(start, limit, true);
            const [size, data] = read(next, limit);
            const end = data + size;
            requireValue(size !== 2 ** (7 * (data - next)) - 1 && end <= limit);
            yield [id, data, end];
            start = end;
        }
    }

    const tracks = new Set();
    let video, period;
    function track(start, end) {
        let number, type, duration, shifted = false;
        for (const [id, first, last] of elements(start, end)) {
            if (id === 0xd7) number = uint(first, last);
            if (id === 0x83) type = uint(first, last);
            if (id === 0x23e383) duration = uint(first, last);
            // TrackTimestampScale, TrackOffset and CodecDelay need their own timeline.
            if (id === 0x23314f || id === 0x537f || id === 0x56aa) shifted = true;
        }
        requireValue(number > 0 && type > 0 && !tracks.has(number));
        tracks.add(number);
        if (type === 1) {
            requireValue(!video && !shifted && duration > 0);
            video = number;
            period = duration / 1e9;
        }
    }

    let scale = 1_000_000;
    const frames = [];
    function block(start, end, timestamp) {
        const [number, pos] = read(start, end);
        requireValue(tracks.has(number) && pos + 3 < end);
        if (number !== video) return;
        // One visible picture per timestamp. Lacing or reordered frames need
        // a full demuxer. Never keep a partial index for such files.
        requireValue(!(bytes[pos + 2] & 0x0e) && frames.length < MAX_FRAMES);
        const ticks = timestamp + view.getInt16(pos);
        const ns = ticks * scale;
        const seconds = ns / 1e9;
        requireValue(Number.isSafeInteger(ns) && ns >= 0 && seconds > (frames.at(-1) ?? -1));
        frames.push(seconds);
    }
    function cluster(start, end) {
        let timestamp;
        for (const [id, first, last] of elements(start, end)) {
            if (id === 0xe7) {
                requireValue(timestamp === undefined);
                timestamp = uint(first, last);
            }
            if (id === 0xa3) block(first, last, timestamp);
            if (id === 0xa0) {
                for (const [kind, data, stop] of elements(first, last)) {
                    if (kind === 0xa1) block(data, stop, timestamp);
                }
            }
        }
    }

    let webm = false, segment = false;
    for (const [top, start, end] of elements(0, bytes.length)) {
        if (top === 0x1a45dfa3) {
            requireValue(!webm);
            for (const [id, data, stop] of elements(start, end)) {
                if (id === 0x4282) webm = stop - data === 4 && uint(data, stop) === 0x7765626d; // "webm"
            }
        }
        if (top !== 0x18538067) continue;
        requireValue(webm && !segment);
        segment = true;
        for (const [id, first, last] of elements(start, end)) {
            if (id === 0x1549a966) {
                requireValue(!frames.length);
                for (const [kind, data, stop] of elements(first, last)) {
                    if (kind === 0x2ad7b1) scale = uint(data, stop);
                }
            } else if (id === 0x1654ae6b) {
                for (const [kind, data, stop] of elements(first, last)) {
                    if (kind === 0xae) track(data, stop);
                }
            } else if (id === 0x1f43b675) {
                requireValue(video && scale > 0);
                cluster(first, last);
            }
        }
    }
    if (frames.length) return { frames: Float64Array.from(frames), period };
}

// The browser remains responsible for decoding. Unsupported layouts, broken
// lengths and files exceeding either budget keep the ordinary media timeline.
export function webmTiming(bytes) {
    if (bytes?.[0] !== 0x1a || bytes[1] !== 0x45 || bytes[2] !== 0xdf || bytes[3] !== 0xa3) return;
    try {
        return index(bytes);
    } catch (error) {
        if (error !== UNSUPPORTED) throw error;
    }
}
