import assert from "node:assert/strict";
import test from "node:test";

import { elements, frame, movie, music, prefs, tones } from "./media-fixture.mjs";

const { Client } = await import("../web/client.mjs");
const { Player } = await import("../web/player.mjs");

function pendingPlayer(test) {
    globalThis.ResizeObserver = class { observe() {} };
    elements.resume = {};
    elements.wave = { querySelector() {} };
    elements.stage = { classList: new Set(), removeAttribute(key) { delete this[key]; } };
    test.after(() => { delete elements.stage; });
    for (const method of ["controls", "createPainter", "appearance", "invalidate", "reveal"]) {
        test.mock.method(Player.prototype, method, () => {});
    }
    const calls = [];
    test.mock.method(Client.prototype, "call", (_, { command, now, offset, a, b, id }) =>
        new Promise((resolve, reject) => calls.push({ command, now, offset, a, b, id, resolve, reject })));
    const player = new Player(prefs);
    player.info = { sounds: [], bookmarkTolerance: 0.001 };
    test.mock.method(player.timeline, "render", () => {});
    player.mixer.clear();
    music.src = "test";
    music.duration = 10;
    test.after(() => player.mixer.clear());
    return { player, calls };
}

function timedPlayer(test, muted = true) {
    const pending = pendingPlayer(test);
    music.muted = muted;
    test.after(() => { delete music.muted; });
    test.mock.timers.enable({ apis: ["setTimeout"] });
    let now = 0;
    let elapsed = 0;
    test.mock.method(performance, "now", () => now);
    // A timeout may fire before the monotonic clock reaches its deadline.
    const tick = (millis, clock = millis) => {
        now = clock;
        test.mock.timers.tick(millis - elapsed);
        elapsed = millis;
    };
    return { ...pending, tick };
}

test("cancelling a pending chart only disposes the candidate worker", async (test) => {
    const { player, calls } = pendingPlayer(test);
    elements.loading = {};
    elements.chart = {};
    test.after(() => { delete elements.loading; delete elements.chart; });
    const previous = player.info;
    previous.id = "original";
    player.state = { ...frame, playing: false };
    const lookup = Promise.withResolvers();
    const started = Promise.withResolvers();
    player.preferred = () => { started.resolve(); return lookup.promise; };
    const disposed = test.mock.method(Client.prototype, "dispose", () => {});
    const next = new AbortController();
    const loading = player.open({ files: [] }, undefined, undefined, undefined, next.signal);
    await Promise.resolve();
    assert.equal(calls.length, 1);
    calls[0].resolve({ info: { id: "replacement", record: {} } });
    await started.promise;
    next.abort();
    assert.equal(disposed.mock.callCount(), 1);
    lookup.resolve("another");
    await assert.rejects(loading, { name: "AbortError" });
    assert.equal(calls.length, 1);
    assert.equal(disposed.mock.callCount(), 1);
    assert.equal(player.info, previous);
    assert.equal(elements.chart.value, "original");
    assert.equal(elements.loading.hidden, true);
});

test("a single resume request cannot restart after leaving while the reply is pending", async (test) => {
    const { player, calls } = timedPlayer(test);
    player.info.start = 0;
    player.state = { ...frame, at: 0, playing: false, loop: null };
    player.resumePosition = () => 4;
    const first = elements.resume.onclick();
    await elements.resume.onclick();
    assert.deepEqual(calls.map(({ command, a }) => [command, a]), [["resume", 4]]);
    const leaving = player.suspend();
    assert.equal(calls[1].command, "pause");
    calls[1].resolve({ ...frame, playing: false, position: 4 });
    await leaving;
    calls[0].resolve({ ...frame, playing: true, position: 4 });
    await first;
    assert.equal(player.state.playing, false);
    assert.equal(player.state.at, 4);
});

test("completing a loop cannot send a late seek after the next input", async (test) => {
    const { player, calls } = timedPlayer(test);
    player.state = { ...frame, at: 5, playing: false };
    await player.toggleLoop();
    assert.equal(player.timeline.pending, 5);
    player.state.at = 3;
    const mark = player.toggleLoop();
    const seek = player.control("seek", 4.5);
    assert.deepEqual(calls.map(({ command, a, b }) => [command, a, b]), [["beginLoop", 5, 3], ["seek", 4.5, 0]]);
    const loop = { ...frame, playing: false, loop: [3, 5], position: 3, visual: 3 };
    calls[0].resolve(loop);
    calls[1].resolve({ ...loop, position: 4.5, visual: 4.5 });
    await Promise.all([mark, seek]);
    assert.equal(calls.length, 2);
    assert.equal(player.timeline.pending, undefined);
    assert.equal(player.state.at, 4.5);
    const draws = player.timeline.render.mock.calls;
    assert.deepEqual(draws.map(({ arguments: [state, visible] }) => [state.at, visible]), [[4.5, false]]);
    assert.equal(elements.notice.textContent, "Loop enabled");
});

test("loop markers use the latest slider input while the worker is still seeking", async (test) => {
    const { player, calls } = timedPlayer(test);
    const paused = { ...frame, playing: false, at: 0, position: 0, visual: 0 };
    player.state = paused;
    const a = player.control("seek", 2);
    await player.toggleLoop();
    const b = player.control("seek", 5);
    calls[0].resolve({ ...paused, position: 2, visual: 2 });
    await a;
    const mark = player.toggleLoop();
    assert.deepEqual(calls.map(({ command, a, b }) => [command, a, b]), [
        ["seek", 2, 0], ["seek", 5, 0], ["beginLoop", 2, 5],
    ]);
    calls[1].resolve({ ...paused, position: 5, visual: 5 });
    calls[2].resolve({ ...paused, position: 2, visual: 2, loop: [2, 5] });
    await Promise.all([b, mark]);
    assert.equal(player.state.at, 2);
    assert.equal(player.timeline.pending, undefined);
});

test("stepping and marking twice uses both worker destinations before a later seek", async (test) => {
    const { player, calls } = timedPlayer(test);
    const paused = { ...frame, at: 1, position: 1, visual: 1, playing: false };
    player.state = paused;
    const first = player.control("beats", 1);
    const a = player.toggleLoop();
    const next = player.control("measures", 1);
    const b = player.toggleLoop();
    const last = player.control("seek", 8);
    calls[0].resolve({ ...paused, position: 1.5 });
    await first;
    await new Promise(setImmediate);
    assert.equal(player.timeline.pending, 1.5);
    assert.deepEqual(calls.map((call) => call.command), ["beats", "measures"]);
    calls[1].resolve({ ...paused, position: 3 });
    await next;
    await new Promise(setImmediate);
    assert.deepEqual(calls.slice(2).map(({ command, a, b }) => [command, a, b]), [
        ["beginLoop", 1.5, 3], ["seek", 8, 0],
    ]);
    const loop = { ...paused, position: 1.5, loop: [1.5, 3] };
    calls[2].resolve(loop);
    calls[3].resolve({ ...loop, position: 8 });
    await Promise.all([a, b, last]);
    assert.equal(player.state.at, 8);
    assert.equal(player.timeline.pending, undefined);
});

test("a bookmark captures the requested position even if a second move follows", async (test) => {
    const { player, calls } = timedPlayer(test);
    const paused = { ...frame, playing: false, position: 1, at: 1 };
    player.state = paused;
    const seek = player.control("seek", 6);
    const mark = player.bookmarkPosition();
    const step = player.control("frames", -1, 60);
    const previous = player.bookmarkPosition();
    calls[0].resolve({ ...paused, position: 6 });
    calls[1].resolve({ ...paused, position: 6 - 1 / 60 });
    await Promise.all([seek, step]);
    assert.equal(await mark, 6);
    assert.equal(await previous, 6 - 1 / 60);
    assert.equal(await player.bookmarkPosition(), 6 - 1 / 60);
});

test("a bookmark after a loop starts uses the return to A, even before the next seek", async (test) => {
    const { player, calls } = timedPlayer(test);
    const paused = player.state = { ...frame, at: 2, position: 2, playing: false };
    await player.toggleLoop();
    const move = player.control("seek", 6);
    const loop = player.toggleLoop();
    const mark = player.bookmarkPosition();
    const after = player.control("seek", 4);
    calls[0].resolve({ ...paused, position: 6 });
    calls[1].resolve({ ...paused, loop: [2, 6] });
    calls[2].resolve({ ...paused, position: 4, loop: [2, 6] });
    await Promise.all([move, loop, after]);
    assert.equal(await mark, 2);
    assert.equal(player.state.at, 4);
});

