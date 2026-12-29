import assert from "node:assert/strict";
import test from "node:test";

// Drive the dialog with a manual frame clock. The real worker and Rust estimator have their
// own numerical tests. Here the contract under test is which operations may change preferences.
class Element extends EventTarget {
    children = [];
    dataset = {};
    classList = { add() {} };
    constructor(tag) { super(); this.tagName = tag.toUpperCase(); }
    append(...items) { this.children.push(...items); }
    prepend(...items) { this.children.unshift(...items); }
    replaceChildren(...items) { this.children = items; }
    querySelector() { return null; }
    contains(item) { return this === item || this.children.includes(item); }
    setAttribute(key, value) { this[key] = value; }
    focus() { document.activeElement = this; }
    select() { this.selected = this.value; }
    scrollIntoView() { this.revealed = true; }
    showModal() { this.open = true; }
    close() {
        this.open = false;
        this.dispatchEvent(new Event("close"));
    }
}

const dialog = new Element("dialog");
const content = new Element("div");
const nodes = { panel: dialog, panelContent: content, panelTitle: new Element("h2"), close: new Element("button") };
globalThis.window = new EventTarget();
globalThis.document = Object.assign(new EventTarget(), {
    documentElement: { lang: "en" },
    createElement: (tag) => new Element(tag),
    createElementNS: (_, tag) => new Element(tag),
    getElementById: (id) => nodes[id],
});

const pattern = { beats: [], duration: 8, warmup: 0, required: 6, maxFrames: 4, maxTaps: 4 };
const stats = { count: 6, medianMs: 25, spreadMs: 6 };
let calls;
let closed;
globalThis.Worker = class {
    postMessage({ serial, type, ...params }) {
        assert.equal(type, "calibrate");
        calls.push(params);
        const sound = params.sound ? stats : null;
        const sight = params.sight ? stats : null;
        const result = { sound, sight, suggestedMs: sound && sight ? -32 : null };
        queueMicrotask(() => this.onmessage({ data: { serial, value: { pattern, result, minimumDriftSeconds: 10 } } }));
    }
    terminate() { closed = true; }
};

const { calibration } = await import("../web/calibration.mjs");
const { SyncReadings } = await import("../web/sync-readings.mjs");
const { panel } = await import("../web/ui.mjs");
const find = (label) => content.children.find((node) => node.textContent?.startsWith(label));

async function open(test, prefs = { offset: 57 }) {
    calls = [];
    closed = false;
    dialog.open = true;
    test.after(() => dialog.close());
    let current = 0;
    let frame;
    test.mock.method(performance, "now", () => current * 1000);
    globalThis.requestAnimationFrame = (next) => { frame = next; return 1; };
    globalThis.cancelAnimationFrame = () => { frame = null; };
    const events = [];
    const player = {
        prefs,
        syncReadings: new SyncReadings(),
        suspend: () => events.push("pause"),
        mixer: Object.assign(new EventTarget(), {
            async calibration(beats, signal) {
                events.push("tones");
                signal.addEventListener("abort", () => events.push("clear"));
                const start = current;
                return () => current - start;
            },
        }),
    };
    await calibration(player, (key, value) => {
        events.push([key, value]);
        player.prefs[key] = value;
    }, () => events.push("back"));
    return {
        events,
        mixer: player.mixer,
        readings: player.syncReadings,
        reroute() { player.mixer.dispatchEvent(new Event("sinkchange")); },
        step(seconds) { current += seconds; return frame(); },
        active() { return Boolean(frame); },
    };
}

test("a queued close from the previous dialog cannot stop a new calibration", async (test) => {
    const { events, active } = await open(test);
    await find("Listen").onclick();
    dialog.dispatchEvent(new Event("close"));
    assert.equal(closed, false);
    assert.ok(active());
    assert.deepEqual(events, ["pause", "tones"]);
    dialog.close();
    assert.ok(closed);
    assert.ok(!active());
    assert.deepEqual(events, ["pause", "tones", "clear"]);
});

