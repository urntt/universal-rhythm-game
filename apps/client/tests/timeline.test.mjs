import assert from "node:assert/strict";
import test from "node:test";
import { Timeline, tempoAt } from "../web/timeline.mjs";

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
    getAttribute(key) { return this.attributes.get(key); }

    pointer(type, fraction, pointerId = 1, overrides) {
        const event = Object.assign(new Event(type, { cancelable: true }), {
            pointerId, isPrimary: pointerId === 1, button: 0, clientX: this.left + fraction * this.width, ...overrides,
        });
        this.dispatchEvent(event);
        return event;
    }
}

function setup(canvas = { clientWidth: 0 }) {
    const range = new Range();
    const zoom = new Range();
    const nodes = { seek: range, zoom, wave: { querySelector: () => canvas }, elapsed: {}, duration: {} };
    globalThis.document = Object.assign(new EventTarget(), { getElementById: (id) => nodes[id] });
    globalThis.window = new EventTarget();
    const seeks = [];
    const timeline = new Timeline({});
    timeline.set({ start: -4, end: 156 });
    timeline.bindSeek((at) => seeks.push(at), () => {});
    timeline.render({ at: 0, end: 156 });
    return { range, seeks, timeline };
}

test("paused redraws preserve timeline readings without repeating slider announcements", () => {
    const { timeline, range } = setup();
    let changes = 0;
    const set = range.setAttribute.bind(range);
    range.setAttribute = (key, value) => {
        changes++;
        set(key, value);
    };
    timeline.render({ at: 0, end: 156 });
    timeline.render({ at: 0.002, end: 156 });
    assert.equal(changes, 0);
    assert.equal(range.value, 0.002);
    timeline.render({ at: 0.009, end: 156 });
    assert.equal(changes, 1);
    assert.equal(range.getAttribute("aria-valuetext"), "0:00.01");
});

test("zoom and chart replacement set the keyboard range before another frame can arrive", () => {
    const { timeline, range } = setup();
    timeline.zoom(76, 8);
    assert.deepEqual([range.min, range.value, range.max], [66, 76, 86]);
    timeline.set({ start: -0.5, end: 8.62 });
    assert.deepEqual([range.min, range.value, range.max], [-0.5, -0.5, 8.62]);
    assert.equal(range.getAttribute("aria-valuetext"), "−0:00.50");
});

test("a hidden waveform follows the latest time without measuring or drawing its canvas", () => {
    let reads = 0;
    const cursors = [];
    let width = 0;
    const { timeline, range } = setup({
        get clientWidth() { ++reads; return width; },
        clientHeight: 40,
        getContext() {
            return {
                setTransform() {}, clearRect() {}, fillRect() {}, beginPath() {}, fill() {},
                arc(x) { cursors.push(x); },
            };
        },
    });
    width = 160;
    globalThis.devicePixelRatio = 1;
    document.documentElement = { classList: { contains: () => false } };
    timeline.info.bars = [8];
    timeline.info.density = [1, 2];
    timeline.info.bucket = 80;
    for (const at of [10, 20, 30]) timeline.render({ at, end: 156 }, false);
    assert.equal(range.value, 30);
    assert.equal(range.getAttribute("aria-valuetext"), "0:30.00");
    assert.equal(reads, 1);
    assert.deepEqual(cursors, []);
    timeline.render({ at: 30, end: 156 });
    assert.deepEqual(cursors, [34]);
});

function timelineBars(width, start, end) {
    const bars = [], ticks = [];
    const canvas = {
        clientWidth: 0, clientHeight: 40,
        getContext: () => ({
            setTransform() {}, clearRect() { bars.length = ticks.length = 0; }, beginPath() {}, fill() {}, arc() {},
            fillRect(x, y, w, h) {
                if (w === 1.9) bars.push([x, h]);
                if (w === 1 || w === 6) ticks.push([x, y, w, h]);
            },
        }),
    };
    const { timeline } = setup(canvas);
    globalThis.devicePixelRatio = 1.5;
    document.documentElement = { classList: { contains: () => false } };
    canvas.clientWidth = width;
    timeline.set({ start, end, bars: [], bucket: 0.5, density: Array(20).fill(0) });
    const draw = (at) => {
        timeline.render({ at, end });
        return bars.filter(([, height]) => height > 2);
    };
    return { timeline, draw, ticks };
}