test("a failed step cannot change a marker and releases later controls", async (test) => {
    const { player, calls } = timedPlayer(test);
    const paused = { ...frame, playing: false, position: 1, at: 1 };
    player.state = paused;
    await player.toggleLoop();
    const step = player.control("seconds", 1);
    const marker = player.toggleLoop();
    const seek = player.control("seek", 6);
    calls[0].reject(Error("step failed"));
    await assert.rejects(step, /step failed/);
    await marker;
    await new Promise(setImmediate);
    assert.equal(player.timeline.pending, 1);
    assert.deepEqual(calls.map((call) => call.command), ["seconds", "seek"]);
    calls[1].resolve({ ...paused, position: 6 });
    await seek;
    const retry = player.toggleLoop();
    assert.deepEqual([calls[2].command, calls[2].a, calls[2].b], ["beginLoop", 1, 6]);
    calls[2].resolve({ ...paused, loop: [1, 6] });
    await retry;
});

test("pausing while waiting for A excludes the wait for the step from the song position", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    const play = player.toggle();
    calls[0].resolve(frame);
    await play;
    tick(100);
    const step = player.control("seconds", 1);
    const mark = player.toggleLoop();
    tick(125);
    const pausedAt = player.mixer.time;
    const pause = player.suspend();
    tick(725);
    calls[1].resolve({ ...frame, position: 6.45 });
    await Promise.all([step, mark]);
    await new Promise(setImmediate);
    assert.equal(player.timeline.pending, 6.45);
    assert.deepEqual(calls.map((call) => call.command), ["play", "seconds", "pause"]);
    assert.equal(calls[2].now, pausedAt);
    calls[2].resolve({ ...frame, playing: false, position: 6.5 });
    await pause;
    assert.equal(player.state.position, 6.5);
});

test("a pause behind a marker bounds earlier commands but not the next play", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    const play = player.toggle();
    calls[0].resolve(frame);
    await play;
    const step = player.control("beats", 1);
    const mark = player.toggleLoop();
    const slower = player.control("rate", 0.5);
    tick(100);
    const pause = player.suspend();
    tick(200);
    const resume = player.toggle();
    tick(800);
    calls[1].reject(Error("step failed"));
    await assert.rejects(step, /step failed/);
    await mark;
    await new Promise(setImmediate);
    assert.deepEqual(calls.slice(2).map(({ command, now }) => [command, now]), [
        ["rate", 0.1], ["pause", 0.1], ["play", 0.8],
    ]);
    const state = { ...frame, rate: 0.5, position: 5.45 };
    calls[2].resolve(state);
    calls[3].resolve({ ...state, playing: false });
    calls[4].resolve(state);
    await Promise.all([slower, pause, resume]);
    assert.ok(player.state.playing);
    assert.equal(player.timeline.pending, undefined);
});

test("pausing while waiting for B silences audio immediately and keeps the loop", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const play = player.toggle();
    calls[0].resolve(frame);
    await play;
    assert.equal(music.paused, false);
    await player.toggleLoop();
    const step = player.control("seconds", 1);
    const mark = player.toggleLoop();
    const pausedAt = player.mixer.time;
    const pause = player.suspend();
    assert.equal(music.paused, true);
    tick(500);
    calls[1].resolve({ ...frame, position: 6.25 });
    await step;
    await new Promise(setImmediate);
    assert.deepEqual(calls.map((call) => call.command), ["play", "seconds", "beginLoop", "pause"]);
    assert.equal(calls[2].now, pausedAt);
    assert.equal(calls[3].now, pausedAt);
    const state = { ...frame, loop: [5.25, 6.25] };
    calls[2].resolve(state);
    await mark;
    assert.equal(music.paused, true);
    calls[3].resolve({ ...state, playing: false });
    await pause;
    assert.equal(player.state.playing, false);
    assert.deepEqual(player.state.loop, state.loop);
});

function selectablePlayer(test) {
    const { player, calls } = pendingPlayer(test);
    elements.loading = {};
    elements.chart = {};
    test.after(() => { delete elements.loading; delete elements.chart; });
    player.info = { ...player.info, id: "easy", charts: ["easy", "normal", "hard"] };
    player.source = { files: [] };
    test.mock.method(player, "details", () => {});
    test.mock.method(player.mixer, "load", () => {});
    test.mock.method(player.timeline, "set", () => {});
    return { player, calls };
}

test("selecting a preferred difficulty before first load keeps timing with its own video bytes", async (test) => {
    const { player, calls } = selectablePlayer(test);
    test.mock.method(player, "control", () => {});
    player.preferred = () => "hard";
    const easy = { video: new Uint8Array([1]) };
    const timing = { period: 0.02, frames: new Float64Array([0, 1, 3]) };
    for (const reuse of [true, false]) {
        const open = player.open(player.source);
        await new Promise(setImmediate);
        const info = { id: "easy", record: {}, media: { video: "pv.webm" }, videoTiming: timing };
        calls.shift().resolve({ info, media: easy });
        await new Promise(setImmediate);
        const hard = { video: new Uint8Array([2]) };
        calls.shift().resolve({ info: { id: "hard" }, retained: reuse ? ["video"] : [], media: reuse ? {} : hard });
        await open;
        const [selected, media] = player.mixer.load.mock.calls.at(-1).arguments;
        assert.equal(selected.videoTiming, reuse ? timing : undefined);
        assert.equal(media.video, (reuse ? easy : hard).video);
    }
});

test("a rejected chart or layout keeps the old frame but an accepted one retires it immediately", async (test) => {
    const { player, calls } = selectablePlayer(test);
    test.mock.method(player, "control", () => {});
    for (const command of [() => player.select("hard"), () => player.layout("lines")]) {
        elements.stage["aria-describedby"] = "scoreLabel scoreValue scoreUnit";
        elements.stage.classList.clear();
        const before = command();
        await new Promise(setImmediate);
        calls.shift().reject(Error("unsupported"));
        await assert.rejects(before, /unsupported/);
        assert.equal(elements.stage.classList.size, 0);
        assert.equal(elements.stage["aria-describedby"], "scoreLabel scoreValue scoreUnit");
        const after = command();
        await new Promise(setImmediate);
        calls.shift().resolve({ info: { id: "hard", field: "lines" }, media: {} });
        await after;
        assert.ok(elements.stage.classList.has("awaiting-frame"));
        assert.equal(elements.stage["aria-describedby"], undefined);
    }
});

test("changing views preserves the chart session but selecting or reopening starts a new one", async (test) => {
    const { player, calls } = selectablePlayer(test);
    test.mock.method(player, "control", () => {});
    const { source } = player;
    const changes = [];
    player.onchartchange = () => changes.push([player.openingChart, player.info?.id]);
    const open = async (request, id) => {
        await new Promise(setImmediate);
        calls.shift().resolve({ info: { id }, media: {} });
        await request;
        assert.equal(player.info.id, id);
        return player.chartSession;
    };
    const first = await open(player.open(source), "easy");
    assert.ok(first);
    const info = player.info;
    assert.equal(await open(player.layout("lines"), "easy"), first);
    assert.notEqual(player.info, info);
    const next = await open(player.select("hard"), "hard");
    assert.notEqual(next, first);
    const retry = player.select("easy");
    await new Promise(setImmediate);
    calls.shift().reject(Error("missing chart"));
    await assert.rejects(retry);
    assert.equal(player.chartSession, next);
    assert.notEqual(await open(player.open(source), "hard"), next);
    assert.deepEqual(changes, [
        [true, "easy"], [false, "easy"],
        [true, "easy"], [false, "hard"],
        [true, "hard"], [false, "hard"],
        [true, "hard"], [false, "hard"],
    ]);
});

test("a chart switch discards pending marks and controls for the old chart", async (test) => {
    const { player, calls } = timedPlayer(test);
    elements.loading = {};
    elements.chart = {};
    test.after(() => { delete elements.loading; delete elements.chart; });
    const paused = player.state = { ...frame, playing: false };
    await player.toggleLoop();
    const step = player.control("seconds", 1);
    const bookmark = player.bookmarkPosition();
    const mark = player.toggleLoop();
    const seek = player.control("seek", 7);
    const select = player.select("next");
    await new Promise(setImmediate);
    assert.equal(calls.length, 2);
    calls[0].resolve({ ...paused, position: 6.25 });
    await Promise.all([step, mark, seek]);
    assert.equal(await bookmark, undefined);
    assert.equal(calls.length, 2);
    calls[1].reject(Error("chart unavailable"));
    await assert.rejects(select, /chart unavailable/);
    assert.equal(player.timeline.pending, paused.at);
    const retry = player.toggleLoop();
    assert.equal(calls[2].command, "beginLoop");
    calls[2].resolve({ ...paused, loop: [5.25, 6.25] });
    await retry;
});

