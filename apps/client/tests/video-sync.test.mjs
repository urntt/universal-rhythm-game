import assert from "node:assert/strict";
import test from "node:test";

import { elements, frame, movie, music, prefs } from "./media-fixture.mjs";

const { Mixer } = await import("../web/media.mjs");

async function preview(test, rate = 1) {
    let now = 0;
    test.mock.method(performance, "now", () => 1000 * now);
    test.mock.method(globalThis, "setTimeout", () => 0);
    const mixer = new Mixer({ ...prefs, video: true, brightness: 50 });
    const media = { music: "track.wav", video: "clip.webm" };
    const file = new Uint8Array(8);
    await mixer.load({ media }, { music: file, video: file });
    music.duration = movie.duration = 10;
    const state = (at, extra) => ({ ...frame, at, position: at, visual: at, rate, ...extra });
    mixer.sync(state(1), true);
    test.after(() => {
        delete movie.seeking;
        mixer.clear();
    });
    const play = (elapsed, at, shown, extra, sampled) => {
        now = elapsed;
        music.currentTime = at;
        movie.currentTime = shown;
        mixer.sync(state(at, extra), false, mixer.time, sampled);
    };
    return { mixer, state, play };
}

test("small video errors change only the video rate until the streams agree", async (test) => {
    const { play } = await preview(test);
    play(0.5, 1.5, 1.42);
    assert.equal(movie.currentTime, 1.42);
    assert.ok(movie.playbackRate > 1 && movie.playbackRate <= 1.2);
    assert.equal(music.playbackRate, 1);
    assert.equal(music.currentTime, 1.5);
    const correction = movie.playbackRate;
    play(0.51, 1.51, 1.48);
    assert.equal(movie.playbackRate, correction);
    play(0.72, 1.72, 1.713);
    assert.equal(movie.playbackRate, 1);
    play(0.95, 1.95, 2.06);
    assert.equal(movie.currentTime, 2.06);
    assert.ok(movie.playbackRate < 1 && movie.playbackRate >= 0.8);
    assert.equal(movie.hidden, false);
});

test("coarse readings do not keep changing almost identical decoder speeds", async (test) => {
    const { play } = await preview(test);
    play(0.5, 1.5, 1.45);
    const rate = movie.playbackRate;
    assert.ok(rate > 1);
    play(0.7, 1.7, 1.651);
    assert.equal(movie.playbackRate, rate);
    play(0.9, 1.9, 1.844);
    assert.equal(movie.playbackRate, rate);
    play(1.02, 2.02, 2.001);
    assert.equal(movie.playbackRate, rate);
    play(1.18, 2.18, 2.178);
    assert.equal(movie.playbackRate, 1);
    play(1.32, 2.32, 2.301);
    assert.equal(movie.playbackRate, 1);
});

test("a slow worker response cannot turn two aligned observations into a seek", async (test) => {
    const { mixer, play } = await preview(test);
    movie.currentTime = 1.5;
    const sample = mixer.videoTime;
    assert.equal(sample, 1.5);
    play(0.64, 1.5, 1.64, {}, sample);
    assert.equal(movie.currentTime, 1.64);
    assert.equal(movie.playbackRate, 1);
    movie.seeking = true;
    assert.equal(mixer.videoTime, undefined);
    movie.seeking = false;
    movie.pause();
    assert.equal(mixer.videoTime, undefined);
});