test("the BPM readout is right-continuous and does not scan the rest of a dense chart", () => {
    const marks = [[-0.25, 120], [1.25, 90], [1.25, 100], [5.75, 150]];
    assert.equal(tempoAt([], 0), undefined);
    assert.equal(tempoAt(marks, -1), marks[0]);
    assert.equal(tempoAt(marks, 1.25 - Number.EPSILON), marks[0]);
    assert.equal(tempoAt(marks, 1.25), marks[2]);
    assert.equal(tempoAt(marks, 20), marks[3]);
    let reads = 0;
    const changes = new Proxy(Array.from({ length: 100_000 }, (_, i) => [i, 100 + i % 2]), {
        get(array, key) {
            if (typeof key === "string" && /^\d+$/.test(key)) ++reads;
            return array[key];
        },
    });
    assert.deepEqual(tempoAt(changes, 1.1), [1, 101]);
    assert.ok(reads <= 20, String(reads));
});

test("measure lines follow the meter and only actual BPM changes get a foot at the bottom", () => {
    const { timeline, draw, ticks } = timelineBars(250, -0.25, 12.25);
    const bars = [-0.25, 1.25, 2.75, 4.25, 5.75, 7.35, 8.95, 10.55, 12.15, 12.25];
    const tempo = [[-0.25, 120], [4.25, 120], [5.75, 150], [12.25, 180]];
    timeline.set({ ...timeline.info, bars, tempo });
    const positions = w => ticks.filter(tick => tick[2] === w).map(tick => Math.round(tick[0]));
    draw(0);
    assert.deepEqual(positions(1), [0, 30, 60, 90, 120, 152, 184, 216, 248]);
    assert.deepEqual(positions(6), [117]);
    timeline.zoom(5.75, 2);
    draw(5.75);
    assert.deepEqual(positions(1), [5, 65, 125, 189]);
    assert.deepEqual(positions(6), [122]);
    timeline.set({ ...timeline.info, bars: [], tempo: [[0, 60]] });
    draw(0);
    assert.deepEqual(ticks, []);
});

test("replacing timing data recenters the active zoom and refreshes tempo ticks without a chart reset", () => {
    const { timeline, ticks } = timelineBars(160, 0, 4);
    timeline.zoom(2, 2);
    const wave = timeline.audio = { duration: 8, peaks: Float32Array.of(0.5) };
    timeline.marks = [5];
    timeline.info = { ...timeline.info, end: 8, bars: [0, 2, 4, 6], tempo: [[0, 120], [6, 150]] };
    timeline.render({ at: 2, end: 8 });
    const seek = document.getElementById("seek");
    assert.deepEqual([seek.min, seek.max], [0, 4]);
    timeline.render({ at: 5.5, end: 8 });
    assert.deepEqual([seek.min, seek.max], [3.5, 7.5]);
    assert.deepEqual(ticks.filter(tick => tick[2] === 6 && tick[1] === 38).map(tick => tick[0]), [97]);
    assert.deepEqual(timeline.marks, [5]);
    assert.equal(timeline.audio, wave);
    assert.equal(timeline.scale, 2);
});

test("dense measure and tempo marks leave room for the waveform and reappear after zooming", () => {
    const { timeline, draw, ticks } = timelineBars(172, 0, 10);
    const bars = Array.from({ length: 100_000 }, (_, i) => i / 10_000);
    const tempo = bars.map((at, i) => [at, 100 + i % 2]);
    timeline.set({ ...timeline.info, bars, tempo });
    for (const zoom of [1, 16]) {
        timeline.zoom(5, zoom);
        draw(5);
        const measures = ticks.filter(tick => tick[2] === 1);
        const changes = ticks.filter(tick => tick[2] === 6);
        assert.ok(measures.length > 1 && measures.length <= 29, String(measures.length));
        assert.ok(changes.length > 1 && changes.length <= 22, String(changes.length));
        assert.ok(measures.at(-1)[0] > 160 && changes.at(-1)[0] > 156);
    }
});

async function analyze(test, channels, count) {
    const { waveform } = await import("../web/media.mjs");
    globalThis.OfflineAudioContext = class {
        async decodeAudioData() {
            return {
                duration: channels[0].length / 12_000, sampleRate: 12_000,
                numberOfChannels: channels.length, getChannelData: (i) => channels[i],
            };
        }
    };
    test.after(() => { delete globalThis.OfflineAudioContext; });
    return waveform(new Uint8Array(4), Infinity, count);
}