test("a new difficulty supersedes an earlier choice while its worker is busy", async (test) => {
    const { player, calls } = selectablePlayer(test);
    const changes = [];
    player.onchartchange = () => changes.push(player.openingChart);
    const first = player.select("normal");
    await new Promise(setImmediate);
    const next = player.select("hard");
    const last = player.select("expert");
    const finished = Promise.allSettled([first, next, last]);
    assert.equal(player.openingChart, true);
    assert.deepEqual(calls.map((call) => call.id), ["normal"]);
    calls.shift().reject(Error("normal unavailable"));
    await new Promise(setImmediate);
    assert.deepEqual(calls.map((call) => call.id), ["expert"]);
    assert.equal(player.openingChart, true);
    test.mock.method(player, "control", () => {});
    calls.shift().resolve({ info: { id: "expert" }, media: {} });
    const results = await finished;
    assert.deepEqual(results.map((result) => result.status), ["fulfilled", "fulfilled", "fulfilled"]);
    assert.equal(player.info.id, "expert");
    assert.equal(player.openingChart, false);
    assert.deepEqual(changes, [true, false]);
});

test("a selection can return to the original level before making a worker request", async (test) => {
    const { player, calls } = selectablePlayer(test);
    const before = player.chartSession;
    const change = Promise.all([player.select("hard"), player.select("easy")]);
    await new Promise(setImmediate);
    assert.equal(calls.length, 0);
    await change;
    assert.equal(player.chartSession, before);
    assert.equal(player.openingChart, false);
});

async function selectWithLateDuration(test) {
    const { player, calls } = selectablePlayer(test);
    const control = player.control.bind(player);
    test.mock.method(player, "control", (command, a) => {
        if (command === "audio") return control(command, a);
    });
    const first = player.select("normal");
    await new Promise(setImmediate);
    calls.shift().resolve({ info: { id: "normal", sounds: [] }, media: {} });
    await first;
    const duration = player.mixer.load.mock.calls[0].arguments[2];
    const change = player.select("hard");
    await new Promise(setImmediate);
    const selection = calls.shift();
    assert.equal(selection.id, "hard");
    duration(20);
    return { player, calls, change, selection, duration };
}

test("a difficulty change keeps extended measure marks when shared music metadata arrives late", async (test) => {
    const { player, calls, change, selection } = await selectWithLateDuration(test);
    assert.equal(calls.length, 0);
    // A retained decoder reports during load. Only the first command extending this chart gets a grid.
    player.mixer.load.mock.mockImplementation((_info, _media, duration) => duration(20));
    selection.resolve({ info: { id: "hard", sounds: [], bars: [0, 2], end: 3 }, media: {} });
    await change;
    assert.deepEqual(calls.map(({ command, a }) => [command, a]), [["audio", 20]]);
    const grid = { bars: [0, 2, 4, 6, 8, 10, 12, 14, 16, 18], tempo: [[0, 120]] };
    calls[0].resolve({ ...frame, playing: false, end: 20, grid });
    await new Promise(setImmediate);
    assert.deepEqual(player.timeline.info.bars, grid.bars);
});

test("a rejected difficulty applies the latest pending music duration to the original chart", async (test) => {
    const { player, calls, change, selection, duration } = await selectWithLateDuration(test);
    duration(23);
    selection.reject(Error("missing chart"));
    await assert.rejects(change, /missing chart/);
    assert.equal(player.info.id, "normal");
    assert.deepEqual(calls.map(({ command, a }) => [command, a]), [["audio", 23]]);
    calls[0].resolve({ ...frame, playing: false, end: 23 });
    await new Promise(setImmediate);
    assert.equal(player.state.end, 23);
});

test("a failed final choice keeps the last accepted chart and releases a waiting file", async (test) => {
    const { player, calls } = selectablePlayer(test);
    test.mock.method(player, "control", () => {});
    const ready = Promise.withResolvers();
    const opened = [];
    player.onopen = () => {
        opened.push(player.info.id);
        return ready.promise;
    };
    const first = player.select("normal");
    await new Promise(setImmediate);
    calls.shift().resolve({ info: { id: "normal" }, media: {} });
    await new Promise(setImmediate);
    assert.deepEqual(opened, ["normal"]);
    const last = player.select("hard");
    const choices = Promise.all([first, last]);
    const file = player.open({ files: [] });
    assert.equal(calls.length, 0);
    ready.resolve();
    await new Promise(setImmediate);
    assert.deepEqual(calls.map((call) => call.id), ["hard"]);
    calls.shift().reject(Error("hard unavailable"));
    await assert.rejects(choices, /hard unavailable/);
    await new Promise(setImmediate);
    assert.equal(player.info.id, "normal");
    assert.equal(elements.chart.value, "normal");
    assert.equal(calls.length, 1);
    calls.shift().resolve({ info: { id: "next" }, media: {} });
    await file;
    assert.deepEqual(opened, ["normal", "next"]);
    assert.equal(player.info.id, "next");
    assert.equal(player.openingChart, false);
});

test("a pending chart cannot receive old play or seek commands", async (test) => {
    const { player, calls } = selectablePlayer(test);
    const pending = player.select("hard");
    await new Promise(setImmediate);
    const play = player.toggle();
    const seek = player.control("seek", 8);
    const step = player.control("seconds", 1);
    assert.deepEqual(calls.map((call) => call.command ?? call.id), ["hard"]);
    calls.shift().reject(Error("hard unavailable"));
    await assert.rejects(pending, /hard unavailable/);
    await Promise.all([play, seek, step]);
    assert.equal(player.openingChart, false);
    assert.equal(player.info.id, "easy");
    const retry = player.toggle();
    assert.equal(calls[0].command, "play");
    calls[0].resolve(frame);
    await retry;
});

test("a failed seek cannot change where the next loop begins", async (test) => {
    const { player, calls } = timedPlayer(test);
    player.state = { ...frame, playing: false, at: 1 };
    const seek = player.control("seek", 5);
    calls[0].reject(Error("seek failed"));
    await assert.rejects(seek, /seek failed/);
    await player.toggleLoop();
    assert.equal(player.timeline.pending, 1);
});

test("a failed loop can be retried without marking A again", async (test) => {
    const { player, calls } = timedPlayer(test);
    player.state = { ...frame, at: 2, playing: false };
    await player.toggleLoop();
    player.state.at = 5;
    const mark = player.toggleLoop();
    calls[0].reject(Error("rejected interval"));
    await assert.rejects(mark, /rejected interval/);
    assert.equal(player.timeline.pending, 2);
    const retry = player.toggleLoop();
    assert.equal(calls[1].command, "beginLoop");
    calls[1].resolve({ ...frame, playing: false, loop: [2, 5], position: 2, visual: 2 });
    await retry;
    assert.equal(player.timeline.pending, undefined);
    assert.deepEqual(player.timeline.render.mock.calls.map((call) => call.arguments[0].at), [2]);
});

test("rapid loop presses can clear an unacknowledged loop without losing the next A", async (test) => {
    const { player, calls } = timedPlayer(test);
    player.state = { ...frame, at: 1, playing: false };
    await player.toggleLoop();
    player.state.at = 2;
    const mark = player.toggleLoop();
    const clear = player.toggleLoop();
    player.state.at = 3;
    await player.toggleLoop();
    assert.deepEqual(calls.map((call) => call.command), ["beginLoop", "clearLoop"]);
    const paused = { ...frame, playing: false, position: 1, visual: 1 };
    calls[0].resolve({ ...paused, loop: [1, 2] });
    calls[1].resolve(paused);
    await Promise.all([mark, clear]);
    assert.equal(player.timeline.pending, 3);
    assert.equal(elements.notice.textContent, "A set. Press again to set B.");
    player.state.at = 3.0005;
    await player.toggleLoop();
    assert.equal(elements.notice.textContent, "A cleared");
    assert.equal(player.timeline.pending, undefined);
    assert.equal(calls.length, 2);
});

