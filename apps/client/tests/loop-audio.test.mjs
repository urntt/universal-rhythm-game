import assert from "node:assert/strict";
import test from "node:test";

import { fitsLoop, loopRange, loopSamples, RATE } from "../web/pcm.mjs";

const always = () => true;
const blob = new Blob([new Uint8Array([0, 1, 2, 3])]);

function decoder(test, channels) {
    const decoded = {
        length: channels[0].length, numberOfChannels: channels.length, sampleRate: RATE,
        duration: channels[0].length / RATE,
        getChannelData: (i) => channels[i],
    };
    const read = test.mock.fn(async () => decoded);
    globalThis.OfflineAudioContext = class {
        decodeAudioData = read;
    };
    test.after(() => { delete globalThis.OfflineAudioContext; });
    return { read, analysis: { duration: decoded.duration, channels: channels.length } };
}

test("loop bounds include exactly the samples at or after A and before B", async (test) => {
    // Ceil(seconds * RATE) would drop sample 28 at A or include it at B.
    const at = 28 / RATE;
    assert.ok(at * RATE > 28);
    const after = at + Number.EPSILON * at;
    assert.deepEqual(loopRange(at, after, 1), [28, 29]);
    assert.deepEqual(loopRange(after, 31 / RATE, 1), [29, 31]);
    const left = Float32Array.from({ length: 32 }, (_, i) => i);
    const right = left.map((sample) => -sample);
    const { analysis } = decoder(test, [left, right]);
    const range = loopRange(25.25 / RATE, at, 1);
    const samples = await loopSamples(blob, analysis, range, always);
    assert.deepEqual(samples.map((channel) => [...channel]), [[26, 27], [-26, -27]]);
    assert.equal(samples[0].buffer.byteLength, 2 * Float32Array.BYTES_PER_ELEMENT);
    left.fill(1);
    assert.equal(samples[0][0], 26);
});

test("the short-loop budget bounds both sides of a slowdown and rejects empty ranges", () => {
    assert.ok(fitsLoop(30 * RATE, 2));
    assert.ok(!fitsLoop(30 * RATE + 1, 2));
    assert.ok(fitsLoop(7.5 * RATE, 0.25));
    assert.ok(!fitsLoop(7.5 * RATE + 1, 0.25));
    for (const [a, b] of [[-1, 1], [1, 1], [0.6, 0.3], [1, Infinity], [NaN, 4], [1.1 / RATE, 1.9 / RATE]]) {
        assert.equal(loopRange(a, b, 1), undefined);
    }
    for (const rate of [NaN, Infinity, 0, -1]) assert.equal(loopRange(0, 1, rate), undefined);
});

test("loop crops share the MP3 payload, padding and edit checks of temporary previews", async (test) => {
    const channel = Float32Array.from({ length: 32 }, (_, i) => i);
    const { read, analysis } = decoder(test, [channel]);
    const mp3 = { rate: RATE, raw: analysis.duration, duration: 12 / RATE, start: 8 / RATE, payload: [1, 3] };
    const short = { ...analysis, mp3, framesOnly: true };
    const [cropped] = await loopSamples(blob, short, [8, 12], always);
    assert.deepEqual([...cropped], [16, 17, 18, 19]);
    assert.deepEqual([...new Uint8Array(read.mock.calls[0].arguments[0])], [1, 2]);
    assert.equal(await loopSamples(blob, short, [8, 13], always), undefined);
    assert.equal(await loopSamples(blob, { ...analysis, end: 0.0005 }, [21, 25], always), undefined);
    mp3.raw *= 3;
    assert.equal(await loopSamples(blob, { ...analysis, mp3 }, [0, 3], always), undefined);
});

test("skip oversized, incomplete and superseded decodes before retaining any loop samples", async (test) => {
    const { read, analysis } = decoder(test, [new Float32Array(8)]);
    const run = (overrides, input = blob, current = always) => loopSamples(
        input, { ...analysis, ...overrides }, [0, 9], current,
    );
    assert.equal(await run({ decodedDuration: 5000 }), undefined);
    assert.equal(await run({ channels: 3 }), undefined);
    assert.equal(await run({}, { size: 65 * 1024 * 1024 }), undefined);
    assert.equal(await run({}, blob, () => false), undefined);
    let current = true;
    const pending = run({}, blob, () => current);
    current = false;
    assert.equal(await pending, undefined);
    assert.equal(read.mock.callCount(), 0);
    assert.equal(await run({}), undefined);
    assert.equal(read.mock.callCount(), 1);
});