test("reopening before the close event ends the old trial immediately", async (test) => {
    const { events, active } = await open(test);
    await find("Listen").onclick();
    // close() removes the open state now, but the browser posts its event for a later turn.
    dialog.open = false;
    panel("Settings", []);
    assert.ok(closed);
    assert.ok(!active());
    assert.deepEqual(events, ["pause", "tones", "clear"]);
    dialog.dispatchEvent(new Event("close"));
    assert.equal(nodes.panelTitle.textContent, "Settings");
    assert.ok(dialog.open);
});

test("both previews leave the current value intact until Apply stores the absolute estimate", async (test) => {
    const { events, step } = await open(test);
    assert.deepEqual(events, ["pause"]);
    await find("Listen").onclick();
    await step(8);
    assert.equal(document.activeElement, find("Listen"));
    assert.equal(find("Apply"), undefined);
    await find("Watch").onclick();
    const pad = content.children.find((node) => node.className === "trial-pad");
    await step(0.125);
    await step(0);
    const key = (repeat) => pad.dispatchEvent(Object.assign(new Event("keydown"), { key: " ", repeat }));
    key(false);
    key(true);
    pad.dispatchEvent(Object.assign(new Event("pointerdown"), { button: 0, isPrimary: true }));
    pad.dispatchEvent(Object.assign(new Event("click"), { detail: 1 }));
    await step(8);
    assert.deepEqual(calls.at(-1).sight.frames, [0.125]);
    assert.equal(calls.at(-1).sight.taps.length, 2);
    for (const preview of ["Try current  +57 ms", "Try estimate  -32 ms"]) {
        await find(preview).onclick();
        assert.equal(document.activeElement, find("Stop"));
        await step(8);
        assert.equal(document.activeElement, find(preview));
        assert.equal(find(preview).revealed, true);
    }
    assert.deepEqual(events, ["pause", "tones", "clear", "tones", "clear", "tones", "clear"]);
    assert.equal(calls.length, 3);
    await find("Apply -32 ms").onclick();
    assert.deepEqual(events.slice(-2), [["offset", -32], "back"]);
    assert.ok(closed);
});

test("blur, Escape and dialog close discard active samples and cancel audio", async (test) => {
    const { events, active } = await open(test);
    await find("Listen").onclick();
    window.dispatchEvent(new Event("blur"));
    assert.equal(active(), false);
    assert.ok(find("Trial cancelled"));
    assert.equal(document.activeElement, find("Listen"));
    await find("Watch").onclick();
    const escape = new Event("cancel", { cancelable: true });
    dialog.dispatchEvent(escape);
    assert.ok(escape.defaultPrevented);
    assert.equal(document.activeElement, find("Watch"));
    assert.equal(find("Trial cancelled").revealed, true);
    await find("Listen").onclick();
    dialog.close();
    assert.ok(closed);
    assert.equal(active(), false);
    assert.deepEqual(events, ["pause", "tones", "clear", "tones", "clear"]);
    assert.equal(calls.length, 1);
});

test("current preview and Apply use the selected local output without changing the global offset", async (test) => {
    const prefs = { offset: -45, calibrationTarget: "wired", wiredOffset: 0 };
    const { events, step } = await open(test, prefs);
    assert.ok(find("Calibration · Wired"));
    assert.ok(find("Try current  0 ms"));
    await find("Listen").onclick();
    await step(8);
    await find("Watch").onclick();
    await step(8);
    await find("Apply -32 ms").onclick();
    assert.deepEqual(events.slice(-2), [["wiredOffset", -32], "back"]);
    assert.equal(prefs.offset, -45);
});

test("holding Escape stops only the preview and returns to its button even when both offsets match", async (test) => {
    const { events, active, step } = await open(test, { offset: -32 });
    await find("Listen").onclick();
    await step(8);
    await find("Watch").onclick();
    await step(8);
    const escape = (repeat) => dialog.dispatchEvent(Object.assign(new Event("keydown", { cancelable: true }), {
        key: "Escape", repeat,
    }));
    for (const preview of ["Try estimate", "Try current"]) {
        await find(preview).onclick();
        assert.ok(active());
        assert.equal(escape(false), false);
        assert.ok(!active());
        assert.equal(escape(true), false);
        assert.equal(document.activeElement, find(preview));
        assert.equal(find(preview)["aria-describedby"], find("Trial cancelled").id);
    }
    assert.equal(escape(false), true);
    assert.deepEqual(events, ["pause", "tones", "clear", "tones", "clear", "tones", "clear"]);
});

