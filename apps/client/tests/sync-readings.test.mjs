import assert from "node:assert/strict";
import test from "node:test";

import options from "../web/options.mjs";
import { SyncReadings } from "../web/sync-readings.mjs";

const frame = { rate: 1.5 };
const media = { loopAudio: false, buffered: 2, baseMs: 10, outputMs: 20 };
const sample = (leadMs) => ({ ...media, leadMs });

test("paired lead stays available on pause but never crosses attempts or changes to either timing setting", () => {
    const series = new SyncReadings();
    assert.equal(series.snapshot(), undefined);
    series.observe(10, frame, -0.03, sample(-11));
    series.observe(20, frame, -0.03, sample(0));
    series.finish();
    const saved = series.snapshot();
    assert.deepEqual(saved, { samples: new Float64Array([10, -11, 20, 0]), rate: 1.5, offsetMs: -30, audio: media });
    saved.samples.fill(0);
    assert.deepEqual([...series.snapshot().samples], [10, -11, 20, 0]);
    series.finish();
    series.observe(20, frame, -0.03, sample(2));
    assert.deepEqual([...series.snapshot().samples], [20, 2]);
    series.observe(40, { rate: 1 }, -0.03, sample(3));
    series.observe(50, { rate: 1 }, 0.03, sample(-4));
    assert.deepEqual(series.snapshot(), { samples: new Float64Array([50, -4]), rate: 1, offsetMs: 30, audio: media });
    series.observe(35, { rate: 1 }, 0.03, sample(5));
    assert.deepEqual([...series.snapshot().samples], [35, 5]);
    series.finish();
    series.observe(400, frame, 0, undefined);
    assert.equal(series.snapshot(), undefined);
    series.observe(900, frame, 0, sample(4));
    series.clear();
    assert.equal(series.snapshot(), undefined);
});

test("silent, repeated, clipped and resynchronizing submissions cannot bias the reported lead", () => {
    const series = new SyncReadings();
    series.observe(100, frame, 0.03, sample(2));
    series.observe(100, frame, 0.03, sample(5));
    series.observe(500, { ...frame, visualClipped: true }, 0.03, sample(-10));
    series.observe(800, { ...frame, resync: true }, 0.03, sample(5));
    for (const bad of [undefined, NaN, Infinity, -Infinity]) {
        series.observe(bad, frame, 0.03, sample(5));
        series.observe(600, frame, 0.03, sample(bad));
        series.observe(600, { rate: bad }, 0.03, sample(5));
        series.observe(600, frame, bad, sample(5));
    }
    series.observe(-1, frame, 0.03, sample(5));
    series.observe(999, frame, 0.03, sample(-3));
    assert.deepEqual([...series.snapshot().samples], [100, 2, 999, -3]);
});

test("changing music clocks starts a new segment even when speed and offset stay the same", () => {
    const series = new SyncReadings();
    series.observe(500, frame, 0.03, sample(6));
    const loop = { loopAudio: true, leadMs: 25, buffered: 4, baseMs: 12 };
    series.observe(1000, frame, 0.03, loop);
    assert.deepEqual([...series.snapshot().samples], [1000, 25]);
    series.observe(1500, frame, 0.03, { ...loop, leadMs: 22 });
    series.observe(2000, frame, 0.03, { ...loop, leadMs: undefined });
    assert.deepEqual([...series.snapshot().samples], [1000, 25, 1500, 22]);
    series.observe(2500, frame, 0.03, { buffered: 1 });
    assert.equal(series.snapshot(), undefined);
    series.observe(3000, frame, 0.03, sample(-5));
    assert.deepEqual([...series.snapshot().samples], [3000, -5]);
});

test("retain only the last paired audio readings and detach them from display and worker state", () => {
    const series = new SyncReadings();
    const reading = { ...sample(2), buffered: 8, title: "private", output: "private" };
    series.observe(100, frame, 0, sample(3));
    series.observe(200, frame, 0, reading);
    reading.buffered = 0;
    series.observe(200, frame, 0, sample(0));
    series.observe(300, { ...frame, visualClipped: true }, 0, sample(1));
    series.observe(400, { ...frame, resync: true }, 0, sample(4));
    series.finish();
    const saved = series.snapshot();
    assert.deepEqual(saved.audio, { ...media, buffered: 8 });
    saved.audio.baseMs = 999;
    assert.equal(series.snapshot().audio.baseMs, 10);
    series.clear();
    assert.equal(series.snapshot(), undefined);
});

test("the circular buffer keeps full pairs in submission order on each lap", () => {
    const series = new SyncReadings();
    const capacity = options.syncSamples;
    for (let index = 0; index < capacity * 2 + 7; ++index) {
        series.observe(500 * index, frame, 0, sample(-index));
        if ((index + 1) % capacity === 0) {
            series.observe(500 * index, frame, 0, sample(888));
            const { samples } = series.snapshot();
            assert.equal(samples.length, 2 * capacity);
            assert.equal(samples.at(-1), -index);
        }
    }
    const { samples } = series.snapshot();
    assert.equal(samples.length, 2 * capacity);
    for (let i = 0; i < capacity; ++i) {
        const index = capacity + 7 + i;
        assert.equal(samples[2 * i], 500 * index);
        assert.equal(samples[2 * i + 1], -index);
    }
});

