import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import options from "../web/options.mjs";
import {
    clampSpeed, containsSpeed, keepPitch, movedRate, movedSpeed, playbackRate, readSpeed, speedLabel, stepper,
} from "../web/speed.mjs";

test("Nightcore applies only once, preserves half steps, and leaves the original pitch choice intact", () => {
    for (const [rate, speed] of [[0.25, 0.375], [1, 1.5], [1.37, 2.055], [2.67, 4], [4, 4]]) {
        for (const pitch of [true, false]) {
            const prefs = { pitch, rate };
            assert.equal(playbackRate(prefs), rate);
            assert.equal(keepPitch(prefs), pitch);
            prefs.nightcore = true;
            assert.equal(playbackRate(prefs), speed);
            assert.equal(keepPitch(prefs), false);
            assert.equal(playbackRate(prefs), speed);
            prefs.nightcore = false;
            assert.equal(playbackRate(prefs), rate);
            assert.equal(keepPitch(prefs), pitch);
        }
    }
});

test("a typed speed is kept within its limits in hundredths and an unreadable one is not a number", () => {
    const ring = stepper("ringSpeed");
    assert.equal(clampSpeed(ring, readSpeed("8.3")), 8.3);
    assert.equal(clampSpeed(ring, readSpeed("99")), 10);
    assert.equal(clampSpeed(ring, readSpeed("0,5")), 1);
    assert.equal(clampSpeed(ring, readSpeed("7.333")), 7.33);
    for (const text of [".", "", "1.2.3", "abc", "1e3", "-2"]) assert.equal(readSpeed(text), undefined, text);
    assert.equal(readSpeed(".5"), 0.5);
    assert.equal(readSpeed(" 2, "), 2);
    assert.equal(readSpeed(" 2,5 "), 2.5);
});

test("arrow keys and the slider move by steps, a value between steps going to the next one that way", () => {
    const ring = stepper("ringSpeed");
    assert.equal(movedSpeed(ring, 7.33, 1), 7.5);
    assert.equal(movedSpeed(ring, 7.33, -1), 7.25);
    assert.equal(movedSpeed(ring, 7.5, -1), 7.25);
    assert.equal(movedSpeed(ring, 10, 1), 10);
    const scroll = stepper("scroll");
    assert.equal(movedSpeed(scroll, 1.1, 1), 1.15);
    assert.equal(movedSpeed(scroll, 3.99, 0), 4);
    assert.equal(movedSpeed(scroll, 0.25, -3), 0.25);
    assert.equal(speedLabel("scroll", 1), "×1.00");
    assert.equal(speedLabel("ringSpeed", 7.5), "7.50");
});

test("saved speeds are accepted only within the limits and in hundredths", () => {
    assert.ok(containsSpeed(options.ringSpeed, 8.3));
    assert.ok(!containsSpeed(options.ringSpeed, 8.333));
    assert.ok(!containsSpeed(options.scroll, 4.05));
    assert.ok(!containsSpeed(options.scroll, "1"));
});

test("both hosts read the same limits, defaults and steps", () => {
    const shared = JSON.parse(readFileSync(new URL("../web/options.json", import.meta.url)));
    assert.deepEqual(shared.ringSpeed, { min: 1, max: 10, step: 0.25, default: 7.5 });
    assert.deepEqual(shared.scroll, { min: 0.25, max: 4, step: 0.05, default: 1 });
});

test("a typed music speed moves to the listed rates next to it, as on the desktop (D814)", () => {
    assert.equal(movedRate(1.37, 1), 1.5);
    assert.equal(movedRate(1.37, -1), 1.25);
    assert.equal(movedRate(1.37, 2), 1.75);
    assert.equal(movedRate(1.25, 1), 1.5);
    assert.equal(movedRate(4, 1), 4);
    assert.equal(movedRate(0.25, -1), 0.25);
    assert.equal(movedRate(0.3, -1), 0.25);
    assert.equal(movedRate(3.9, 1), 4);
    assert.equal(movedRate(0.83, 0), 0.83);
    // R goes round past either end, as on the desktop (D817).
    assert.equal(movedRate(4, 1, true), 0.25);
    assert.equal(movedRate(0.25, -1, true), 4);
    assert.equal(movedRate(3.9, 1, true), 4);
    assert.equal(movedRate(1.37, 1, true), 1.5);
    assert.equal(clampSpeed(options.rate, readSpeed("0.833")), 0.83);
    assert.equal(clampSpeed(options.rate, readSpeed("9")), 4);
    assert.ok(options.rates.every((rate) => containsSpeed(options.rate, rate)));
});


test("ring motion keeps thousandths and signed whole milliseconds in the shared editor", () => {
    const growth = stepper("appearRate");
    assert.equal(speedLabel("appearRate", growth.default), "0.265");
    assert.equal(movedSpeed(growth, 0.265, -1), 0.264);
    assert.equal(clampSpeed(growth, 0.0004), 0.001);
    assert.equal(clampSpeed(growth, 1.1), 1);
    assert.equal(containsSpeed(growth, 0.2651), false);
    const fade = stepper("slideFadeMs");
    assert.equal(readSpeed("-150", true), -150);
    assert.equal(readSpeed("1-50", true), undefined);
    assert.equal(readSpeed("-,5", true), -0.5);
    assert.equal(readSpeed("-150"), undefined);
    assert.equal(clampSpeed(fade, -0.5), -1);
    assert.equal(clampSpeed(fade, 0.5), 1);
    assert.equal(movedSpeed(fade, 0, -5001), -5000);
    assert.equal(movedSpeed(fade, -149, 1), -148);
    assert.equal(speedLabel("slideFadeMs", -149), "-149 ms");
    assert.equal(speedLabel("slideFadeMs", 149), "+149 ms");
    for (const step of [growth, fade]) {
        const count = Math.round((step.max - step.min) / step.step);
        for (let i = 0; i <= count; i++) {
            const value = movedSpeed(step, step.min, i);
            assert.equal(containsSpeed(step, value), true);
            assert.equal(clampSpeed(step, value), value);
            assert.equal(movedSpeed(step, value, 0), value);
        }
    }
});