test("a burst of seeks and steps positions both decoders once and preserves individual replies", async (test) => {
    const { player, calls } = timedPlayer(test);
    movie.src = "clip";
    movie.duration = 9;
    const sync = test.mock.method(player.mixer, "sync");
    const paused = player.state = { ...frame, playing: false, position: 1, at: 1, visual: 1 };
    const first = player.control("seek", 5);
    const mark = player.bookmarkPosition();
    const next = player.control("measures", -1);
    const last = player.control("seek", 7);
    assert.deepEqual(calls.map(({ command }) => command), ["seek", "measures", "seek"]);
    for (const [index, position] of [5, 3, 7].entries()) {
        calls[index].resolve({ ...paused, position, visual: position });
    }
    assert.deepEqual((await Promise.all([first, next, last])).map((state) => state.position), [5, 3, 7]);
    assert.equal(await mark, 5);
    assert.equal(sync.mock.callCount(), 1);
    assert.equal(music.currentTime, 7);
    assert.equal(movie.currentTime, 7);
    assert.equal(player.state.at, 7);
    assert.equal(player.timeline.render.mock.callCount(), 1);
});

test("overridden seeks cannot queue hits or start loop timers while the latest seek is pending", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    tones.length = 0;
    player.info.sounds = [[2.03], [2.08], [6.02]];
    const play = player.toggle();
    const active = { ...frame, rate: 1, at: 1, position: 1 };
    calls[0].resolve(active);
    await play;
    const jump = player.control("seek", 2);
    const last = player.control("seek", 6);
    calls[1].resolve({ ...active, at: 2, position: 2, loop: [2, 2.1] });
    await jump;
    tick(200);
    assert.equal(tones.length, 0);
    assert.equal(calls.length, 3);
    calls[2].resolve({ ...active, at: 6, position: 6 });
    await last;
    assert.equal(player.state.at, 6);
    assert.equal(music.currentTime, 6);
});

test("a rejected final seek restores the last successful move including intervening settings", async (test) => {
    const { player, calls } = timedPlayer(test);
    const paused = player.state = { ...frame, playing: false, position: 1, at: 1, visual: 1 };
    const sync = test.mock.method(player.mixer, "sync");
    const first = player.control("beats", 1);
    const effects = player.control("effects", 0);
    const last = player.control("seek", 8);
    const moved = { ...paused, position: 1.5, visual: 1.5 };
    calls[0].resolve(moved);
    calls[1].resolve({ ...moved, effects: false });
    await Promise.all([first, effects]);
    assert.equal(sync.mock.callCount(), 0);
    calls[2].reject(Error("seek failed"));
    await assert.rejects(last, /seek failed/);
    assert.equal(sync.mock.callCount(), 1);
    assert.equal(sync.mock.calls[0].arguments[1], true);
    assert.equal(player.state.at, 1.5);
    assert.equal(player.state.effects, false);
    assert.equal(music.currentTime, 1.5);
    assert.equal(player.timeline.render.mock.calls[0].arguments[0].at, 1.5);
});

test("a late reply cannot rewind a completed seek or rearm an obsolete loop", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    const first = player.control("seek", 1);
    const last = player.control("seek", 4);
    calls[1].resolve({ ...frame, position: 4, visual: 4 });
    await last;
    calls[0].resolve({ ...frame, position: 1, visual: 1, loop: [1, 1.25] });
    await first;
    tick(180);
    assert.equal(player.state.at, 4);
    assert.equal(music.currentTime, 4);
    assert.equal(calls.length, 2);
});

test("an old audio startup cannot request a clock sample in the middle of a seek", async (test) => {
    const { player, calls } = timedPlayer(test, false);
    const play = player.toggle();
    calls[0].resolve(frame);
    await play;
    const next = player.control("seek", 3);
    player.mixer.onReady();
    assert.deepEqual(calls.map((call) => call.command), ["play", "seek"]);
    calls[1].resolve({ ...frame, position: 3, visual: 3 });
    await next;
    assert.equal(music.currentTime, 3);
});

test("a later settings reply with a new position supersedes even an unacknowledged seek", async (test) => {
    const { player, calls } = timedPlayer(test);
    const paused = player.state = { ...frame, playing: false, position: 1, at: 1 };
    const first = player.control("seek", 2);
    const next = player.control("seek", 3);
    const settings = player.control("scroll", 1.2);
    calls[0].resolve({ ...paused, position: 2 });
    await first;
    calls[2].resolve({ ...paused, position: 3, scroll: 1.2 });
    await settings;
    calls[1].reject(Error("late failure"));
    await assert.rejects(next, /late failure/);
    assert.equal(player.state.at, 3);
    assert.equal(music.currentTime, 3);
    assert.equal(player.timeline.render.mock.calls[0].arguments[0].at, 3);
});

test("the controller samples video before waiting for the matching worker reply", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    movie.src = "clip";
    movie.duration = 9;
    const play = player.toggle();
    const first = { ...frame, rate: 1, position: 1, visual: 1 };
    calls[0].resolve(first);
    await play;
    tick(500);
    movie.currentTime = 1.5;
    const update = player.control("effects", 1);
    tick(650);
    movie.currentTime = 1.65;
    calls[1].resolve({ ...first, position: 1.5, visual: 1.5 });
    await update;
    assert.equal(movie.currentTime, 1.65);
    assert.equal(movie.playbackRate, 1);
    assert.equal(player.state.visual, 1.5);
});

function windowedVideo(test) {
    const { player, calls, tick } = timedPlayer(test);
    movie.src = "clip";
    movie.duration = 9;
    const loop = { ...frame, loop: [0.5, 2], visualEnd: 2 - Number.EPSILON, rate: 1.5 };
    const play = async (position, visual, visualWait = 0) => {
        const command = player.toggle();
        calls.at(-1).resolve({ ...loop, position, visual, visualWait });
        await command;
    };
    return { player, calls, tick, play, loop };
}

test("delayed video holds A then resumes without a draw or a change to music", async (test) => {
    const { calls, tick, play } = windowedVideo(test);
    await play(0.5, 0.5, 0.6);
    assert.equal(movie.paused, true);
    assert.equal(movie.currentTime, 0.5);
    assert.equal(movie.hidden, false);
    assert.equal(music.paused, false);
    tick(400, 398);
    assert.equal(movie.paused, true);
    tick(420);
    assert.equal(movie.paused, false);
    // A late timer must not force a second seek away from the ready frame.
    assert.equal(movie.currentTime, 0.5);
    assert.equal(music.paused, false);
    assert.equal(calls.length, 1);
});

test("a short speed correction cannot keep accelerating video until the next draw", async (test) => {
    const { player, calls, tick, play, loop } = windowedVideo(test);
    await play(0.5, 0.5);
    tick(200);
    movie.currentTime = 0.7;
    player.mixer.sync({ ...loop, position: 0.8, visual: 0.8 });
    assert.ok(movie.playbackRate > loop.rate);
    movie.currentTime = 0.965;
    tick(310);
    assert.equal(movie.playbackRate, loop.rate);
    assert.equal(movie.currentTime, 0.965);
    assert.equal(movie.paused, false);
    assert.equal(music.paused, false);
    assert.equal(calls.length, 1);
});

test("an early video stops inside B while music and the loop timer continue", async (test) => {
    const { calls, tick, play } = windowedVideo(test);
    await play(0.5, 1.1);
    assert.equal(movie.paused, false);
    tick(570);
    assert.equal(movie.paused, false);
    movie.currentTime = 2;
    tick(620);
    assert.equal(movie.paused, true);
    assert.ok(movie.currentTime < 2 && movie.currentTime > 1.99);
    assert.equal(movie.hidden, false);
    assert.equal(music.paused, false);
    assert.equal(calls.length, 1);
    tick(1000);
    assert.equal(calls[1].command, "state");
    assert.equal(music.paused, true);
});

test("entering A from an earlier seek rechecks the lower bound without interrupting music", async (test) => {
    const { calls, tick, play, loop } = windowedVideo(test);
    await play(0.2, 0.05);
    movie.currentTime = 0.35;
    tick(201);
    assert.equal(calls[1]?.command, "state");
    assert.equal(music.paused, false);
    calls[1].resolve({ ...loop, position: 0.5015, visual: 0.5, visualWait: 0.1485 });
    await new Promise(setImmediate);
    assert.equal(movie.paused, true);
    assert.equal(movie.currentTime, 0.5);
    tick(305);
    assert.equal(movie.paused, false);
    tick(1202);
    assert.equal(calls[2].command, "state");
    assert.equal(music.paused, true);
});