test("changing outputs revokes the old estimate and keeps the completed sight trial", async (test) => {
    const { events, reroute, step } = await open(test);
    await find("Listen").onclick();
    await step(8);
    await find("Watch").onclick();
    await step(8);
    const old = find("Apply");
    const preview = find("Try estimate");
    assert.ok(old);
    reroute();
    assert.ok(find("Output changed"));
    assert.equal(find("Apply"), undefined);
    assert.equal(find("Try estimate"), undefined);
    assert.equal(document.activeElement, find("Listen"));
    assert.match(find("Listen").children.at(-1).textContent, /Start/);
    assert.match(find("Watch").children.at(-1).textContent, /MAD/);
    await old.onclick();
    await preview.onclick();
    assert.deepEqual(events, ["pause", "tones", "clear"]);
    await find("Listen").onclick();
    await step(8);
    assert.ok(find("Apply"));
    assert.equal(find("Output changed"), undefined);
    assert.deepEqual(calls.at(-1).sight, calls[2].sight);
    await find("Apply").onclick();
    panel("Settings", []);
    reroute();
    assert.equal(nodes.panelTitle.textContent, "Settings");
    assert.deepEqual(events.slice(-2), [["offset", -32], "back"]);
});

test("a late score cannot reopen the page while its close event is pending", async (test) => {
    const { active, events, reroute, step } = await open(test);
    await find("Listen").onclick();
    await step(8);
    await find("Watch").onclick();
    const pending = step(8);
    dialog.open = false;
    reroute();
    await pending;
    assert.ok(!dialog.open);
    dialog.dispatchEvent(new Event("close"));
    assert.ok(closed);
    assert.ok(!active());
    assert.deepEqual(events, ["pause", "tones", "clear"]);
});

test("an output change during a pending sight score cannot revive the old sound", async (test) => {
    const { active, reroute, step } = await open(test);
    await find("Listen").onclick();
    await step(8);
    await find("Watch").onclick();
    await step(0.125);
    const pending = step(8);
    reroute();
    await pending;
    assert.ok(!active());
    assert.equal(find("Apply"), undefined);
    assert.match(find("Watch").children.at(-1).textContent, /MAD/);
    assert.ok(find("Output changed"));
    await find("Listen").onclick();
    await step(8);
    assert.deepEqual(calls.at(-1).sight.frames, [0.125]);
    assert.ok(find("Apply"));
});

test("a failed audio start during preview retires only the sound result and allows retry", async (test) => {
    const { mixer, events, step } = await open(test);
    await find("Listen").onclick();
    await step(8);
    await find("Watch").onclick();
    await step(8);
    const previous = find("Apply");
    const pending = Promise.withResolvers();
    test.mock.method(mixer, "calibration", () => pending.promise, { times: 1 });
    const starting = find("Try estimate").onclick();
    const pad = content.children.find((node) => node.className === "trial-pad");
    assert.match(pad.children.at(-1).textContent, /Starting audio/);
    assert.ok(find("Stop"));
    pending.reject(Error("Check the output."));
    await starting;
    assert.ok(find("Trial interrupted. Check the output."));
    assert.equal(find("Apply"), undefined);
    assert.match(find("Listen").children.at(-1).textContent, /Start/);
    assert.match(find("Watch").children.at(-1).textContent, /MAD/);
    assert.equal(document.activeElement, find("Listen"));
    await previous.onclick();
    assert.deepEqual(events, ["pause", "tones", "clear"]);
    await find("Listen").onclick();
    await step(8);
    assert.equal(find("Trial interrupted"), undefined);
    assert.ok(find("Apply"));
});

