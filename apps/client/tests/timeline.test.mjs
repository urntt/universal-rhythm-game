import assert from "node:assert/strict";
import test from "node:test";
import { Timeline } from "../web/timeline.mjs";

class Range extends EventTarget {
    captured;
    focused = false;
    left = 72.375;
    width = 245.25;
    attributes = new Map();

    getBoundingClientRect() { return { left: this.left, width: this.width }; }
    setPointerCapture(id) { this.captured = id; }
    hasPointerCapture(id) { return this.captured === id; }
    releasePointerCapture(id) { assert.equal(this.captured, id); this.captured = undefined; }
    focus() { this.focused = true; }
    setAttribute(key, value) { this.attributes.set(key, value); }

    pointer(type, fraction, pointerId = 1, overrides) {
        const event = Object.assign(new Event(type, { cancelable: true }), {
            pointerId, isPrimary: pointerId === 1, button: 0, clientX: this.left + fraction * this.width, ...overrides,
        });
        this.dispatchEvent(event);
        return event;
    }
}

function setup() {
    const range = new Range();
    const zoom = new Range();
    const nodes = { seek: range, zoom, wave: { querySelector: () => ({ clientWidth: 0 }) }, elapsed: {}, duration: {} };
    globalThis.document = Object.assign(new EventTarget(), { getElementById: (id) => nodes[id] });
    globalThis.window = new EventTarget();
    const seeks = [];
    const timeline = new Timeline({});
    timeline.set({ start: -4, end: 156 });
    timeline.bindSeek((at) => seeks.push(at), () => {});
    timeline.render({ at: 0, end: 156 });
    return { range, seeks, timeline };
}

test("hits and drags use the full waveform including the pre-roll and zoomed endpoints", () => {
    const { range, seeks, timeline } = setup();
    assert.ok(range.pointer("pointerdown", 0.25).defaultPrevented);
    assert.ok(range.focused);
    assert.ok(range.hasPointerCapture(1));
    assert.ok(timeline.dragging);
    assert.equal(range.attributes.get("aria-valuetext"), "0:36.00");
    assert.ok(!range.dispatchEvent(new Event("touchstart", { cancelable: true })));
    range.pointer("pointermove", -0.25);
    range.pointer("pointermove", 1.5);
    range.pointer("pointerup", 1.5);
    assert.deepEqual(seeks, [36, -4, 156]);
    assert.ok(!timeline.dragging);
    assert.equal(range.captured, undefined);
    timeline.zoom(56);
    timeline.render({ at: 56, end: 156 });
    range.pointer("pointerdown", 0);
    range.pointer("pointerup", 0.5);
    assert.deepEqual(seeks.slice(-2), [16, 56]);
});

test("rounded Home and End input stays inside the zoomed viewport", () => {
    const { range, seeks, timeline } = setup();
    const at = 60.251889734604845;
    timeline.zoom(at);
    timeline.render({ at, end: 156 });
    const { min, max } = range;
    // A native range can return a shorter decimal than the assigned endpoint.
    for (const [input, expected] of [[20.2518897346048, min], [100.251889734605, max], [at, at]]) {
        range.valueAsNumber = input;
        range.dispatchEvent(new Event("input"));
        timeline.render({ at: seeks.at(-1), end: 156 });
        assert.deepEqual([range.min, range.max, seeks.at(-1)], [min, max, expected]);
    }
});

test("the zoom picker and keyboard cycle share one scale and the full song bounds", () => {
    const { timeline, range, seeks } = setup();
    assert.equal(timeline.scale, 1);
    timeline.zoom(76, 8);
    assert.equal(timeline.scale, 8);
    timeline.render({ at: 76, end: 156 });
    assert.deepEqual([range.min, range.max], [66, 86]);
    range.pointer("pointerdown", 0.75);
    range.pointer("pointerup", 0.75);
    assert.deepEqual(seeks, [81]);
    assert.equal(timeline.zoom(81), 16);
    assert.equal(timeline.zoom(81), 1);
    timeline.render({ at: 81, end: 156 });
    assert.deepEqual([range.min, range.max], [-4, 156]);
    timeline.zoom(150, 4);
    timeline.render({ at: 150, end: 156 });
    assert.deepEqual([range.min, range.max], [116, 156]);
    timeline.set({ start: 0, end: 30 });
    assert.equal(timeline.scale, 1);
});

test("a second contact, a non-primary button and a native slider echo cannot override the drag", () => {
    const { range, seeks, timeline } = setup();
    range.pointer("pointerdown", 0.5, 1, { button: 2 });
    range.pointer("pointerdown", 0.75, 2);
    const secondTouch = Object.assign(new Event("touchstart", { cancelable: true }), { touches: [{}, {}] });
    assert.ok(!range.dispatchEvent(secondTouch));
    assert.deepEqual(seeks, []);
    range.pointer("pointerdown", 0.125);
    range.pointer("pointerdown", 0.5, 2);
    range.pointer("pointermove", 0.75, 2);
    range.pointer("pointerup", 0.75, 2);
    range.pointer("lostpointercapture", 0.75, 2);
    range.valueAsNumber = 40;
    range.dispatchEvent(new Event("input"));
    assert.equal(range.valueAsNumber, 16);
    assert.ok(timeline.dragging);
    range.pointer("pointermove", 0.375);
    range.pointer("pointerup", 0.375);
    assert.deepEqual(seeks, [16, 56]);
    // Keyboard and assistive input still use the native range when no pointer owns it.
    range.valueAsNumber = 42;
    range.dispatchEvent(new Event("input"));
    assert.deepEqual(seeks, [16, 56, 42]);
});

test("cancellation, focus loss and changing charts end a drag without applying the release position", () => {
    for (const stop of ["pointercancel", "lostpointercapture", "blur", "hidden", "window", "chart"]) {
        const { range, seeks, timeline } = setup();
        range.pointer("pointerdown", 0.25);
        if (stop === "chart") timeline.set({ start: 0, end: 10 });
        else if (stop === "window") window.dispatchEvent(new Event("blur"));
        else if (stop === "hidden") {
            document.hidden = true;
            document.dispatchEvent(new Event("visibilitychange"));
            document.hidden = false;
        } else if (stop === "blur") range.dispatchEvent(new Event("blur"));
        else range.pointer(stop, 0);
        range.pointer("pointermove", 0.5);
        range.pointer("pointerup", 0.75);
        assert.deepEqual(seeks, [36], stop);
        assert.ok(!timeline.dragging, stop);
        assert.equal(range.captured, undefined, stop);
        range.pointer("pointerdown", 0);
        range.pointer("pointerup", 0);
        assert.deepEqual(seeks, [36, stop === "chart" ? 0 : -4], stop);
    }
});
