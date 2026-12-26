import assert from "node:assert/strict";
import test from "node:test";

import { loopEnd, MediaClock } from "../web/media-clock.mjs";

test("a pending loop ends at B or the song end, unless the transport bypassed the loop", () => {
    const state = { loop: [2, 4], position: 1.75, end: 5 };
    assert.equal(loopEnd(state), 4);
    assert.equal(loopEnd({ ...state, position: 2 }), 4);
    assert.equal(loopEnd({ ...state, end: 3 }), 3);
    assert.equal(loopEnd({ ...state, end: 2 }), Infinity);
    assert.equal(loopEnd({ ...state, position: 4 }), Infinity);
    assert.equal(loopEnd({ ...state, position: 4.2 }), Infinity);
    assert.equal(loopEnd({ ...state, loop: null }), Infinity);
});

function near(actual, expected) {
    assert.ok(Math.abs(actual - expected) < 1e-9, `${actual} instead of ${expected}`);
}

function submit(clock, wall, drift, latency = 0, overrides = {}) {
    const now = clock.read(wall);
    const audible = wall + drift;
    const state = { rate: 1, playing: true, position: now, resync: false, at: audible, ...overrides };
    clock.follow(state, { wall, now, audible }, wall + latency);
}

test("a stalled, absent, reversed or rejected observation ends correction and cannot freeze time", () => {
    for (const [drift, state] of [
        [-0.12, {}], [-0.13, {}], [-0.09, { resync: true }], [-0.09, { playing: false }], [-0.09, { at: 0.9 }],
    ]) {
        const clock = new MediaClock();
        submit(clock, 0.9, -0.1);
        submit(clock, 1, -0.1);
        const before = clock.read(1.02);
        assert.ok(before > 1 && before < 1.02);
        submit(clock, 1.02, drift, 0, state);
        near(clock.read(1.02), before);
        near(clock.read(2.02), before + 1);
    }
});

test("a single fresh observation cannot steer the next song or undo a seek", () => {
    const clock = new MediaClock();
    submit(clock, 1, -0.1);
    near(clock.read(2), 2);
    submit(clock, 2, -0.1);
    clock.reset(2.4, 2);
    near(clock.read(2.4), 2);
    submit(clock, 3, -0.32);
    near(clock.read(4), 3.6);
});

test("the worker reply uses the observation time even while the previous correction is running", () => {
    for (const drift of [-0.1, 0.1]) {
        const clock = new MediaClock();
        submit(clock, 1, drift);
        submit(clock, 1.1, drift);
        const before = clock.read(1.5);
        submit(clock, 1.2, drift, 0.3);
        near(clock.read(1.5), before);
        near(clock.read(2.5), 2.5 + drift);
        near(clock.read(4), 4 + drift);
    }
});

test("an early boundary check is safe even if the next observation speeds the estimate up", () => {
    const clock = new MediaClock();
    submit(clock, 0.5, 0.1);
    const wake = 1 + clock.earliest(0.4);
    assert.ok(wake > 1 && wake < 1.4);
    submit(clock, 1, 0.1);
    assert.ok(clock.read(wake) <= 1.4 + 1e-9);
    assert.ok(clock.read(wake + 0.01) > 1.4);
});