test("a failed clock during a retry clears sound but a user cancellation keeps both results", async (test) => {
    const { mixer, step } = await open(test);
    await find("Listen").onclick();
    await step(8);
    await find("Watch").onclick();
    await step(8);
    const pending = Promise.withResolvers();
    test.mock.method(mixer, "calibration", () => pending.promise, { times: 1 });
    const starting = find("Try current").onclick();
    await find("Stop").onclick();
    pending.reject(Error("After cancellation"));
    await starting;
    assert.ok(find("Trial cancelled"));
    assert.ok(find("Apply"));
    test.mock.method(mixer, "calibration", () => () => { throw Error("Clock stopped."); });
    await find("Listen").onclick();
    await step(0.5);
    assert.ok(find("Trial interrupted. Clock stopped."));
    assert.equal(find("Apply"), undefined);
    assert.match(find("Watch").children.at(-1).textContent, /MAD/);
});

test("an output change stops the tones but leaves a silent trial running", async (test) => {
    const { active, events, reroute, step } = await open(test);
    await find("Listen").onclick();
    await step(8);
    await find("Watch").onclick();
    reroute();
    assert.ok(active());
    await step(8);
    assert.ok(!active());
    assert.equal(calls.at(-1).sound, undefined);
    assert.equal(find("Apply"), undefined);
    await find("Listen").onclick();
    await step(8);
    await find("Try estimate").onclick();
    assert.ok(active());
    reroute();
    assert.ok(!active());
    assert.equal(find("Apply"), undefined);
    assert.ok(find("Output changed"));
    assert.deepEqual(events, ["pause", "tones", "clear", "tones", "clear", "tones", "clear"]);
    dialog.close();
    reroute();
    assert.ok(!dialog.open);
});

test("sync review can enable the monitor without playing audio or losing an earlier trial", async (test) => {
    const { events, step } = await open(test);
    await find("Watch").onclick();
    await step(8);
    const summary = () => find("Watch").children.at(-1).textContent;
    const trial = summary();
    assert.match(trial, /MAD/);
    await find("Sync test").onclick();
    assert.equal(nodes.panelTitle.textContent, "Playback sync");
    assert.match(find("Play for over").textContent, /10 s/);
    await find("Enable monitor").onclick();
    assert.equal(find("Enable monitor"), undefined);
    assert.deepEqual(events, ["pause", ["monitor", true]]);
    const escape = Object.assign(new Event("keydown", { cancelable: true }), { key: "Escape" });
    dialog.dispatchEvent(escape);
    assert.ok(escape.defaultPrevented);
    assert.equal(document.activeElement, find("Sync test"));
    assert.equal(summary(), trial);
});

test("a delayed sync summary cannot replace a new page or change the playback offset", async (test) => {
    const { events, readings } = await open(test, { monitor: true, offset: 57 });
    readings.observe(20, { rate: 1.5 }, 0.057, { leadMs: -5, buffered: 1 });
    let complete;
    test.mock.method(Worker.prototype, "postMessage", function(request, transfer) {
        const { type, serial, samples, rate, offsetMs, audio } = request;
        assert.equal(audio, undefined);
        assert.equal(type, "syncReport");
        assert.deepEqual(transfer, [samples.buffer]);
        assert.deepEqual([...samples], [20, -5]);
        assert.equal(rate, 1.5);
        assert.equal(offsetMs, 57);
        complete = () => this.onmessage({ data: { serial, value: {} } });
    });
    const review = find("Sync test").onclick();
    assert.ok(find("Preparing"));
    await find("Back to calibration").onclick();
    complete();
    await review;
    assert.equal(nodes.panelTitle.textContent, "Timing calibration");
    assert.equal(document.activeElement, find("Sync test"));
    assert.deepEqual(events, ["pause"]);
});

