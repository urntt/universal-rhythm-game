import assert from "node:assert/strict";
import test from "node:test";

import { HoldCues, LoopCues } from "../web/loop-audio.mjs";
import { fitsLoop, loopRange, loopSamples, pcmSamples, RATE, temporaryPcm } from "../web/pcm.mjs";

const always = () => true;
const blob = new Blob([new Uint8Array([0, 1, 2, 3])]);

test("holds crossing a seek or A resume at the played age and never borrow a neighboring lap", () => {
    const spans = new HoldCues([[0, 1], [1.5, 2.125], [2.25, 3.5], [4.5, 5]]);
    const clock = new LoopCues({ start: 2, stop: 3 }, { position: 2, rate: 2 }, 10).holdClock();
    const events = [];
    const fill = (now, until) => spans.fill(clock, now, until, 64, (...args) => events.push(args));
    assert.equal(fill(10, 10.125), 10.125);
    assert.deepEqual(events, [[10, 0.25, 10.0625]]);
    assert.equal(fill(10.0625, 10.25), 10.5);
    assert.equal(fill(10.125, 10.375), 10.5);
    assert.equal(fill(10.375, 10.625), 10.625);
    assert.deepEqual(events.slice(1), [[10.125, 0, 10.5], [10.5, 0.25, 10.5625]]);
    assert.equal(fill(2010.25, 2010.375), 2010.5);
    assert.deepEqual(events.slice(3), [[2010.25, 0.125, 2010.5]]);
    spans.cancel();
    assert.equal(fill(10.25, 10.375), 10.5);
    assert.deepEqual(events[4], [10.25, 0.125, 10.5]);
});

test("a hold split at music startup resumes after zero and a full queue can retry the current body", () => {
    const holds = new HoldCues([[-1, 1]]);
    const events = [];
    const play = (...args) => events.push(args);
    holds.fill({ origin: 1, start: -0.25, stop: 0, rate: 1 }, 1, 1.1, 4, play);
    holds.fill({ origin: 1.125, start: -0.125, stop: 0, rate: 1 }, 1.125, 1.2, 4, play);
    const clock = { origin: 2, start: 0, stop: 4, rate: 1 };
    assert.equal(holds.fill(clock, 2, 2.125, 0, play), 2.125);
    holds.fill(clock, 2.25, 2.375, 4, play);
    assert.deepEqual(events, [[1, 0.75, 1.25], [2.25, 1.25, 3]]);
});

test("one-sample loops bound the number of sustain sources, including when both endpoints are held", () => {
    const clock = { origin: 0, start: 1, stop: 1 + 1 / RATE, rate: 1, period: 1 / RATE };
    const spans = new HoldCues([[0.5, 2]]);
    const events = [];
    assert.equal(spans.fill(clock, 0, 1, 4, (...args) => events.push(args)), 1);
    assert.equal(events.length, 4);
    assert.equal(events[0][1], 0.5);
    assert.equal(new HoldCues([[0, 1], [clock.stop, 3]]).fill(clock, 0, 1, 4, assert.fail), undefined);
});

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

test("read only the selected frames of an existing seekable copy with no second decode", async (test) => {
    const left = Float32Array.of(0, -1.5, 0.25, 1, 0, -0.5);
    const right = Float32Array.of(0.75, -0.25, 0.00001, 0.5, -1, 1);
    const { read, analysis } = decoder(test, [left, right]);
    const copy = new Blob([await temporaryPcm(new Uint8Array(2), analysis, always)]);
    const slices = test.mock.method(copy, "slice");
    const tracks = await pcmSamples(copy, 2, [1, 4], always);
    assert.deepEqual([...tracks[0]], [-1, 0.25, 32767 / 32768]);
    assert.deepEqual([...tracks[1]], [-0.25, 0, 0.5]);
    assert.equal(read.mock.callCount(), 1);
    assert.deepEqual(slices.mock.calls.map((call) => call.arguments), [[48, 60]]);
});

test("a copy already has the MP3 edit applied, including the first playable sample", async (test) => {
    const samples = Float32Array.from({ length: 32 }, (_, i) => i / 32);
    const { analysis } = decoder(test, [samples]);
    const mp3 = { rate: RATE, raw: analysis.duration, duration: 12 / RATE, start: 8 / RATE, payload: [1, 3] };
    const copy = new Blob([await temporaryPcm(new Uint8Array(8), { ...analysis, mp3, framesOnly: true }, always)]);
    const [track] = await pcmSamples(copy, 1, [0, 12], always);
    assert.deepEqual(track, samples.slice(8, 20));
    assert.equal(await pcmSamples(copy, 1, [0, 13], always), undefined);
});

