import assert from "node:assert/strict";
import { test } from "node:test";

import { mark, setup } from "./player-fixture.mjs";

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

test("marking a valid range arms it without starting playback and carries late frames across laps", () => {
    const page = setup();
    const { $, player, frames, step } = page;
    mark(page, 1.25, 3.25);
    assert.equal(frames.size, 0);
    assert.equal(player.position(), 1.25);
    assert.equal($("loop").attributes["aria-pressed"], "true");
    assert.ok(!$("range").hidden);
    $("play").onclick();
    assert.equal(step(2), 1.25);
    assert.equal(step(6.5), 1.75);
    $("speed").value = "2";
    $("speed").onchange();
    assert.equal(step(0.75), 1.25);
    $("loop").onclick();
    assert.equal(step(1.25), 3.75);
    $("loop").onclick();
    assert.equal(player.position(), 1.25);
    $("clearLoop").onclick();
    assert.equal(step(2.5), 6.25);
    assert.ok($("range").hidden);
    assert.ok($("loop").disabled);
});

test("an explicit seek outside the loop suspends repetition and preserves both markers", () => {
    const page = setup();
    const { $, player, step } = page;
    mark(page, 2, 5);
    $("play").onclick();
    $("seek").value = "4.75";
    $("seek").oninput();
    assert.equal(step(0.5), 2.25);
    player.pause();
    player.seek(5);
    assert.equal($("loop").attributes["aria-pressed"], "false");
    assert.ok(!$("loop").disabled);
    $("play").onclick();
    assert.equal(step(1), 6);
    player.seek(1);
    $("loop").onclick();
    assert.equal(player.position(), 2);
    $("previous").onclick();
    assert.equal($("loop").attributes["aria-pressed"], "false");
    assert.equal(player.position(), 1.92);
});

test("markers are bound to a difficulty and discarded if the timeline becomes too short", () => {
    const page = setup();
    const { $, player, stats } = page;
    mark(page, 1, 5);
    player.timeline(stats(8));
    assert.equal($("loop").attributes["aria-pressed"], "true");
    player.timeline(stats(4));
    assert.ok($("clearLoop").disabled);
    assert.ok($("range").hidden);
    mark(page, 1, 2);
    player.load(stats(8), 3);
    assert.ok($("loop").disabled);
    assert.ok($("range").hidden);
    player.load();
    assert.ok($("markA").disabled);
    assert.ok($("markB").disabled);
});

test("invalid or crossed marks show a hint and never override a valid endpoint", () => {
    const { $, player } = setup();
    player.seek(12);
    $("markA").onclick();
    assert.ok(!$("rangeError").hidden);
    $("markB").onclick();
    assert.ok($("rangeError").hidden);
    assert.ok(!$("range").hidden);
    player.seek(3);
    $("markA").onclick();
    const last = $("markB").textContent;
    $("markB").onclick();
    assert.ok(!$("rangeError").hidden);
    assert.equal($("markB").textContent, last);
    assert.equal($("loop").attributes["aria-pressed"], "true");
    $("clearLoop").onclick();
    assert.ok($("rangeError").hidden);
    player.seek(0);
    $("markB").onclick();
    assert.ok($("loop").disabled);
    assert.ok($("clearLoop").disabled);
});

test("the active media clock wraps and a clip ending on B immediately returns to A", async () => {
    const page = setup();
    const { $, tracks, step, player } = page;
    mark(page, 2, 4);
    await $("audio").onclick();
    const track = tracks[0];
    track.metadata(4);
    $("play").onclick();
    track.currentTime = 3.25;
    assert.equal(step(3), 3.25);
    track.finish();
    assert.equal(step(0.75), 2);
    assert.equal(track.currentTime, 2);
    assert.ok(!track.paused);
    player.load();
});

test("a loop spanning the silent tail returns to the still-loaded audio", async () => {
    const page = setup();
    const { $, player, tracks, step } = page;
    mark(page, 1.5, 5);
    await $("audio").onclick();
    const track = tracks[0];
    track.metadata(4);
    $("play").onclick();
    track.finish();
    assert.equal(step(2.5), 4);
    assert.equal(step(1.25), 1.75);
    assert.equal(track.currentTime, 1.75);
    assert.ok(!track.paused);
    player.load();
});

test("range shortcuts only act on the page or timeline and ignore repeated keys", () => {
    const { $, player, events } = setup();
    let hits = 0;
    const key = (code, options = {}) => events.keydown({
        code, target: $("seek"), preventDefault() { hits++; }, ...options,
    });
    key("BracketLeft", { target: $("speed") });
    key("BracketLeft", { repeat: true });
    key("BracketLeft", { altKey: true });
    $("help").open = true;
    key("BracketLeft");
    $("help").open = false;
    assert.equal(hits, 0);
    key("BracketLeft");
    player.seek(2.625);
    key("BracketRight");
    assert.equal($("loop").attributes["aria-pressed"], "true");
    key("KeyL");
    assert.equal(hits, 3);
    assert.equal($("loop").attributes["aria-pressed"], "false");
    assert.match($("markB").textContent, /02\.625/);
});
