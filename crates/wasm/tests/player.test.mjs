import assert from "node:assert/strict";
import { test } from "node:test";

import { createPlayer } from "../examples/worker/player.mjs";

// Drive the same playback callbacks that the page wires up. Advance the media clock independently of the UI.
function setup(music = async () => ({ bytes: new Uint8Array([1]) })) {
    const nodes = new Map();
    const events = {};
    const $ = (name) => {
        if (!nodes.has(name)) {
            const element = {
                attributes: {},
                value: name === "speed" ? "1" : "",
                style: { setProperty() {} },
                setAttribute(key, value) { this.attributes[key] = value; },
                querySelector: () => element,
            };
            nodes.set(name, element);
        }
        return nodes.get(name);
    };
    const tracks = [];
    const frames = new Map();
    let next = 0;
    let now = 0;
    class Audio {
        duration = NaN;
        paused = true;
        ended = false;
        readyState = 0;
        constructor() { tracks.push(this); }
        play() {
            this.paused = false;
            this.ended = false;
            return Promise.resolve();
        }
        pause() { this.paused = true; }
        load() { this.disposed = true; }
        removeAttribute(name) { delete this[name]; }
        metadata(seconds) {
            this.duration = seconds;
            this.readyState = 1;
            this.onloadedmetadata?.();
        }
        finish() {
            this.currentTime = this.duration;
            this.paused = this.ended = true;
        }
    }
    const env = {
        Audio,
        performance: { now: () => now },
        document: { hidden: false, addEventListener: (name, fn) => { events[name] = fn; } },
        requestAnimationFrame: (fn) => { frames.set(++next, fn); return next; },
        cancelAnimationFrame: (id) => frames.delete(id),
    };
    const rendered = [];
    const player = createPlayer({ $, t: (_, en) => en, render: (at) => rendered.push(at), music, env });
    const stats = (duration = 12) => ({ duration, density: [1, 0, 2] });
    player.load(stats(), 1, true);
    function step(seconds) {
        now += seconds * 1000;
        assert.equal(frames.size, 1);
        const current = [...frames.values()];
        frames.clear();
        current[0]();
        return player.position();
    }
    return { $, player, env, stats, events, frames, tracks, step, rendered };
}

test("pausing during a pending music request prevents a late restart", async () => {
    let finish;
    const { $, player, frames, tracks } = setup(() => new Promise((resolve) => { finish = resolve; }));
    $("play").onclick();
    const pending = $("audio").onclick();
    player.pause();
    finish({ bytes: new Uint8Array() });
    await pending;
    assert.equal(frames.size, 0);
    assert.ok(tracks[0].paused);
    assert.equal($("audio").attributes["aria-pressed"], "true");
    player.load();
    assert.ok(tracks[0].disposed);
});

test("music from a previous difficulty is discarded even if its read completes last", async () => {
    let finish;
    const { $, player, frames, tracks, stats } = setup(() => new Promise((resolve) => { finish = resolve; }));
    $("play").onclick();
    const pending = $("audio").onclick();
    player.load(stats(4), 3);
    finish({ bytes: new Uint8Array() });
    await pending;
    assert.equal(frames.size, 0);
    assert.equal(player.position(), 3);
    assert.equal(tracks.length, 0);
    assert.ok($("audio").disabled);
});

test("a short track gives way to the silent clock and resumes when seeking into the clip", async () => {
    const { $, player, tracks, step } = setup();
    await $("audio").onclick();
    const [track] = tracks;
    $("play").onclick();
    assert.equal(step(0.5), 1, "no clobbering the requested position while metadata loads");
    track.metadata(4);
    track.currentTime = 2.75;
    assert.equal(step(0.25), 2.75);
    track.finish();
    assert.equal(step(1.5), 4);
    assert.equal(step(1), 5);
    assert.ok(track.paused);
    player.seek(2);
    assert.equal(track.currentTime, 2);
    assert.ok(!track.paused);
    track.currentTime = 3.5;
    assert.equal(step(0.1), 3.5);
    await $("audio").onclick();
    assert.ok(track.disposed);
    assert.equal(step(0.25), 3.75);
    player.load();
});

test("starting after the end of a short clip never moves the playhead backwards", async () => {
    const { $, player, tracks, step } = setup();
    player.seek(8);
    await $("audio").onclick();
    $("play").onclick();
    tracks[0].metadata(5);
    assert.ok(tracks[0].paused);
    assert.equal(step(0.25), 8.25);
    player.load();
});

test("visibility changes and stale media events cannot revive an old player", async () => {
    const { $, env, player, stats, tracks, frames, events } = setup();
    $("play").onclick();
    await $("audio").onclick();
    const [track] = tracks;
    track.metadata(10);
    assert.ok(!track.paused);
    env.document.hidden = true;
    events.visibilitychange();
    assert.ok(track.paused);
    assert.equal(frames.size, 0);
    const error = track.onerror;
    const metadata = track.onloadedmetadata;
    player.load(stats(6), 3, true);
    await $("audio").onclick();
    error();
    metadata();
    assert.equal($("mediaError").hidden, true);
    assert.equal(player.position(), 3);
    assert.ok(!tracks[1].disposed);
    player.load();
});

test("an unsupported clip leaves the preview available and paused at the current time", async () => {
    const { $, player, tracks, frames, step } = setup();
    $("play").onclick();
    await $("audio").onclick();
    tracks[0].onerror();
    assert.equal(frames.size, 0);
    assert.ok(tracks[0].disposed);
    assert.ok(!$("mediaError").hidden);
    assert.equal($("audio").attributes["aria-pressed"], "false");
    $("play").onclick();
    assert.equal(step(0.25), 1.25);
    player.load();
});