test("cancel a read between chunks and reject invalid copies without returning partial PCM", async (test) => {
    const copy = new Blob([new Uint8Array(44 + RATE * 4)]);
    const slices = test.mock.method(copy, "slice");
    for (const range of [[1, 0], [-1, 0], [0.5, 2.5], [0, 0], [0, 2 * RATE + 1]]) {
        assert.equal(await pcmSamples(copy, 1, range, always), undefined);
    }
    assert.equal(await pcmSamples(copy, 3, [0, 1], always), undefined);
    assert.equal(await pcmSamples(copy, 1, [0, 1], () => false), undefined);
    assert.equal(await pcmSamples({ size: 65 * 1024 * 1024 }, 1, [0, 1], always), undefined);
    assert.equal(await pcmSamples({ size: 47 }, 1, [0, 1], always), undefined);
    assert.equal(slices.mock.callCount(), 0);
    let live = true;
    const read = pcmSamples(copy, 1, [0, 2 * RATE], () => live);
    live = false;
    assert.equal(await read, undefined);
    assert.equal(slices.mock.callCount(), 1);
    const [track] = await pcmSamples(copy, 1, [0, 2 * RATE], always);
    assert.equal(track.length, 2 * RATE);
    assert.ok(track.every((sample) => sample === 0));
    const short = { size: copy.size, slice: () => new Blob([]) };
    assert.equal(await pcmSamples(short, 1, [0, 2], always), undefined);
});

test("repeated scheduling includes each distinct hit once, even at exact refill boundaries", () => {
    const section = { start: 1.1, stop: 1.4 };
    const sounds = [[1.099], [1.1, 0, 0], [1.1, 0, 0], [1.1, 0, 1], [1.25], [1.4]];
    const cues = new LoopCues(section, { position: 1.1, rate: 1.5 }, 3);
    const events = [];
    const fill = (from, to) => cues.fill(sounds, from, 0.035, to, 64,
        (time, path) => events.push([Math.round((time - 3) * 1000), path]));
    assert.equal(fill(3, 3.1), 3.1);
    fill(3.04, 3.2);
    fill(3.14, 3.26);
    assert.deepEqual(events, [[0, 0], [0, 1], [100, undefined], [200, 0], [200, 1]]);
    // Skip directly over a long stall. Nothing in the missed laps is replayed.
    fill(53.01, 53.09);
    assert.deepEqual(events.slice(5), [[50000, 0], [50000, 1]]);
    cues.cancel();
    fill(53.012, 53.15);
    assert.deepEqual(events.slice(7), [[50100, undefined]]);
});

test("a chord plays each of the chart's own sounds once, beside the app's own (D816)", () => {
    const section = { start: 1, stop: 2 };
    // Two Taps with one file, a Tap with another file, a Drag of the app's own and a Tap of the app's own.
    const sounds = [[1.5, 0, 0, 0], [1.5, 0, 0, 0], [1.5, 0, 0, 1], [1.5, 0, 0, -1], [1.5, 0, 3, -1]];
    const cues = new LoopCues(section, { position: 1, rate: 1 }, 3);
    const events = [];
    cues.fill(sounds, 3, 0.035, 3.9, 64, (time, sound, custom) => events.push([sound, custom]));
    assert.deepEqual(events, [[0, 0], [0, 1], [0, -1], [3, -1]]);
});

test("a typed rate between the listed ones repeats each hit once per lap at that rate (D814)", () => {
    const section = { start: 1.1, stop: 1.4 };
    for (const rate of [0.83, 1.37]) {
        const cues = new LoopCues(section, { position: 1.1, rate }, 3);
        const times = [];
        const lap = (section.stop - section.start) / rate;
        cues.fill([[1.25]], 3, 0.035, 3 + 3 * lap - 0.001, 64, (time) => times.push(time));
        const expected = [0, 1, 2].map((k) => 3 + (1.25 - section.start) / rate + k * lap);
        assert.equal(times.length, expected.length, String(rate));
        times.forEach((time, i) => assert.ok(Math.abs(time - expected[i]) < 1e-9, `${rate}: ${time}`));
    }
});

test("a sub-frame loop cannot flood the queue and an empty section has no wake", () => {
    const section = { start: 0, stop: 1 / RATE };
    const state = { position: 0, rate: 4 };
    const empty = new LoopCues(section, state, 0);
    assert.equal(empty.fill([[section.stop]], 0, 0.035, 0.085, 64, () => assert.fail()), undefined);
    const dense = new LoopCues(section, state, 0);
    const times = [];
    const wake = dense.fill([[0]], 0, 0.035, 0.085, 64, (time) => times.push(time));
    assert.equal(wake, 0.085);
    assert.equal(times.length, 64);
    assert.equal(times[0], 0);
    assert.ok(times.at(-1) < 0.001);
});