test("a short sync review uses a dash and clears its snapshot before returning", async (test) => {
    const { events, readings } = await open(test, { monitor: true, offset: 0 });
    readings.observe(10, { rate: 1 }, 0, { leadMs: -2, buffered: 4, loopAudio: true, baseMs: 11.6 });
    test.mock.method(Worker.prototype, "postMessage", function({ serial }) {
        const value = {
            medianLeadMs: -2, minLeadMs: -2, maxLeadMs: -2, jitterMs: 0, rate: 1, offsetMs: 0, count: 1,
            spanSeconds: 0, minimumDriftSeconds: 10, driftMsPerMinute: null,
        };
        queueMicrotask(() => this.onmessage({ data: { serial, value } }));
    });
    await find("Sync test").onclick();
    const table = content.children.find((node) => node.tagName === "DL");
    assert.equal(table.children[1].textContent, "-2.0 ms");
    assert.equal(table.children[3].textContent, "—");
    const values = table.children.map((node) => node.textContent);
    const reading = (key) => values[values.indexOf(key) + 1];
    assert.equal(reading("Minimum lead"), "-2.0 ms");
    assert.equal(reading("Maximum lead"), "-2.0 ms");
    assert.equal(reading("Music clock"), "Web Audio loop");
    assert.equal(reading("Music buffered"), "4.0 s");
    assert.equal(reading("Loop processing"), "≈11.6 ms");
    assert.equal(reading("Loop output"), "—");
    assert.ok(!values.includes("Audio minus page"));
    assert.ok(!values.includes("Audio elapsed"));
    assert.match(find("Minimum span").textContent, /10 s/);
    const actions = content.children.find((node) => node.className === "log-actions");
    // No clipboard permission in this harness. Fall back to a selected local, read-only copy.
    await actions.children[1].onclick();
    const preview = content.children.find((node) => node.tagName === "TEXTAREA");
    assert.equal(preview.hidden, false);
    assert.equal(preview.readOnly, true);
    assert.equal(document.activeElement, preview);
    assert.equal(JSON.parse(preview.selected).medianLeadMs, -2);
    assert.equal(JSON.parse(preview.selected).audio, undefined);
    await actions.children[0].onclick();
    preview.selected = undefined;
    await actions.children[1].onclick();
    assert.equal(preview.selected, undefined);
    assert.equal(readings.snapshot(), undefined);
    assert.ok(find("No sync readings"));
    assert.deepEqual(events, ["pause"]);
});

test("loop time and its difference from the page stay local even with a constant lead", async (test) => {
    const { events, readings } = await open(test, { monitor: true, offset: 30 });
    const audio = { leadMs: 30, loopAudio: true, buffered: 4 };
    readings.observe(4000, { rate: 1.5 }, 0.03, { ...audio, clockSeconds: 12 });
    readings.observe(6000, { rate: 1.5 }, 0.03, { ...audio, clockSeconds: 13.875 });
    test.mock.method(Worker.prototype, "postMessage", function({ serial, type, requestLogOptions, ...params }) {
        assert.equal(type, "syncReport");
        assert.deepEqual(Object.keys(params).sort(), ["offsetMs", "rate", "samples"]);
        assert.deepEqual([...params.samples], [4000, 30, 6000, 30]);
        const value = {
            medianLeadMs: 30, minLeadMs: 30, maxLeadMs: 30, jitterMs: 0, rate: 1.5, offsetMs: 30, count: 2,
            spanSeconds: 2, minimumDriftSeconds: 10, driftMsPerMinute: null,
        };
        queueMicrotask(() => this.onmessage({ data: { serial, value } }));
    });
    await find("Sync test").onclick();
    const table = content.children.find((node) => node.tagName === "DL");
    const values = table.children.map((node) => node.textContent);
    const reading = (key) => values[values.indexOf(key) + 1];
    assert.equal(reading("Median lead"), "+30.0 ms");
    assert.equal(reading("Audio elapsed"), "1.875 s");
    assert.equal(reading("Audio minus page"), "-125.0 ms");
    assert.ok(find("A negative difference"));
    const preview = content.children.find((node) => node.tagName === "TEXTAREA");
    assert.equal(JSON.parse(preview.value).spanSeconds, 2);
    assert.ok(!preview.value.includes("1.875"));
    assert.deepEqual(events, ["pause"]);
});