test("correction follows visual time at the selected rate and gives a decoder time to recover", async (test) => {
    const { mixer, play, state } = await preview(test, 2);
    play(0.5, 2, 2.15, { visual: 2.3 });
    assert.equal(movie.currentTime, 2.15);
    assert.ok(movie.playbackRate > 2);
    assert.equal(music.playbackRate, 2);
    play(0.8, 2.6, 1.8, { visual: 2.9 });
    assert.equal(movie.currentTime, 2.9);
    assert.equal(movie.playbackRate, 2);
    movie.seeking = true;
    play(1.1, 3.2, 2.9, { visual: 3.5 });
    assert.equal(movie.currentTime, 2.9);
    movie.seeking = false;
    movie.onseeked({ type: "seeked" });
    play(1.2, 3.4, 3.1, { visual: 3.7 });
    assert.equal(movie.currentTime, 3.1);
    play(1.8, 4.6, 3.5, { visual: 4.9 });
    assert.equal(movie.currentTime, 4.9);
    mixer.sync(state(3.1, { visual: 3.11 }), true);
    assert.equal(movie.currentTime, 3.11);
    assert.equal(movie.playbackRate, 2);
    assert.equal(music.currentTime, 3.1);
});

test("a manual pause, lap, or clock reset takes precedence over gradual correction", async (test) => {
    const { mixer, play, state } = await preview(test, 0.5);
    play(0.5, 1.25, 1.205);
    assert.equal(movie.currentTime, 1.205);
    assert.ok(movie.playbackRate > 0.5);
    mixer.sync(state(1.25, { playing: false }));
    assert.equal(movie.currentTime, 1.25);
    assert.equal(movie.playbackRate, 0.5);
    assert.equal(movie.paused, true);
    mixer.sync(state(1.225, { laps: 1, loop: [1.225, 1.25] }));
    assert.equal(movie.currentTime, 1.225);
    assert.equal(movie.paused, false);
    mixer.sync(state(1.235, { laps: 1, resync: true }));
    assert.equal(movie.currentTime, 1.235);
    assert.equal(movie.playbackRate, 0.5);
});

test("a paused seek stops playback before handing the decoder its new position", async (test) => {
    const { mixer, state } = await preview(test);
    const descriptor = Object.getOwnPropertyDescriptor(movie, "currentTime");
    const writes = [];
    let time = movie.currentTime;
    Object.defineProperty(movie, "currentTime", {
        configurable: true,
        get: () => time,
        set: (value) => {
            writes.push({ paused: movie.paused, value });
            time = value;
        },
    });
    test.after(() => Object.defineProperty(movie, "currentTime", descriptor));
    mixer.sync(state(2, { playing: false }), true);
    assert.deepEqual(writes, [{ paused: true, value: 2 }]);
});

test("native video playback resuming after a paused seek cannot move the preview", async (test) => {
    const { mixer, state, play } = await preview(test);
    play(0.5, 1.5, 1.42);
    mixer.sync(state(1.3, { playing: false }), true);
    assert.equal(movie.paused, true);
    await movie.play();
    movie.currentTime = 1.316;
    movie.onplay?.();
    assert.equal(movie.paused, true);
    assert.equal(movie.currentTime, 1.3);
    assert.equal(music.paused, true);
    mixer.sync(state(1.3), true);
    movie.onplay?.();
    assert.equal(movie.paused, false);
    assert.equal(music.paused, false);
    mixer.pause();
    await movie.play();
    movie.onplay?.();
    assert.equal(movie.paused, true);
});

test("a decoder that rejects small speed changes keeps playing at the nominal speed", async (test) => {
    const { mixer, play } = await preview(test);
    const descriptor = Object.getOwnPropertyDescriptor(movie, "playbackRate");
    let refused = 0;
    Object.defineProperty(movie, "playbackRate", {
        configurable: true,
        get: () => 1,
        set: (rate) => {
            if (rate === 1) return;
            ++refused;
            throw new DOMException("Rate unavailable", "NotSupportedError");
        },
    });
    test.after(() => Object.defineProperty(movie, "playbackRate", descriptor));
    play(0.5, 1.5, 1.42);
    play(0.7, 1.7, 1.62);
    assert.equal(refused, 1);
    assert.match(elements.notice.textContent, /Using seeks to sync video/);
    assert.equal(movie.paused, false);
    assert.equal(movie.hidden, false);
    assert.equal(music.paused, false);
    play(1.2, 2.2, 1.4);
    assert.equal(movie.currentTime, 2.2);
    mixer.clear();
    assert.equal(elements.notice.hidden, true);
});
