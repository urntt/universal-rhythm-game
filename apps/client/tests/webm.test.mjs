import assert from "node:assert/strict";
import test from "node:test";

import { pausedVideoTime } from "../web/video-sync.mjs";
import { webmTiming } from "../web/webm.mjs";

function element(id, ...parts) {
    const bytes = [];
    while (id) {
        bytes.unshift(id & 255);
        id >>>= 8;
    }
    const data = parts.flat();
    assert.ok(data.length < 127);
    return [...bytes, 0x80 | data.length, ...data];
}

const header = element(0x1a45dfa3, element(0x4282, 119, 101, 98, 109));
const scale = element(0x1549a966, element(0x2ad7b1, 7, 161, 32)); // 500,000 ns
const picture = (id, ...extra) => element(0xae, element(0xd7, id), element(0x83, 1),
    element(0x23e383, 0x01, 0x31, 0x2d, 0), ...extra); // 20,000,000 ns
const audio = element(0xae, element(0xd7, 2), element(0x83, 2), element(0x56aa, 16));
const tracks = element(0x1654ae6b, picture(1), audio);
const cluster = (time, ...blocks) => element(0x1f43b675, element(0xe7, time >> 8, time & 255), ...blocks);
const block = (delta, track = 1, flags = 0x80) => element(0xa3, 0x80 | track, delta >> 8 & 255, delta & 255, flags, 42);
const initial = cluster(0, block(0), block(40));
const file = (...parts) => Uint8Array.from([...header, ...element(0x18538067, ...parts)]);

test("a WebM index uses the declared scale and signed offsets, ignoring a later soundtrack", () => {
    const group = element(0xa0, element(0xa1, 0x81, 0, 50, 0, 4));
    const data = file(scale, tracks, initial, cluster(2000, block(-4), group), cluster(8000, block(3, 2, 2)));
    const padded = new Uint8Array(data.length + 2);
    padded.set(data, 1);
    const timing = webmTiming(padded.subarray(1, -1));
    assert.deepEqual(timing, { frames: Float64Array.of(0, 0.02, 0.998, 1.025), period: 0.02 });
    assert.deepEqual(padded.subarray(1, -1), data);
    assert.equal(pausedVideoTime(timing, 0), 0);
    assert.equal(pausedVideoTime(timing, 0.03), 0.03);
    for (const [time, start] of [[0.99799, 0.02], [0.998, 0.998], [1.024, 0.998], [8, 1.025]]) {
        const target = pausedVideoTime(timing, time);
        assert.ok(start < target && target < start + timing.period, { time, target });
    }
});

test("short WebM frames cannot be skipped by the seek margin", () => {
    const timing = webmTiming(file(tracks, cluster(0, block(0), block(1), block(2))));
    assert.equal(pausedVideoTime(timing, 0.001), 0.00125);
    assert.equal(pausedVideoTime(timing, 0.001999), 0.00175);
    assert.equal(pausedVideoTime(undefined, 1.3), 1.3);
    assert.equal(pausedVideoTime(timing, -0.3), -0.3);
});

test("ambiguous timelines discard the entire WebM index, including good earlier frames", () => {
    const bad = [
        file(tracks, initial, cluster(41, block(0, 1, 2))),
        file(tracks, initial, cluster(41, block(0, 1, 8))),
        file(tracks, initial, cluster(41, block(0, 3))),
        file(tracks, initial, cluster(41, block(-2))),
        file(tracks, initial, cluster(41, block(-1))),
        file(tracks, initial, cluster(41, element(0xa3, 0x81, 0, 0, 0))),
        file(tracks, initial, element(0x1f43b675, block(42))),
        file(tracks, initial, scale),
        file(element(0x1654ae6b, picture(1), picture(2)), initial),
        file(element(0x1654ae6b, picture(1), picture(1)), initial),
        file(element(0x1654ae6b, picture(1, element(0x56aa, 1))), initial),
        file(tracks, cluster(0, block(-1))),
        file(tracks, cluster(0, block(0, 2))),
        file(tracks, element(0x1f43b675, 0xa3, 0xff)),
        file(tracks, initial, [0]),
    ];
    for (const sample of bad) assert.equal(webmTiming(sample), undefined);
});

test("a truncated, indefinite or non-WebM container keeps the browser timeline", () => {
    const data = file(tracks, initial);
    assert.equal(webmTiming(), undefined);
    for (let length = 0; length < data.length; ++length) {
        assert.equal(webmTiming(data.subarray(0, length)), undefined);
    }
    const unknown = data.slice();
    unknown[header.length + 4] = 0xff;
    assert.equal(webmTiming(unknown), undefined);
    data[header.length - 1] = 0;
    assert.equal(webmTiming(data), undefined);
});