test("zoom separates nearby stereo pulses in a four-minute song without dropping the last frame", async (test) => {
    const { timeline, draw } = timelineBars(1800, 0, 240);
    timeline.prefs.wave = true;
    const left = new Float32Array(240 * 12_000);
    const right = left.slice();
    left[0] = 0.25;
    left[120 * 12_000 + 60] = 1;
    right[120 * 12_000 + 660] = -0.25;
    right[right.length - 1] = -1;
    timeline.audio = await analyze(test, [left, right]);
    assert.deepEqual(draw(120), [[0, 17], [900, 32], [1797, 32]]);
    // At 16x each column spans 25 ms. The pulses are 50 ms apart in the old 100 ms bucket.
    timeline.zoom(120, 16);
    assert.deepEqual(draw(120), [[900, 32], [906, 17]]);
    assert.deepEqual(draw(240), [[1797, 32]]);
    assert.ok(timeline.audio.peaks.byteLength <= 150 * 1024);
});

test("the shortest clips get a bin per sample and explicit waveform sizes stay available", async (test) => {
    const { timeline, draw } = timelineBars(9, 0, 3 / 12_000);
    const channel = Float32Array.of(-1, 0, 0.25);
    timeline.prefs.wave = true;
    timeline.audio = await analyze(test, [channel]);
    assert.deepEqual([...timeline.audio.peaks], [1, 0, 0.25]);
    assert.deepEqual(draw(0), [[0, 32], [6, 17]]);
    const custom = await analyze(test, [channel], 2);
    assert.deepEqual([...custom.peaks], [1, 0.25]);
});

test("narrow waveform columns keep transients through pre-roll, a partial last column and zoom", () => {
    const { timeline, draw } = timelineBars(10, -2, 8);
    timeline.prefs.wave = true;
    const peaks = new Float32Array(20);
    timeline.audio = { duration: 10, peaks };
    // Columns cover [-2, 1), [1, 4), [4, 7), [7, 8). The larger
    // peak at exactly 8 belongs outside the visible span.
    peaks[1] = 0.25;
    peaks[3] = 0.25;
    peaks[7] = 1;
    peaks[15] = 0.25;
    peaks[16] = 1;
    assert.deepEqual(draw(2), [[0, 17], [3, 32], [9, 17]]);
    timeline.zoom(4.5, 2);
    // [2, 7) ends just before the final visible transient from the full span.
    assert.deepEqual(draw(4.5), [[3, 32]]);
    timeline.prefs.wave = false;
    assert.deepEqual(draw(4.5), []);
});

test("a single density bucket is never lost between columns and the busiest bucket sets the height", () => {
    const { timeline, draw } = timelineBars(10, -2, 8);
    timeline.prefs.density = true;
    const { density } = timeline.info;
    density[0] = 1;
    density[1] = density[15] = 2;
    density[7] = 4;
    density[16] = 4;
    assert.deepEqual(draw(2), [[0, 19], [3, 36], [9, 19]]);
    density.fill(0);
    for (let index = 0; index < 16; ++index) {
        density[index] = 1;
        assert.equal(draw(2).length, 1, "bucket " + index);
        density[index] = 0;
    }
});

test("decimal bucket boundaries do not leak into their neighbors", () => {
    const { timeline, draw } = timelineBars(300, 0, 1);
    timeline.info.bucket = 0.01;
    timeline.info.density = Array.from({ length: 100 }, (_, i) => i % 2);
    timeline.prefs.density = true;
    const columns = Array.from({ length: 50 }, (_, i) => 6 * i + 3);
    assert.deepEqual(draw(0.5).map(([x]) => x), columns);
    timeline.prefs.density = false;
    timeline.prefs.wave = true;
    timeline.audio = { duration: 1, peaks: Float32Array.from(timeline.info.density) };
    assert.deepEqual(draw(0.5).map(([x]) => x), columns);
});

test("a decimal pre-roll keeps the first alternating peaks on their own columns", () => {
    const { timeline, draw } = timelineBars(258, -2.1, 6.5);
    timeline.info.bucket = 0.1;
    timeline.info.density = Array.from({ length: 65 }, (_, i) => i % 2);
    const columns = Array.from({ length: 32 }, (_, i) => 66 + i * 6);
    timeline.prefs.density = true;
    assert.deepEqual(draw(0.5).map(([x]) => x), columns);
    timeline.prefs.density = false;
    timeline.prefs.wave = true;
    timeline.audio = { duration: 6.5, peaks: Float32Array.from(timeline.info.density) };
    assert.deepEqual(draw(0.5).map(([x]) => x), columns);
});