test("seeking past a loop and pausing cancel both kinds of video deadline", async (test) => {
    const { player, calls, tick, play, loop } = windowedVideo(test);
    await play(0.5, 1.1);
    const seek = player.control("seek", 2.1);
    calls.at(-1).resolve({ ...loop, position: 2.1, visual: 2.7, visualEnd: 9 });
    await seek;
    tick(650);
    assert.equal(movie.paused, false);
    assert.equal(movie.currentTime, 2.7);
    const back = player.control("seek", 0.5);
    calls.at(-1).resolve({ ...loop, position: 0.5, visual: 0.5, visualWait: 0.6 });
    await back;
    assert.equal(movie.paused, true);
    const pause = player.suspend();
    tick(1200);
    assert.equal(movie.paused, true);
    calls.at(-1).resolve({ ...loop, playing: false, position: 0.5, visual: 0.5 });
    await pause;
    tick(2000);
    assert.equal(calls.length, 4);
});

test("a slow start holds the clock, video and cues until the music actually moves", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    player.info.sounds = [[5.25, 1, false], [5.35, 1, false]];
    tones.length = 0;
    movie.src = "video";
    movie.duration = 9;
    tick(4000);
    const loop = { ...frame, loop: [5, 6.25] };
    const play = player.toggle();
    tick(4060);
    calls[0].resolve(loop);
    await play;
    assert.equal(music.paused, false);
    assert.equal(movie.paused, true);
    assert.equal(movie.currentTime, loop.visual);
    tick(4900);
    assert.equal(calls.length, 1);
    assert.equal(player.mixer.time, 4);
    assert.equal(tones.length, 0);
    music.currentTime = 5.29;
    tick(4930);
    assert.equal(calls[1].command, "state");
    assert.ok(Math.abs(calls[1].now - 4.02) < 0.00001);
    calls[1].resolve({ ...loop, position: 5.29, visual: 5.54 });
    await new Promise(setImmediate);
    assert.equal(player.state.visual, 5.54);
    // The video was already positioned. Starting music must not trigger another seek for 20 ms.
    assert.equal(movie.currentTime, loop.visual);
    assert.ok(movie.playbackRate >= loop.rate);
    assert.equal(movie.paused, false);
    assert.equal(tones.length, 2);
    tick(5390);
    assert.equal(calls.length, 2);
    tick(5420);
    assert.equal(calls[2].command, "state");
    assert.equal(music.paused, true);
});

test("a brief first advance cannot skip most of a short loop before music actually resumes", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const loop = { ...frame, position: 1, at: 1, rate: 1.5, loop: [1, 1.15] };
    player.info.sounds = [[1]];
    tones.length = 0;
    const play = player.toggle();
    calls[0].resolve(loop);
    await play;
    // Chromium can play a small block, then hold that reading for several polls.
    music.currentTime = 1.009;
    tick(20);
    assert.ok(Math.abs(calls[1].now - 0.006) < 1e-6);
    calls[1].resolve({ ...loop, position: music.currentTime });
    await new Promise(setImmediate);
    assert.equal(tones.length, 1);
    music.currentTime = 1.045;
    for (const wall of [45, 65, 85, 105, 125]) tick(wall);
    assert.equal(calls.length, 2);
    assert.equal(music.paused, false);
    assert.ok(player.mixer.time >= 0.03 && player.mixer.time < 0.039);
    music.currentTime = 1.12;
    tick(175);
    assert.equal(calls.length, 2);
    music.currentTime = 1.151;
    tick(196);
    assert.equal(calls[2].command, "state");
    assert.equal(music.paused, true);
    assert.equal(tones.length, 1);
});

test("pausing a pending audio start keeps the original position and cancels the wait", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const play = player.toggle();
    calls[0].resolve(frame);
    await play;
    tick(560);
    const pause = player.suspend();
    assert.equal(calls[1].command, "pause");
    assert.equal(calls[1].now, 0);
    calls[1].resolve({ ...frame, playing: false });
    await pause;
    music.currentTime = 5.5;
    tick(10000);
    assert.equal(calls.length, 2);
    assert.equal(player.state.position, 5.25);
    assert.equal(music.paused, true);
});

test("a stalled start disables the music once and cannot keep the preview frozen", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const play = player.toggle();
    calls[0].resolve(frame);
    await play;
    tick(3200);
    assert.equal(calls[1].command, "state");
    assert.equal(music.paused, true);
    assert.match(elements.notice.textContent, /chart preview/i);
    calls[1].resolve(frame);
    await new Promise(setImmediate);
    tick(4400);
    assert.equal(calls.length, 2);
    assert.ok(player.mixer.time >= 1);
    assert.equal(player.state.playing, true);
});

test("a slow control reply does not exhaust the music startup timeout before play is requested", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const play = player.toggle();
    tick(4000);
    calls[0].resolve(frame);
    await play;
    tick(4400);
    assert.equal(calls.length, 1);
    assert.equal(music.paused, false);
    assert.equal(player.mixer.time, 0);
    music.currentTime = 5.45;
    tick(4500);
    assert.ok(Math.abs(calls[1].now - 0.1) < 0.00001);
    calls[1].resolve({ ...frame, position: 5.45 });
    await new Promise(setImmediate);
    assert.equal(player.mixer.starting, false);
});

test("a late clock reading after music starts cannot replace a newer seek", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const play = player.toggle();
    calls[0].resolve(frame);
    await play;
    tick(600);
    music.currentTime = 5.31;
    tick(640);
    assert.equal(calls[1].command, "state");
    const seek = player.control("seek", 8);
    calls[2].resolve({ ...frame, position: 8, visual: 8.25 });
    await seek;
    calls[1].resolve({ ...frame, position: 5.31, visual: 5.56 });
    await new Promise(setImmediate);
    assert.equal(music.currentTime, 8);
    assert.equal(player.state.position, 8);
    assert.equal(player.mixer.starting, true);
});

test("seeking during startup ignores old and unready readings, then follows the new rate", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const play = player.toggle();
    calls[0].resolve(frame);
    await play;
    tick(350);
    const seek = player.control("seek", 2);
    calls[1].resolve({ ...frame, position: 2, visual: 2.25 });
    await seek;
    music.currentTime = frame.position;
    tick(580);
    assert.equal(calls.length, 2);
    music.seeking = true;
    test.after(() => { delete music.seeking; });
    music.currentTime = 2.03;
    tick(700);
    assert.equal(calls.length, 2);
    const rate = player.control("rate", 0.5);
    music.currentTime = 2;
    calls[2].resolve({ ...frame, position: 2, rate: 0.5, visual: 2.0625 });
    await rate;
    music.seeking = false;
    music.currentTime = 2.02;
    tick(740);
    assert.equal(calls[3].command, "state");
    assert.ok(Math.abs(calls[3].now - 0.04) < 0.00001);
});

test("a pending external pause wins even while waiting for the first sample", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const play = player.toggle();
    calls[0].resolve(frame);
    await play;
    music.pause();
    tick(350);
    assert.equal(calls[1].command, "pause");
    assert.equal(calls[1].now, 0);
    calls[1].resolve({ ...frame, playing: false });
    await new Promise(setImmediate);
    tick(3600);
    assert.equal(calls.length, 2);
    assert.equal(player.mixer.starting, false);
    assert.equal(music.paused, true);
    assert.match(elements.notice.textContent, /interrupted/i);
});

test("turning music off during startup releases the preview and ignores the idle output", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const play = player.toggle();
    calls[0].resolve(frame);
    await play;
    tick(300);
    music.volume = 0;
    tick(350);
    assert.equal(calls[1].command, "state");
    assert.equal(calls[1].now, 0);
    calls[1].resolve(frame);
    await new Promise(setImmediate);
    tick(400);
    assert.ok(player.mixer.time > 0);
    assert.equal(player.mixer.starting, false);
    assert.equal(player.mixer.audible(), undefined);
    music.volume = 0.3;
    music.currentTime = 5.35;
    assert.equal(player.mixer.audible(), 5.35);
});

test("hit sounds continue between draws at the selected speed and stop before B", async (test) => {
    const { player, tick, calls } = timedPlayer(test);
    tones.length = 0;
    player.info.sounds = [[1], [1.25], [1.5], [1.5], [1.75], [2]];
    const loop = { ...frame, position: 1, at: 1, rate: 2, loop: [1, 2] };
    const play = player.toggle();
    calls[0].resolve(loop);
    await play;
    assert.equal(tones.length, 1);
    assert.equal(tones[0].when, 2);
    tick(90);
    assert.equal(tones.length, 2);
    assert.ok(Math.abs(tones[1].when - 2.035) < 1e-6);
    tick(202);
    assert.equal(tones.length, 3);
    tick(350);
    assert.equal(tones.length, 4);
    tick(480);
    assert.equal(tones.length, 4);
    assert.equal(calls.length, 1);
    tick(502);
    assert.equal(calls[1].command, "state");
    calls[1].resolve({ ...loop, position: 1.004, laps: 1 });
    await new Promise(setImmediate);
    assert.equal(tones.length, 5);
    assert.equal(tones[4].when, 2);
    const pause = player.suspend();
    tick(620);
    assert.equal(tones.length, 5);
    calls.at(-1).resolve({ ...loop, playing: false });
    await pause;
});

