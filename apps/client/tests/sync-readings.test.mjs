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