test("compare both clocks at exactly the first and last retained loop submissions, independent of tempo", () => {
    const series = new SyncReadings();
    const loop = (clockSeconds) => ({ loopAudio: true, leadMs: 30, clockSeconds });
    const observe = (at, clock) => series.observe(at, frame, 0.03, loop(clock));
    observe(0, 3);
    assert.equal(series.snapshot().audio.spanSeconds, undefined);
    observe(1000, 3);
    assert.equal(series.snapshot().audio.spanSeconds, 0);
    observe(2000, 4.75);
    observe(2000, 0);
    series.observe(2050, { ...frame, resync: true }, 0.03, loop(1));
    series.observe(2070, frame, 0.03, { ...loop(7), leadMs: undefined });
    assert.deepEqual([...series.snapshot().samples], [0, 30, 1000, 30, 2000, 30]);
    assert.equal(series.snapshot().audio.spanSeconds, 1.75);
    for (let i = 3; i < options.syncSamples * 2 + 11; i++) {
        observe(1000 * i, 4 + i * 0.5);
        if ([options.syncSamples, options.syncSamples * 2 + 10].includes(i)) {
            const saved = series.snapshot();
            assert.equal(saved.samples.at(-2) - saved.samples[0], (options.syncSamples - 1) * 1000);
            const first = i === options.syncSamples ? 3 : 4 + (i - options.syncSamples + 1) * 0.5;
            assert.equal(saved.audio.spanSeconds, 4 + i * 0.5 - first);
            assert.equal(saved.audio.clockSeconds, undefined);
        }
    }
    series.finish();
    assert.equal(series.snapshot().audio.spanSeconds, (options.syncSamples - 1) * 0.5);
    observe(1, 1);
    assert.equal(series.snapshot().audio.spanSeconds, undefined);
    observe(2, 2);
    assert.equal(series.snapshot().audio.spanSeconds, 1);
    observe(3, 0);
    assert.deepEqual([...series.snapshot().samples], [3, 30]);
    assert.equal(series.snapshot().audio.spanSeconds, undefined);
    observe(4, 0.25);
    series.observe(5, frame, 0.03, sample(20));
    series.observe(6, frame, 0.03, sample(19));
    assert.deepEqual(series.snapshot().audio, media);
    series.clear();
    observe(7, 6);
    observe(8, Infinity);
    assert.equal(series.snapshot().audio.spanSeconds, undefined);
});

test("loop underruns are differences over exactly the same retained pairs as the clock span", () => {
    const series = new SyncReadings();
    const observe = (i, events = i + 11, seconds = 1 + i / 64) => series.observe(i * 100, frame, 0, {
        loopAudio: true, leadMs: 25, clockSeconds: i / 10, underruns: { events, seconds },
    });
    const counts = () => series.snapshot().audio.underruns;
    observe(0);
    assert.equal(counts(), undefined);
    observe(1, 11, 1);
    assert.deepEqual(counts(), { events: 0, seconds: 0 });
    observe(1, 100, 10);
    series.observe(150, { ...frame, resync: true }, 0, { loopAudio: true, leadMs: 25 });
    observe(2);
    assert.deepEqual(counts(), { events: 2, seconds: 1 / 32 });
    const limit = options.syncSamples;
    for (let i = 3; i < 2 * limit + 11; ++i) {
        observe(i);
        if ([limit - 1, limit + 1, limit * 2 + 10].includes(i)) {
            assert.deepEqual(counts(), { events: limit - 1, seconds: (limit - 1) / 64 });
        }
    }
    series.finish();
    assert.deepEqual(counts(), { events: limit - 1, seconds: (limit - 1) / 64 });
    observe(0);
    assert.equal(counts(), undefined);
    observe(1);
    assert.deepEqual(counts(), { events: 1, seconds: 1 / 64 });
    series.observe(200, frame, 0, sample(20));
    assert.deepEqual(series.snapshot().audio, media);
    series.clear();
    assert.equal(series.snapshot(), undefined);
});

test("missing and reset browser counters leave the timing pairs usable until the break ages out", () => {
    const series = new SyncReadings();
    const observe = (i, underruns) => series.observe(i, frame, 0, {
        loopAudio: true, leadMs: 25, clockSeconds: i, underruns,
    });
    for (const invalid of [undefined, { events: 0, seconds: 1 }, { events: 1, seconds: 0 }]) {
        series.finish();
        observe(0, { events: 1, seconds: 1 });
        observe(1, invalid);
        observe(2, { events: 3, seconds: 2 });
        assert.equal(series.snapshot().audio.spanSeconds, 2);
        assert.equal(series.snapshot().audio.underruns, undefined);
    }
    for (let i = 3; i <= options.syncSamples; ++i) observe(i, { events: 4, seconds: 2.5 });
    assert.deepEqual(series.snapshot().audio.underruns, { events: 3, seconds: 2.5 });
    series.clear();
    observe(0);
    observe(1, { events: 120, seconds: 23 });
    assert.equal(series.snapshot().audio.underruns, undefined);
});

test("a typed speed between the listed ones is measured, and one outside the range is not", () => {
    const series = new SyncReadings();
    series.observe(10, { rate: 0.83 }, 0, sample(4));
    series.observe(20, { rate: 0.83 }, 0, sample(6));
    assert.deepEqual(series.snapshot().samples, new Float64Array([10, 4, 20, 6]));
    for (const rate of [0.835, 0.24, 4.01]) series.observe(30, { rate }, 0, sample(5));
    assert.deepEqual(series.snapshot().samples, new Float64Array([10, 4, 20, 6]));
    assert.equal(series.snapshot().rate, 0.83);
});