test("a timer rechecks nearby music progress and ignores a stale cursor", async (test) => {
    const { player, tick, calls } = timedPlayer(test);
    tones.length = 0;
    player.info.sounds = [[1.5], [2]];
    const play = player.toggle();
    calls[0].resolve({ ...frame, position: 1, at: 1, rate: 1 });
    await play;
    music.muted = false;
    music.currentTime = 1.38;
    tick(450);
    assert.equal(tones.length, 0);
    music.currentTime = 1.445;
    tick(518);
    assert.ok(Math.abs(tones[0].when - 2.055) < 1e-6);
    music.currentTime = 0;
    tick(980);
    assert.ok(Math.abs(tones[1].when - 2.02) < 1e-6);
});

test("a cue timer waits for delayed media inside the current lap and retires at the end", async (test) => {
    const { player, tick, calls } = timedPlayer(test);
    tones.length = 0;
    player.info.sounds = [[1.5], [2]];
    const play = player.toggle();
    calls[0].resolve({ ...frame, position: 1, at: 1, rate: 1, end: 2.5 });
    await play;
    music.muted = false;
    music.currentTime = 1.25;
    tick(450);
    assert.equal(tones.length, 0);
    music.currentTime = 1.44;
    tick(642);
    assert.ok(Math.abs(tones[0].when - 2.06) < 1e-6);
    tick(950);
    tick(1520);
    music.currentTime = 1.97;
    tick(1580);
    assert.equal(tones.length, 1);
});

test("a late hit timer skips missed tones and never queues a note twice", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    tones.length = 0;
    const state = { ...frame, position: 2, at: 2, rate: 1 };
    const sounds = player.info.sounds = [[2.12], [2.25], [2.33], [2.54], [3.5]];
    const play = player.toggle();
    calls[0].resolve(state);
    await play;
    assert.equal(tones.length, 0);
    tick(270);
    assert.equal(tones.length, 2);
    assert.deepEqual(tones.map(({ when }) => when), [2, 2.06]);
    player.mixer.cues({ ...state, at: 2.16 }, sounds, 0.11);
    tick(490);
    assert.equal(tones.length, 3);
    player.mixer.clear();
    tick(1800);
    assert.equal(tones.length, 3);
});

test("a seek replaces the next scheduled note even before its worker reply", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    tones.length = 0;
    player.info.sounds = [[2.03], [2.3], [4.1]];
    const state = { ...frame, position: 2, at: 2, rate: 1 };
    const play = player.toggle();
    calls[0].resolve(state);
    await play;
    assert.equal(tones.length, 1);
    tick(20);
    const seek = player.control("seek", 4);
    assert.equal(tones[0].source.stopAt, undefined);
    tick(260);
    assert.equal(tones.length, 1);
    calls[1].resolve({ ...state, position: 4 });
    await seek;
    assert.equal(tones.length, 1);
    tick(650);
    assert.equal(tones.length, 1);
});

test("late music timing survives a newer seek without rewinding the playhead", async (test) => {
    const { player, calls } = pendingPlayer(test);
    player.timeline.info = player.info;
    const paused = { ...frame, playing: false, end: 16 };
    const grid = { tempo: [[0, 120], [14, 150]], bars: [0, 2, 4, 6, 8, 10, 12, 14] };
    const audio = player.control("audio", 16);
    const seek = player.control("seek", 7);
    calls[1].resolve({ ...paused, position: 7 });
    await seek;
    calls[0].resolve({ ...paused, grid, position: 0 });
    await audio;
    assert.equal(player.state.position, 7);
    assert.equal(player.info.end, 16);
    assert.deepEqual(player.timeline.info.bars, grid.bars);
    assert.deepEqual(player.info.tempo, grid.tempo);
});

test("a delayed layout or duration cannot replace a newer music grid", async (test) => {
    const { player, calls } = pendingPlayer(test);
    test.mock.method(player, "details", () => {});
    player.timeline.info = player.info;
    const previous = { tempo: [[0, 120]], bars: [0, 2, 4] };
    const current = { tempo: [[0, 120], [6, 150]], bars: [0, 2, 4, 6] };
    const change = player.layout("lines");
    const first = player.control("audio", 6);
    const second = player.control("audio", 7);
    calls[2].resolve({ ...frame, playing: false, end: 7, grid: current });
    await second;
    calls[1].resolve({ ...frame, playing: false, end: 6, grid: previous });
    await first;
    calls[0].resolve({ info: { sounds: [[1.5]], end: 6, ...previous } });
    await change;
    assert.deepEqual(player.info.sounds, [[1.5]]);
    assert.equal(player.info.end, 7);
    assert.deepEqual(player.timeline.info.bars, current.bars);
    assert.deepEqual(player.info.tempo, current.tempo);
    assert.equal(player.state.grid, undefined);
});

test("switching fields supplies new hits without a drawing or a music restart", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    test.mock.method(player, "details", () => {});
    tones.length = 0;
    player.info.sounds = [[1.25]];
    const state = { ...frame, position: 1, rate: 1 };
    const play = player.toggle();
    calls[0].resolve(state);
    await play;
    tick(100);
    const change = player.layout("lines");
    calls[1].resolve({ info: { sounds: [[1.5]] } });
    await change;
    assert.equal(calls[2]?.command, "state");
    calls[2].resolve({ ...state, position: 1.1 });
    await new Promise(setImmediate);
    tick(210);
    assert.equal(tones.length, 0);
    tick(460);
    assert.ok(Math.abs(tones[0].when - 2.04) < 1e-6);
    assert.equal(music.currentTime, 1);
    assert.equal(music.paused, false);
});

test("a negative lead-in starts music at zero without a draw and queues zero only after output", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const head = { ...frame, position: -0.125, at: -0.125, visual: -0.1, rate: 1 };
    player.info.sounds = [[-0.08], [0], [0.12]];
    tones.length = 0;
    const play = player.toggle();
    calls[0].resolve(head);
    await play;
    assert.equal(tones.length, 1);
    assert.equal(music.paused, true);
    tick(124);
    assert.equal(tones.length, 1);
    tick(125);
    assert.equal(calls[1]?.command, "state");
    calls[1].resolve({ ...head, position: 0, visual: 0.025 });
    await new Promise(setImmediate);
    assert.equal(music.paused, false);
    assert.equal(player.mixer.starting, true);
    tick(700);
    assert.equal(tones.length, 1);
    music.currentTime = 0.01;
    tick(722);
    assert.equal(calls[2].command, "state");
    calls[2].resolve({ ...head, position: 0.01, visual: 0.035 });
    await new Promise(setImmediate);
    assert.equal(tones.length, 2);
    music.currentTime = 0.09;
    tick(800);
    assert.equal(tones.length, 3);
});

test("a loop confined to pre-roll starts a fresh cue queue without starting music", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const lead = { ...frame, position: -0.75, at: -0.75, rate: 1, visual: -0.75, loop: [-0.75, -0.25] };
    player.info.sounds = [[-0.75], [-0.26], [-0.25], [0]];
    tones.length = 0;
    const play = player.toggle();
    calls[0].resolve(lead);
    await play;
    tick(450);
    assert.equal(tones.length, 2);
    tick(502);
    assert.equal(calls[1].command, "state");
    calls[1].resolve({ ...lead, position: -0.748, laps: 1 });
    await new Promise(setImmediate);
    assert.equal(music.paused, true);
    assert.equal(tones.length, 3);
    const pause = player.suspend();
    calls[2].resolve({ ...lead, playing: false });
    await pause;
    tick(1250);
    assert.equal(calls.length, 3);
});

test("pre-roll does not schedule a hit across an impending music start", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    tones.length = 0;
    const sounds = player.info.sounds = [[-0.01, 1, false], [0, 1, false], [0.04, 2, false]];
    const lead = { ...frame, position: -0.02, at: -0.02, rate: 1 };
    const play = player.toggle();
    calls[0].resolve(lead);
    await play;
    player.mixer.cues(lead, sounds);
    assert.equal(tones.length, 1);
    // A frame can reach zero just before the independent deadline.
    tick(19);
    const start = { ...lead, position: 0, at: 0 };
    player.mixer.sync(start);
    player.mixer.cues(start, sounds);
    assert.equal(tones.length, 1);
    tick(200);
    assert.equal(calls.length, 1);
    music.currentTime = 0.01;
    tick(230);
    assert.equal(calls[1].command, "state");
    calls[1].resolve({ ...start, position: 0.01 });
    await new Promise(setImmediate);
    assert.equal(tones.length, 3);
});