test("zoom can show a single audio bucket in several columns without crossing the music boundaries", () => {
    const { timeline, draw } = timelineBars(12, -2, 2);
    timeline.prefs.wave = true;
    timeline.audio = { duration: 1, peaks: new Float32Array([1]) };
    assert.deepEqual(draw(0), [[6, 32]]);
    timeline.zoom(0.5, 4);
    assert.deepEqual(draw(0.5), [[0, 32], [3, 32], [6, 32], [9, 32]]);
});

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

test("pointer and native input on a disabled timeline cannot carry across an opening", () => {
    const { range, seeks, timeline } = setup();
    range.disabled = true;
    range.pointer("pointerdown", 0.25);
    range.dispatchEvent(new Event("input"));
    assert.equal(timeline.dragging, false);
    assert.equal(range.captured, undefined);
    range.disabled = false;
    range.pointer("pointermove", 0.5);
    range.pointer("pointerup", 0.75);
    assert.deepEqual(seeks, []);
    range.pointer("pointerdown", 0.25);
    timeline.setSeekEnabled(false);
    assert.equal(range.disabled, true);
    assert.equal(range.captured, undefined);
    timeline.setSeekEnabled(true);
    range.pointer("pointerup", 1);
    assert.deepEqual(seeks, [36]);
    range.pointer("pointerdown", 0.5);
    range.pointer("pointerup", 0.5);
    assert.deepEqual(seeks, [36, 76]);
});

test("native seeking announces the new value before the worker can reply", () => {
    const { range, seeks, timeline } = setup();
    const elapsed = document.getElementById("elapsed");
    for (const [at, text] of [[-4, "−0:04.00"], [12.125, "0:12.13"], [156, "2:36.00"]]) {
        range.valueAsNumber = at;
        range.dispatchEvent(new Event("input"));
        assert.equal(seeks.at(-1), at);
        assert.equal(range.getAttribute("aria-valuetext"), text);
        assert.equal(elapsed.textContent, text);
    }
    timeline.render({ at: 36, end: 156 });
    assert.equal(range.getAttribute("aria-valuetext"), "0:36.00");
    assert.equal(elapsed.textContent, "0:36.00");
});

test("a late draw cannot replace the visible time under a moving pointer", () => {
    const { range, seeks, timeline } = setup();
    const elapsed = document.getElementById("elapsed");
    range.pointer("pointerdown", 0.25);
    assert.equal(elapsed.textContent, "0:36.00");
    range.pointer("pointermove", 0.75);
    timeline.render({ at: 36, end: 156 });
    assert.equal(range.getAttribute("aria-valuetext"), "1:56.00");
    assert.equal(elapsed.textContent, "1:56.00");
    range.pointer("pointerup", 0.5);
    assert.equal(elapsed.textContent, "1:16.00");
    assert.deepEqual(seeks, [36, 116, 76]);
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

test("a resized or shifted waveform cannot reinterpret the final pointer position", () => {
    for (const change of ["resize", "left", "width", "hidden"]) {
        const { range, seeks, timeline } = setup();
        range.pointer("pointerdown", 0.5);
        const held = range.pointer("pointermove", 0.75);
        if (change === "resize") window.dispatchEvent(new Event("resize"));
        if (change === "left") range.left += 16;
        if (change === "width") range.width *= 2;
        if (change === "hidden") range.width = 0;
        if (change !== "resize") {
            // A layout change can precede the resize event, or happen without one.
            const event = change === "width" ? "pointerup" : "pointermove";
            range.pointer(event, 0, 1, { clientX: held.clientX });
        }
        assert.ok(!timeline.dragging && !range.hasPointerCapture(1), change);
        range.width = 300;
        range.pointer("pointerup", 0.25);
        assert.deepEqual(seeks, [76, 116], change);
        range.pointer("pointerdown", 0.25);
        range.pointer("pointerup", 0.25);
        assert.deepEqual(seeks, [76, 116, 36], change);
    }
});

test("zooming during a drag releases the previous span before accepting another seek", () => {
    const { range, seeks, timeline } = setup();
    range.pointer("pointerdown", 0.75);
    timeline.zoom(116, 4);
    assert.ok(!timeline.dragging && !range.hasPointerCapture(1));
    range.pointer("pointerup", 0.75);
    assert.deepEqual(seeks, [116]);
    assert.equal(range.min, 96);
    assert.equal(range.max, 136);
    range.pointer("pointerdown", 0.25);
    range.pointer("pointerup", 0.25);
    assert.deepEqual(seeks, [116, 106]);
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