test("natural completion of a very short last segment does not restart it", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const play = player.toggle();
    const tail = { ...frame, position: 9.99, rate: 1 };
    calls[0].resolve(tail);
    await play;
    music.currentTime = music.duration;
    music.ended = true;
    test.after(() => { delete music.ended; });
    music.pause();
    tick(90);
    assert.equal(calls[1].command, "state");
    assert.ok(Math.abs(calls[1].now - 0.01) < 0.00001);
    calls[1].resolve({ ...tail, position: 10, visual: 10 });
    await new Promise(setImmediate);
    assert.equal(music.paused, true);
    assert.equal(player.mixer.starting, false);
    assert.equal(player.state.playing, true);
});

test("discarding a preview cancels the startup timer as well as the play attempt", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const play = player.toggle();
    calls[0].resolve(frame);
    await play;
    assert.equal(player.mixer.starting, true);
    tick(300);
    player.mixer.clear();
    tick(4800);
    assert.equal(calls.length, 1);
    assert.equal(player.mixer.starting, false);
    assert.equal(music.paused, true);
});

test("an MP4 edit ends only the music without waiting for a frame or the worker", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    await player.mixer.load({ media: { music: "edit.m4a" }, musicEnd: 6.25 }, { music: new Uint8Array(7) });
    music.duration = 8;
    movie.src = "video";
    movie.duration = 9;
    tick(4000);
    const play = player.toggle();
    calls[0].resolve(frame);
    await play;
    tick(4499);
    assert.equal(music.paused, false);
    assert.equal(calls.length, 1);
    music.muted = false;
    music.currentTime = 6.21;
    tick(4501);
    assert.equal(music.paused, false);
    assert.equal(calls.length, 1);
    player.mixer.sync({ ...frame, position: 6.252, at: 6.21 });
    assert.equal(music.paused, false);
    // Even if the media clock stalls, only one short tail can be pending.
    tick(4523);
    assert.equal(calls[1].command, "state");
    assert.equal(music.paused, true);
    assert.equal(movie.paused, false);
    music.onpause();
    calls[1].resolve({ ...frame, position: 6.296, visual: 6.3 });
    await new Promise(setImmediate);
    assert.equal(player.state.playing, true);
    assert.equal(music.paused, true);
    assert.equal(movie.paused, false);
    music.muted = true;
    tick(5000);
    const seek = player.control("seek", 5);
    calls[2].resolve({ ...frame, position: 5, visual: 5 });
    await seek;
    assert.equal(music.paused, false);
    const pause = player.suspend();
    calls[3].resolve({ ...frame, position: 5, playing: false });
    await pause;
    tick(6000);
    assert.equal(calls.length, 4);
});

test("a loop wakes its media without waiting for another frame and never reverses a pause", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    player.info.sounds = [[5, 1, false], [6.25, 1, false]];
    player.chartOffsetMs = 45;
    tones.length = 0;
    movie.src = "video";
    movie.duration = 9;
    tick(4000);
    const loop = { ...frame, loop: [5, 6.25] };
    const play = player.toggle();
    calls[0].resolve(loop);
    await play;
    assert.equal(music.currentTime, 5.25);
    tick(4490);
    assert.equal(calls.length, 1);
    tick(4501);
    assert.equal(calls[1].command, "state");
    assert.equal(calls[1].now, 4.501);
    assert.equal(calls[1].offset, 0.045);
    assert.equal(music.paused && movie.paused, true);
    calls[1].resolve({ ...loop, position: 5.002, visual: 5.092, laps: 1 });
    await new Promise(setImmediate);
    assert.equal(music.currentTime, 5.002);
    assert.equal(movie.currentTime, 5.092);
    assert.equal(music.paused, false);
    assert.equal(movie.paused, false);
    assert.equal(tones.length, 1);

    tick(5126);
    assert.equal(calls[2].command, "state");
    const pause = player.suspend();
    assert.equal(calls[3].command, "pause");
    calls[3].resolve({ ...loop, position: 5.003, playing: false });
    await pause;
    calls[2].resolve({ ...loop, position: 5.002, laps: 2 });
    await new Promise(setImmediate);
    tick(7000);
    assert.equal(music.paused, true);
    assert.equal(movie.paused, true);
    assert.equal(tones[0].source.stopAt, undefined);
    assert.equal(player.state.playing, false);
    assert.equal(calls.length, 4);
});

for (const inFlight of [false, true]) {
    const phase = inFlight ? "reply" : "request";
    test(`a late frame ${phase} pauses the expired loop before the queued timer`, async (test) => {
        const { createPainter, invalidate } = Player.prototype;
        const { player, calls, tick } = timedPlayer(test);
        const frames = [];
        const painted = test.mock.fn();
        globalThis.requestAnimationFrame = (fn) => frames.push(fn);
        globalThis.devicePixelRatio = 1;
        document.createElement = () => ({
            addEventListener() {},
            getContext() { return { canvas: this, resetTransform() {}, clearRect: painted }; },
        });
        elements.graphics = { clientWidth: 320, clientHeight: 240, replaceChildren() {} };
        elements.frameAudio = {};
        elements.performance = {};
        test.after(() => {
            delete globalThis.requestAnimationFrame;
            delete globalThis.devicePixelRatio;
            delete document.createElement;
            for (const id of ["graphics", "frameAudio", "performance"]) delete elements[id];
        });
        player.prefs = { ...prefs, compatibility: true };
        createPainter.call(player);
        tick(4000);
        const loop = { ...frame, loop: [5, 6.25] };
        const play = player.toggle();
        calls[0].resolve(loop);
        await play;
        // At 2x speed the deadline is 4500 ms. Deliver the animation callback
        // or its result first while withholding the due timer.
        tick(4400, inFlight ? 4490 : 4501);
        invalidate.call(player);
        const drawing = frames.shift()(performance.now());
        if (inFlight) {
            assert.equal(calls.length, 2);
            assert.equal(music.paused, false);
            tick(4400, 4501);
            calls[1].resolve({ data: new Float32Array(), size: [320, 240], hud: { ...loop, position: 6.23 } });
            await drawing;
        }
        const count = inFlight ? 3 : 2;
        assert.equal(calls.length, count);
        const wake = calls.at(-1);
        assert.equal(wake.command, "state");
        assert.equal(wake.now, 4.501);
        assert.equal(music.paused, true);
        assert.equal(painted.mock.callCount(), 0);
        tick(4501);
        assert.equal(calls.length, count);
        wake.resolve({ ...loop, position: 5.002, laps: 1 });
        await new Promise(setImmediate);
        assert.equal(music.paused, false);
        assert.equal(music.currentTime, 5.002);
    });
}

test("a rejected cursor at B cannot seek back into a lap that expired during drawing", async (test) => {
    const { player, calls, tick } = timedPlayer(test, false);
    const loop = { ...frame, loop: [5, 6.25] };
    const play = player.toggle();
    calls[0].resolve(loop);
    await play;
    music.currentTime = 5.37;
    tick(60);
    calls[1].resolve({ ...loop, position: 5.37 });
    await new Promise(setImmediate);

    // The music is just over B. The transport is still 3 ms short of the wrap.
    tick(497);
    music.currentTime = 6.2505;
    const sample = player.mixer.sampleFrame();
    assert.ok(Math.abs(sample.now - 0.497) < 1e-6);
    // The worker reply beats the queued boundary timer, but both are late.
    tick(497, 506);
    music.currentTime = 6.26;
    assert.equal(calls.length, 2);
    player.mixer.syncFrame({ ...loop, position: 6.244, at: 6.244, resync: true }, sample);
    assert.equal(music.currentTime, 6.26);
    assert.equal(music.paused, true);
    assert.equal(player.mixer.starting, false);
    assert.equal(calls[2].command, "state");
    assert.ok(Math.abs(calls[2].now - 0.506) < 1e-6);
    tick(515);
    assert.equal(calls.length, 3);
    calls[2].resolve({ ...loop, position: 5.012, laps: 1 });
    await new Promise(setImmediate);
    assert.equal(music.currentTime, 5.012);
    assert.equal(music.paused, false);
    assert.equal(player.state.laps, 1);
});

test("a seek overtaking an overdue worker wake cannot rewind the new position", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    const loop = { ...frame, loop: [5, 6.25], position: 5.25 };
    const play = player.toggle();
    calls[0].resolve(loop);
    await play;
    tick(500, 490);
    assert.equal(calls.length, 1);
    assert.equal(music.paused, false);
    tick(2000);
    assert.equal(calls[1].now, 2);
    assert.equal(music.paused, true);
    const seek = player.control("seek", 8);
    calls[2].resolve({ ...loop, position: 8 });
    await seek;
    calls[1].resolve({ ...loop, position: 5.5, laps: 3 });
    await new Promise(setImmediate);
    tick(3000);
    assert.equal(music.paused, false);
    assert.equal(music.currentTime, 8);
    assert.equal(player.state.position, 8);
    assert.equal(calls.length, 3);
});

test("an external pause before B wins even if its DOM event has not fired", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    const loop = { ...frame, loop: [5, 6.25] };
    const play = player.toggle();
    calls[0].resolve(loop);
    await play;
    music.pause();
    tick(500);
    assert.equal(calls[1].command, "pause");
    calls[1].resolve({ ...loop, playing: false });
    await new Promise(setImmediate);
    tick(1250);
    assert.equal(player.state.playing, false);
    assert.equal(music.paused, true);
    assert.equal(calls.length, 2);
    assert.match(elements.notice.textContent, /interrupted/i);
});

test("a paused seek or jumping past B cancels the old wake-up", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    const loop = { ...frame, loop: [5, 6.25] };
    const play = player.toggle();
    calls[0].resolve(loop);
    await play;
    tick(100);
    const jump = player.control("seek", 7);
    calls[1].resolve({ ...loop, position: 7 });
    await jump;
    tick(1000);
    assert.equal(music.currentTime, 7);
    assert.equal(calls.length, 2);
    const pause = player.suspend();
    calls[2].resolve({ ...loop, playing: false });
    await pause;
    tick(2000);
    assert.equal(music.paused, true);
    assert.equal(calls.length, 3);
});

test("changing speed replaces the old deadline and clearing the loop lets playback continue", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    const loop = { ...frame, loop: [5, 6.25] };
    const play = player.toggle();
    calls[0].resolve(loop);
    await play;
    tick(250);
    const speed = player.control("rate", 0.5);
    const slow = { ...loop, rate: 0.5, position: 5.75 };
    // Account for time spent waiting on the worker, not just time since the reply.
    tick(450);
    calls[1].resolve(slow);
    await speed;
    tick(1200);
    assert.equal(calls.length, 2);
    tick(1251);
    assert.equal(calls[2].command, "state");
    calls[2].resolve({ ...slow, laps: 1, position: 5.0005 });
    await new Promise(setImmediate);
    const clear = player.control("clearLoop");
    calls[3].resolve({ ...slow, loop: null });
    await clear;
    tick(5000);
    assert.equal(music.paused, false);
    assert.equal(music.playbackRate, 0.5);
    assert.equal(calls.length, 4);
});

test("an unavailable worker at B leaves both the preview and audio paused", async (test) => {
    const { player, calls, tick } = timedPlayer(test);
    const play = player.toggle();
    calls[0].resolve({ ...frame, loop: [5, 8], end: 6.25 });
    await play;
    tick(500);
    calls[1].reject(Error("Worker failure"));
    await new Promise(setImmediate);
    tick(4000);
    assert.equal(player.state.playing, false);
    assert.equal(music.paused, true);
    assert.match(elements.notice.textContent, /Worker failure/);
    assert.equal(calls.length, 2);
});

test("suspending releases pitch resources even before a pause is confirmed", async (test) => {
    const { player, calls } = pendingPlayer(test);
    const release = test.mock.method(player.mixer, "releasePitchWorker");
    await player.suspend();
    assert.equal(release.mock.callCount(), 1);
    assert.equal(calls.length, 0);
    const play = player.toggle();
    calls[0].resolve(frame);
    await play;
    const hidden = player.suspend();
    assert.equal(release.mock.callCount(), 2);
    assert.equal(calls[1].command, "pause");
    calls[1].resolve({ ...frame, playing: false });
    await hidden;
    assert.equal(music.paused, true);
});

test("a pause supersedes even an in-flight play, and no late reply restarts music", async (test) => {
    const { player, calls } = pendingPlayer(test);
    const play = player.toggle();
    const pause = player.toggle();
    assert.deepEqual(calls.map((call) => call.command), ["play", "pause"]);
    calls[0].resolve(frame);
    await play;
    assert.equal(music.paused, true);
    calls[1].resolve({ ...frame, playing: false });
    await pause;
    assert.equal(player.state.playing, false);
    const retry = player.toggle();
    const hidden = player.suspend();
    await player.suspend();
    assert.deepEqual(calls.slice(2).map((call) => call.command), ["play", "pause"]);
    calls[3].resolve({ ...frame, playing: false });
    await hidden;
    calls[2].resolve(frame);
    await retry;
    assert.equal(music.paused, true);
    const manual = player.toggle();
    calls[4].resolve(frame);
    await manual;
    assert.equal(music.paused, false);
    player.mixer.clear();
});

test("only accepted moves interrupt sync readings, even a seek to the same time", async (test) => {
    const { player, calls } = timedPlayer(test);
    player.state = { ...frame, playing: true, at: 1 };
    const series = player.syncReadings;
    const observe = (at) => series.observe(at, { rate: 1 }, 0, { leadMs: at });
    observe(50);
    const failed = player.control("seek", 2);
    calls.shift().reject(Error("seek failed"));
    await assert.rejects(failed);
    observe(100);
    const poll = player.control("state");
    calls.shift().resolve(player.state);
    await poll;
    observe(150);
    assert.deepEqual([...series.snapshot().samples], [50, 50, 100, 100, 150, 150]);
    const seek = player.control("seek", 1);
    calls.shift().resolve(player.state);
    await seek;
    observe(200);
    assert.deepEqual([...series.snapshot().samples], [200, 200]);
    player.mixer.dispatchEvent(new Event("sinkchange"));
    observe(250);
    assert.deepEqual([...series.snapshot().samples], [250, 250]);
});

test("a HUD part a line carries keeps the place the HUD layout gave it, during and after the carry", async () => {
    const { carriedStyle, releasedStyle } = await import("../web/player.mjs");
    const part = { offset: [10, -4], angle: 30, scale: [2, 1], opacity: 0.5, color: [255, 255, 255] };
    const carried = carriedStyle(part, "100% 0", "", 1, 2);
    // The layout editor moves the score with `translate`; the carry moves it from there, as on the desktop.
    assert.ok(!("translate" in carried));
    assert.equal(carried.transform, "translate(20px, -8px) rotate(30deg) scale(2, 1)");
    assert.equal(carried.transformOrigin, "100% 0");
    assert.equal(carried.opacity, "0.5");
    assert.ok(!("translate" in releasedStyle));
});

test("pointer pause waits in wall time, cancels on seek and never delays keyboard pause", async test => {
    const { player, calls, tick } = timedPlayer(test);
    player.prefs = { ...prefs, doublePause: true };
    elements.play = { dataset: {} };
    test.after(() => { delete elements.play; });
    const active = { ...frame, playing: true, rate: 2, at: 2, position: 2 };
    player.state = active;
    const pointer = () => player.toggle(true);
    await pointer();
    assert.ok(elements.play.dataset.confirm);
    tick(700, 695);
    assert.ok(elements.play.dataset.confirm, "early timer");
    tick(706);
    assert.equal(elements.play.dataset.confirm, undefined);
    await pointer();
    assert.equal(calls.length, 0);
    const seek = player.control("seek", 3);
    assert.equal(elements.play.dataset.confirm, undefined);
    assert.equal(calls[0].command, "seek");
    calls.shift().resolve({ ...active, at: 3, position: 3 });
    await seek;
    await pointer();
    tick(740);
    assert.equal(calls.length, 0);
    const pause = pointer();
    assert.equal(calls[0].command, "pause");
    assert.equal(elements.play.dataset.confirm, undefined);
    calls.shift().resolve({ ...active, playing: false });
    await pause;
    const resume = pointer();
    assert.equal(calls[0].command, "play");
    calls.shift().resolve(active);
    await resume;
    const keyboard = player.toggle();
    assert.equal(calls[0].command, "pause");
    calls.shift().resolve({ ...active, playing: false });
    await keyboard;
});
