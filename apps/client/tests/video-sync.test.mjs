import assert from "node:assert/strict";
import test from "node:test";

import { elements, frame, movie, music, prefs } from "./media-fixture.mjs";

const { Mixer } = await import("../web/media.mjs");
const { pausedVideoTime, VideoSync, videoWindow } = await import("../web/video-sync.mjs");

test("video deadlines account for pre-roll, rate and sub-millisecond loops", () => {
    const start = { ...frame, visual: -0.5, visualWait: 0.25, visualEnd: 2 };
    assert.deepEqual(videoWindow(start, 0.25), { visual: -0.5, playing: false, after: 0.125 });
    assert.deepEqual(videoWindow(start, 0.5), { visual: 0.25, playing: true, after: 0.875 });
    const short = { ...start, visual: 1, visualEnd: 1.0004, loop: [1, 1.0004] };
    assert.deepEqual(videoWindow(short, 0), { visual: 1, playing: false });
    const atEnd = { ...frame, visual: 12, visualEnd: 12, loop: [1, 2] };
    assert.deepEqual(videoWindow(atEnd, 0), { visual: 12, playing: false });
});

test("WebM seek precision, media reuse and a held video tail leave the song clock alone", async (test) => {
    const mixer = new Mixer({ ...prefs, video: true, brightness: 50 });
    test.after(() => mixer.clear());
    const media = { video: "clip.webm" };
    const videoTiming = { frames: Float64Array.of(0, 0.001, 0.002, 1, 2), period: 0.02 };
    await mixer.load({ media, videoTiming }, { video: new Uint8Array(8) });
    movie.duration = 9;
    const seek = (visual, playing = false) => mixer.sync({ ...frame, position: visual, visual, playing }, true);
    seek(0.001);
    assert.equal(movie.currentTime, 0.00125);
    seek(1.8);
    assert.ok(movie.currentTime > 1 && movie.currentTime < 1.02);
    seek(1.8, true);
    assert.equal(movie.currentTime, 1.8);
    assert.equal(movie.paused, false);
    seek(8, true);
    assert.equal(movie.paused, true);
    assert.ok(movie.currentTime > 2 && movie.currentTime < 2.02);
    await mixer.load({ media }, {}, undefined, undefined, ["video"]);
    seek(1.8);
    assert.ok(movie.currentTime > 1 && movie.currentTime < 1.02);
    seek(-0.5);
    assert.equal(movie.hidden, true);
    await mixer.load({ media: { video: "other.webm" } }, { video: new Uint8Array(8) });
    movie.duration = 9;
    seek(1.8);
    assert.equal(movie.currentTime, 1.8);
});

test("an MP4 empty edit leaves the cover visible, including during a loop before the first picture", async (test) => {
    const mixer = new Mixer({ ...prefs, video: true, brightness: 50 });
    test.after(() => mixer.clear());
    const media = { video: "clip.mp4", illustration: "cover.png" };
    const timing = { frames: Float64Array.of(0, 0.25, 0.5), period: 0.25, delay: 0.25, offset: 0 };
    await mixer.load({ media, videoTiming: timing }, { video: new Uint8Array(8), illustration: new Uint8Array(8) });
    movie.duration = 3;
    const state = { ...frame, position: 0, visual: -0.25, visualEnd: 1.75, visualWait: 0.125 };
    assert.deepEqual(videoWindow(state, 0, timing), { visual: -0.25, playing: false, held: true, after: 0.1875 });
    assert.equal(videoWindow({ ...state, visualEnd: -0.125 }, 0, timing).after, 0.125);
    assert.deepEqual(videoWindow(state, 0.1875, timing), { visual: 0, playing: true, after: 0.25 });
    for (const visual of [0.1, 0.25, 0.249]) {
        mixer.sync({ ...state, visual, playing: false }, true);
        assert.equal(movie.hidden, visual < 0.25);
        assert.equal(elements.illustration.hidden, !movie.hidden);
    }
    mixer.sync({ ...state, visual: 0.53, playing: false }, true);
    assert.equal(movie.currentTime, 0.28);
    const last = pausedVideoTime({ ...timing, end: 0.501 }, 3);
    assert.ok(last > 0.5 && last < 0.501);
});

test("VP9 in MP4 seeks inside a long picture past the previous overlap without skipping short ones", () => {
    const timing = { frames: Float64Array.of(0, 1.083, 1.1, 1.117, 1.45), period: 0.016, offset: 0, vp9: true };
    for (const at of [1.117, 1.125, 1.35, 1.4499]) {
        const target = pausedVideoTime(timing, at);
        assert.ok(target > 1.14 && target < 1.157, target);
    }
    assert.ok(pausedVideoTime(timing, 1.116) < 1.117);
    assert.ok(pausedVideoTime({ ...timing, vp9: false }, 1.3) < 1.133);
});

test("a picture callback may use the MP4 media clock or the edited movie clock", async (test) => {
    const timing = { frames: Float64Array.of(0, 1, 2), period: 1 / 60, offset: 1 / 15 };
    const { seek, next, requests } = await presented(test, timing);
    for (const [at, offset] of [[1.2, timing.offset], [2.2, 0], [1.3, timing.offset]]) {
        seek(at);
        movie.seeking = true;
        next()((at === 1.3 ? 1 : movie.currentTime) + offset);
        movie.seeking = false;
        movie.onseeked({ type: "seeked" });
        assert.equal(movie.hidden, false);
        assert.equal(requests.size, 0);
        test.mock.timers.tick(300);
        assert.equal(requests.size, 0);
    }
});

test("an older MP4 picture delivered after seeked cannot cancel the same-picture retry", async (test) => {
    const timing = { frames: Float64Array.of(0, 161 / 60, 174 / 60, 179 / 60), period: 1 / 60, offset: 4 / 60 };
    const { seek, next, requests } = await presented(test, timing);
    seek(2.966);
    const first = movie.currentTime;
    movie.onseeked({ type: "seeked" });
    next()(161 / 60 + timing.offset);
    assert.equal(movie.hidden, true);
    assert.equal(requests.size, 1);
    test.mock.timers.tick(100);
    assert.notEqual(movie.currentTime, first);
    next()(161 / 60);
    assert.equal(movie.hidden, true);
    next()(movie.currentTime + timing.offset);
    assert.equal(movie.hidden, false);
    assert.equal(requests.size, 0);
    seek(3.6);
    next()(174 / 60);
    assert.equal(movie.hidden, true);
    next()(179 / 60);
    assert.equal(movie.hidden, false);
});

test("a busy MP4 seek defers a missing-picture retry but still accepts an early matching frame", async (test) => {
    const timing = { frames: Float64Array.of(0, 2.9, 2.983), period: 1 / 60, offset: 1 / 15 };
    const { seek, next, requests } = await presented(test, timing);
    for (const [position, early] of [[2.966, false], [3.6, true]]) {
        seek(position);
        movie.seeking = true;
        const target = movie.currentTime;
        test.mock.timers.tick(125);
        assert.equal(movie.currentTime, target);
        if (early) next()(target + timing.offset);
        movie.seeking = false;
        movie.onseeked({ type: "seeked" });
        if (early) {
            assert.equal(movie.currentTime, target);
        } else {
            assert.notEqual(movie.currentTime, target);
            assert.equal(movie.hidden, true);
            test.mock.timers.tick(125);
        }
        assert.equal(movie.hidden, false);
        assert.equal(requests.size, 0);
    }
});

test("one microsecond of edit-list rounding cannot turn the correct MP4 frame into a future frame", async (test) => {
    const timing = { frames: Float64Array.of(0, 174 / 60, 179 / 60), period: 1 / 60, offset: 4 / 60, end: 2.984 };
    const { seek, next, requests } = await presented(test, timing);
    seek(3.6);
    assert.ok(Math.abs(movie.currentTime - (179 / 60 + 0.0005)) < 1e-10);
    next()(3.050499);
    assert.equal(requests.size, 0);
    assert.equal(movie.hidden, false);
});

test("a missing reordered picture gets one distinct retry in the same block, cancelled on new input", async (test) => {
    const timing = { frames: Float64Array.of(0, 1, 2.9, 2.983), period: 1 / 60, offset: 1 / 15 };
    const { seek, next, requests, mixer } = await presented(test, timing);
    seek(2.966);
    const original = movie.currentTime;
    const stale = next();
    test.mock.timers.tick(110);
    const retry = movie.currentTime;
    assert.notEqual(retry, original);
    assert.ok(retry > 2.9 && retry < 2.9 + timing.period);
    stale(original);
    assert.equal(movie.hidden, true);
    next()(retry + timing.offset);
    assert.equal(movie.hidden, false);

    seek(3.6);
    test.mock.timers.tick(110);
    const last = movie.currentTime;
    assert.ok(last > 2.983 && last < 3);
    test.mock.timers.tick(180);
    assert.equal(movie.currentTime, last);
    assert.equal(requests.size, 0);
    assert.equal(movie.hidden, false);

    seek(2.966);
    test.mock.timers.tick(50);
    seek(1);
    const pending = movie.currentTime;
    test.mock.timers.tick(60);
    assert.equal(movie.currentTime, pending);
    mixer.clear();
    test.mock.timers.tick(300);
    assert.equal(requests.size, 0);
    assert.equal(movie.currentTime, 0);
});

test("an indexed seek respects the exclusive frame boundary even in the last millisecond", () => {
    const timing = { period: 1 / 60, frames: Float64Array.of(0, 1, 1.5, 2) };
    const state = (end) => ({
        ...frame, visual: 1.25, rate: 1, loop: [1.25, end], visualEnd: end - Number.EPSILON,
    });
    const before = videoWindow(state(1.5), 0, timing);
    assert.equal(before.playing, false);
    assert.equal(before.after, undefined);
    const inside = videoWindow(state(1.5005), 0, timing);
    assert.equal(inside.playing, false);
    assert.equal(inside.after, 0.25);
    assert.equal(videoWindow(state(1.5005), inside.after, timing).visual, 1.5);
});

test("redraws inside the same picture do not seek again even if the decoder clock is past B", async (test) => {
    test.mock.method(performance, "now", () => 0);
    const mixer = new Mixer({ ...prefs, video: true, brightness: 50 });
    test.after(() => mixer.clear());
    const media = { video: "clip.webm" };
    const videoTiming = { frames: Float64Array.of(0, 1, 1.1), period: 0.1 };
    await mixer.load({ media, videoTiming }, { video: new Uint8Array(8) });
    movie.duration = 9;
    const descriptor = Object.getOwnPropertyDescriptor(movie, "currentTime");
    test.after(() => Object.defineProperty(movie, "currentTime", descriptor));
    let cursor = 0;
    const seeks = [];
    Object.defineProperty(movie, "currentTime", {
        configurable: true,
        get: () => cursor,
        set(value) { cursor = value; seeks.push(value); },
    });
    const draw = (visual, end, jumped = false) => mixer.sync({
        ...frame, position: visual, visual, rate: 1, loop: [1, end], visualEnd: end - Number.EPSILON,
    }, jumped);
    draw(1, 1.0005, true);
    draw(1.0002, 1.0005);
    draw(1, 1.0005, true);
    draw(1, 1.09, true);
    draw(1.05, 1.09);
    assert.deepEqual(seeks, [1.002]);
    assert.equal(movie.paused, true);
});

test("a loop starting inside a long WebM picture holds it until the next timestamp", async (test) => {
    let now = 0;
    test.mock.method(performance, "now", () => now);
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const mixer = new Mixer({ ...prefs, video: true, brightness: 50 });
    test.after(() => mixer.clear());
    const media = { video: "clip.webm" };
    const videoTiming = { frames: Float64Array.of(0, 1, 1.5, 1.55, 2.1), period: 0.05 };
    await mixer.load({ media, videoTiming }, { video: new Uint8Array(8) });
    movie.duration = 9;
    const at = (visual, end, laps) => ({
        ...frame, position: visual, visual, rate: 2, loop: [1.25, end], visualEnd: end - Number.EPSILON, laps,
    });
    const advance = (ms) => {
        now += ms;
        test.mock.timers.tick(ms);
    };
    const held = () => {
        assert.equal(movie.paused, true);
        assert.ok(movie.currentTime > 1 && movie.currentTime < 1.05);
        assert.equal(movie.hidden, false);
    };
    mixer.sync(at(1.25, 1.5, 0), true);
    held();
    advance(150);
    held();
    mixer.sync(at(1.25, 1.5, 1));
    held();
    mixer.sync(at(1.25, 2, 2));
    advance(124);
    held();
    advance(1);
    assert.equal(movie.paused, false);
    assert.equal(movie.currentTime, 1.5);
    assert.equal(movie.playbackRate, 2);
    advance(270);
    assert.equal(movie.paused, true);
    assert.ok(movie.currentTime > 1.55 && movie.currentTime < 1.6);
    mixer.sync(at(1.25, 2, 3));
    held();
    advance(25);
    mixer.sync({ ...at(1.25, 2, 3), playing: false }, true);
    advance(200);
    held();
});

test("a running MP4 stops on the last long picture even if drawing stalls before B", async (test) => {
    let now = 0;
    test.mock.method(performance, "now", () => now);
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const mixer = new Mixer({ ...prefs, video: true, brightness: 50 });
    test.after(() => mixer.clear());
    const timing = {
        frames: Float64Array.of(0, 67 / 60, 87 / 60, 91 / 60, 115 / 60),
        period: 1 / 60, delay: 0.25, offset: 1 / 15,
    };
    await mixer.load({ media: { video: "clip.mp4" }, videoTiming: timing }, { video: new Uint8Array(8) });
    movie.duration = 9;
    const state = {
        ...frame, position: 1.41, visual: 1.41, visualEnd: 2.10, loop: [1.41, 2.10], rate: 1,
    };
    const advance = (ms) => {
        now += ms;
        test.mock.timers.tick(ms);
    };
    mixer.sync(state, true);
    assert.equal(movie.paused, true);
    assert.ok(movie.currentTime > 67 / 60 && movie.currentTime < 68 / 60);
    advance(300);
    assert.equal(movie.paused, false);
    advance(80);
    assert.equal(movie.paused, true);
    assert.ok(movie.currentTime > 91 / 60 && movie.currentTime < 92 / 60);
    const held = movie.currentTime;
    mixer.sync({ ...state, position: 1.9, visual: 1.9 });
    advance(120);
    assert.equal(movie.currentTime, held);
    assert.equal(movie.paused, true);
    mixer.sync({ ...state, laps: 1 });
    assert.ok(movie.currentTime > 67 / 60 && movie.currentTime < 68 / 60);
});

test("only a long final hold interrupts a running decoder", () => {
    const timing = { frames: Float64Array.of(0, 0.1, 0.2, 0.3, 1), period: 0.1 };
    const state = { ...frame, visual: 0.1, visualWait: 0.05, visualEnd: 0.92, rate: 2 };
    const before = videoWindow(state, 0.025, timing, false);
    assert.equal(before.playing, true);
    assert.ok(Math.abs(before.after - 0.1) < Number.EPSILON);
    const held = videoWindow(state, 0.16, timing, false);
    assert.equal(held.playing, false);
    assert.equal(held.held, true);
    assert.equal(held.after, undefined);
    assert.equal(videoWindow(state, 0.6, timing, false).held, true);
    assert.equal(videoWindow({ ...state, visualEnd: 0.39 }, 0.16, timing, false).playing, true);
    const ordinary = videoWindow({ ...state, visualEnd: 0.299 }, 0.025, timing, false);
    assert.ok(ordinary.after > 0.099 && ordinary.after < 0.1);
});

test("late metadata and a disabled decoder cannot resurrect a superseded release", async (test) => {
    let now = 0;
    test.mock.method(performance, "now", () => now);
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const mixer = new Mixer({ ...prefs, video: true, brightness: 50 });
    test.after(() => mixer.clear());
    await mixer.load({ media: { video: "clip.webm" } }, { video: new Uint8Array(8) });
    mixer.sync({ ...frame, visualWait: 0.6, visualEnd: 6, loop: [5.5, 6] }, true);
    now = 200;
    movie.duration = 9;
    movie.onloadedmetadata();
    assert.equal(movie.paused, true);
    assert.equal(movie.currentTime, 5.5);
    mixer.prefs.brightness = 0;
    mixer.volume();
    now = 410;
    test.mock.timers.tick(410);
    assert.equal(movie.paused, true);
    assert.equal(movie.hasAttribute("src"), false);
    mixer.prefs.brightness = 50;
    mixer.volume();
    movie.duration = 9;
    movie.onloadedmetadata();
    assert.equal(movie.paused, false);
    assert.ok(Math.abs(movie.currentTime - 5.72) < 1e-9);
    now = 580;
    test.mock.timers.tick(170);
    assert.equal(movie.paused, true);
    assert.ok(movie.currentTime < 6 && movie.currentTime > 5.99);
});

test("a pending clock correction cannot apply a second offset to the sampled video", (test) => {
    let now = 0;
    test.mock.method(performance, "now", () => now);
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const mixer = new Mixer({ ...prefs, video: true, brightness: 50 });
    test.after(() => mixer.clear());
    movie.src = music.src = "test";
    music.duration = movie.duration = 8;
    const start = { ...frame, rate: 1, at: 1, position: 1, visual: 1, visualEnd: 2, loop: [1, 2] };
    mixer.sync(start, true);
    for (const ms of [200, 400]) {
        now = ms;
        const position = 1 + ms / 1000;
        const at = music.currentTime = movie.currentTime = position - 0.1;
        mixer.syncFrame({ ...start, position, at, visual: at, resync: false }, mixer.sampleFrame());
    }
    // The clock is slowing down, but the video was already positioned against
    // the accepted music observation. It has 699 ms left without a new draw.
    now = 1100;
    test.mock.timers.tick(700);
    assert.ok(mixer.time < 1.05);
    assert.equal(movie.paused, true);
    assert.ok(Math.abs(movie.currentTime - 1.999) < 1e-8);
});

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

test("a typed rate between the listed ones plays and corrects the video around it (D814)", async (test) => {
    for (const rate of [0.83, 1.37]) {
        const { mixer, play, state } = await preview(test, rate);
        // In step: the video plays at the music's rate.
        play(0.5, 1 + 0.5 * rate, 1 + 0.5 * rate);
        assert.equal(movie.playbackRate, rate);
        assert.equal(music.playbackRate, rate);
        // Behind or ahead by a little: within a fifth of that rate, without a seek, as at the listed rates.
        play(0.6, 1 + 0.6 * rate, 1 + 0.6 * rate - 0.08);
        assert.equal(movie.currentTime, 1 + 0.6 * rate - 0.08);
        assert.ok(movie.playbackRate > rate && movie.playbackRate <= rate * 1.2 + 1e-9, String(movie.playbackRate));
        play(0.7, 1 + 0.7 * rate, 1 + 0.7 * rate + 0.08);
        assert.ok(movie.playbackRate < rate && movie.playbackRate >= rate * 0.8 - 1e-9, String(movie.playbackRate));
        // Far off: a seek to the picture for the music's position.
        play(0.8, 1 + 0.8 * rate, 1 + 0.8 * rate + 0.6);
        assert.equal(movie.currentTime, 1 + 0.8 * rate);
        mixer.sync(state(2, { playing: false }));
        assert.equal(movie.playbackRate, rate);
        mixer.clear();
    }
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

async function presented(test, videoTiming) {
    const mixer = new Mixer({ ...prefs, video: true, brightness: 50 });
    const requests = new Map();
    let count = 0;
    movie.requestVideoFrameCallback = (callback) => {
        requests.set(++count, callback);
        return count;
    };
    movie.cancelVideoFrameCallback = (id) => requests.delete(id);
    test.mock.timers.enable({ apis: ["setTimeout"] });
    test.after(() => {
        mixer.clear();
        delete movie.requestVideoFrameCallback;
        delete movie.cancelVideoFrameCallback;
        delete movie.seeking;
    });
    await mixer.load({ media: { video: "clip.webm" }, videoTiming }, { video: new Uint8Array(8) });
    movie.duration = 9;
    const seek = (visual) => mixer.sync({ ...frame, playing: false, position: visual, visual }, true);
    const next = () => {
        const callback = requests.get(count);
        requests.delete(count);
        assert.ok(callback);
        return (mediaTime) => callback(0, { mediaTime });
    };
    return { mixer, seek, next, requests };
}

test("confirmed loop pictures replace paused seeks until the loop or the video changes", async (test) => {
    const timing = { period: 1 / 60, frames: Float64Array.of(0, 1, 1.5, 2, 2.5), delay: 0.25 };
    const { mixer, next, requests } = await presented(test, timing);
    const mounted = new Set();
    let draw;
    movie.parentNode = {};
    movie.after = (canvas) => mounted.add(canvas);
    globalThis.requestAnimationFrame = (callback) => { draw = callback; return 1; };
    globalThis.cancelAnimationFrame = () => { draw = undefined; };
    document.createElement = () => ({
        setAttribute() {},
        remove() { mounted.delete(this); },
        getContext() { return { drawImage() {}, getImageData() { return { data: [0, 0, 0, 255] }; } }; },
    });
    test.after(() => {
        delete movie.parentNode;
        delete movie.after;
        delete document.createElement;
        delete globalThis.requestAnimationFrame;
        delete globalThis.cancelAnimationFrame;
    });
    const step = (position, laps = 0) => mixer.sync({
        ...frame, loop: [1.41, 2.1], visual: position, position,
        visualEnd: position >= 2.1 ? frame.end : 2.1, laps, rate: 1,
    });
    step(1.41);
    // A stale presentation cannot end the wait or enter the cache.
    next()(0.25);
    assert.equal(movie.hidden, true);
    assert.equal(draw, undefined);
    step(1.8);
    const target = movie.currentTime;
    movie.currentTime -= 0.0000004;
    step(1.81);
    assert.equal(requests.size, 1);
    assert.equal(movie.currentTime, target - 0.0000004);
    next()(1.5);
    draw();
    draw = undefined;
    step(1.41, 1);
    next()(1);
    draw();
    assert.equal(mounted.size, 2);
    const paused = movie.currentTime;
    for (let lap = 2; lap < 9; ++lap) {
        step(1.41, lap);
        assert.deepEqual([...mounted].map(canvas => canvas.hidden), [true, false]);
        step(1.8, lap);
        assert.deepEqual([...mounted].map(canvas => canvas.hidden), [false, true]);
        assert.equal(movie.currentTime, paused);
        assert.equal(requests.size, 0);
        assert.equal(movie.paused && movie.hidden && elements.illustration.hidden, true);
        movie.onseeked({ type: "seeked" });
        assert.equal(movie.hidden, true);
    }
    step(2.4, 9);
    assert.equal(mounted.size, 0);
    next()(2);
    assert.equal(movie.hidden, false);
    step(1.41, 9);
    next()(1);
    draw();
    draw = undefined;
    assert.equal(mounted.size, 1);
    const [old] = mounted;
    // Keep the same timings and dimensions. Neither a cached picture nor a pending capture
    // belongs to the replacement movie, even if the decoder lands at the very same times.
    step(1.8, 9);
    next()(1.5);
    assert.equal(typeof draw, "function");
    const replacement = { media: { video: "second.webm" }, videoTiming: timing };
    await mixer.load(replacement, { video: Uint8Array.of(1, 2, 3, 4) });
    assert.equal(draw, undefined);
    assert.equal(mounted.size, 0);
    assert.deepEqual([old.width, old.height], [0, 0]);
    movie.duration = 9;
    step(1.41);
    assert.equal(requests.size, 1);
    assert.equal(movie.hidden, true);
    next()(1);
    draw();
    assert.equal(mounted.size, 1);
    assert.equal(mounted.has(old), false);
    mixer.prefs.video = false;
    mixer.volume();
    assert.equal(mounted.size, 0);
    assert.equal(movie.hasAttribute("src"), false);
});

test("a timed-out seek never certifies the requested picture for reuse", (test) => {
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const sync = new VideoSync();
    const results = [];
    const video = {
        paused: true, readyState: 2, requestVideoFrameCallback() { return 1; }, cancelVideoFrameCallback() {},
    };
    const timing = { frames: Float64Array.of(0, 0.5), period: 0.1 };
    sync.seekPaused(video, 0.52, 0, picture => results.push(picture), assert.fail, timing);
    assert.equal(sync.waiting, true);
    test.mock.timers.tick(250);
    assert.deepEqual(results, [undefined]);
    assert.equal(sync.waiting, false);
});

test("a paused seek waits for the new picture even if the media position is ready", async (test) => {
    const { seek, next, requests } = await presented(test);
    seek(1.3);
    assert.equal(movie.hidden, true);
    movie.seeking = true;
    next()(0);
    movie.seeking = false;
    movie.onseeked({ type: "seeked" });
    movie.oncanplay({ type: "canplay" });
    assert.equal(movie.hidden, true);
    next()(1.29);
    assert.equal(movie.hidden, false);
    assert.equal(requests.size, 0);
    assert.equal(movie.paused, true);
});

test("early mapped WebM frames must match the requested picture before leaving the cover", async (test) => {
    const timing = { period: 1 / 60, frames: Float64Array.of(0, 0.483, 2.9, 2.983) };
    const { seek, next, requests } = await presented(test, timing);
    seek(2.94);
    movie.seeking = true;
    next()(0.483);
    movie.seeking = false;
    movie.onseeked({ type: "seeked" });
    assert.equal(movie.hidden, true);
    movie.seeking = true;
    next()(2.9);
    assert.equal(movie.hidden, true);
    movie.currentTime = 2.914666;
    movie.seeking = false;
    movie.onseeked({ type: "seeked" });
    assert.equal(movie.hidden, false);
    assert.equal(requests.size, 0);
    // A stale callback for the previous frame cannot complete another seek.
    seek(4);
    movie.seeking = true;
    next()(2.9);
    movie.seeking = false;
    movie.onseeked({ type: "seeked" });
    assert.equal(movie.hidden, true);
    next()(2.983);
    assert.equal(movie.hidden, false);
});

test("an exact video frame arriving before seeked is usable as soon as the seek finishes", async (test) => {
    const { seek, next, requests } = await presented(test);
    seek(1.3);
    movie.seeking = true;
    next()(1.3);
    assert.equal(movie.hidden, true);
    movie.seeking = false;
    movie.onseeked({ type: "seeked" });
    assert.equal(movie.hidden, false);
    assert.equal(requests.size, 0);
    test.mock.timers.tick(300);
    assert.equal(movie.currentTime, 1.3);
});

test("an early frame still needs data and cannot release a seek to another target", async (test) => {
    const { seek, next, requests } = await presented(test);
    test.after(() => { movie.readyState = 3; });
    seek(1.3);
    movie.readyState = 1;
    next()(1.3);
    movie.onseeked({ type: "seeked" });
    assert.equal(movie.hidden, true);
    seek(3.65);
    movie.readyState = 3;
    movie.oncanplay({ type: "canplay" });
    assert.equal(movie.hidden, true);
    movie.readyState = 1;
    next()(3.65);
    assert.equal(movie.hidden, true);
    movie.readyState = 3;
    movie.oncanplay({ type: "canplay" });
    assert.equal(movie.hidden, false);
    assert.equal(requests.size, 0);
});

test("a paused clock advancing after an early frame requires a fresh seek and picture", async (test) => {
    const { seek, next, requests } = await presented(test);
    seek(1.3);
    movie.seeking = true;
    next()(1.3);
    const previous = next();
    movie.currentTime = 1.310208;
    movie.seeking = false;
    movie.onseeked({ type: "seeked" });
    assert.equal(movie.hidden, true);
    assert.equal(movie.currentTime, 1.3);
    previous(1.333);
    movie.oncanplay({ type: "canplay" });
    assert.equal(movie.hidden, true);
    next()(1.3);
    assert.equal(movie.hidden, false);
    assert.equal(requests.size, 0);
});

test("a frame just beyond a paused seek is too late even inside the playback tolerance", async (test) => {
    const { seek, next } = await presented(test);
    seek(1.3);
    next()(1.333);
    assert.equal(movie.hidden, true);
    assert.equal(movie.currentTime, 1.3);
    next()(1.292);
    assert.equal(movie.hidden, false);
    seek(0.1);
    next()(0.1000005);
    assert.equal(movie.hidden, false);
});

test("a paused clock advance detected by the callback alone still respects the original timeout", async (test) => {
    const { seek, next, requests } = await presented(test);
    seek(1.3);
    test.mock.timers.tick(210);
    movie.currentTime = 1.316;
    next()(1.3);
    assert.equal(movie.hidden, true);
    assert.equal(movie.currentTime, 1.3);
    test.mock.timers.tick(40);
    assert.equal(movie.hidden, false);
    assert.equal(requests.size, 0);
});

test("a rate change can advance a paused picture even when the clock stays still", async (test) => {
    test.mock.method(performance, "now", () => 0);
    const { mixer, seek, next, requests } = await presented(test);
    mixer.sync(frame, true);
    mixer.sync({ ...frame, rate: 1 }, true);
    seek(1.3);
    next()(1.3);
    assert.equal(movie.paused, true);
    assert.equal(movie.hidden, true);
    assert.equal(movie.currentTime, 1.3);
    next()(1.333);
    const load = test.mock.method(movie, "load");
    assert.equal(movie.hidden, true);
    test.mock.timers.tick(100);
    assert.equal(movie.hidden, true);
    assert.equal(load.mock.callCount(), 1);
    assert.equal(requests.size, 0);
    movie.duration = 9;
    movie.onloadedmetadata();
    assert.equal(movie.currentTime, 1.3);
    next()(1.333);
    next()(1.3);
    assert.equal(load.mock.callCount(), 1);
    assert.equal(movie.hidden, false);
    assert.equal(requests.size, 0);
});

test("only the rest of the current rate interval is needed to confirm the last submitted picture", async (test) => {
    let now = 0;
    test.mock.method(performance, "now", () => now);
    const { mixer, seek, next, requests } = await presented(test);
    mixer.sync(frame, true);
    mixer.sync({ ...frame, rate: 1 }, true);
    now = 230;
    movie.onratechange();
    now += 50;
    seek(1.3);
    next()(1.82);
    movie.seeking = true;
    next()(1.3);
    movie.seeking = false;
    movie.onseeked({ type: "seeked" });
    test.mock.timers.tick(49);
    assert.equal(movie.hidden, true);
    test.mock.timers.tick(1);
    assert.equal(movie.hidden, false);
    assert.equal(requests.size, 0);
});

test("pausing in place within a rate change still checks for unexpected decoder progress", async (test) => {
    test.mock.method(performance, "now", () => 0);
    const { mixer, seek, next, requests } = await presented(test);
    mixer.sync(frame, true);
    mixer.sync({ ...frame, rate: 1 }, true);
    const current = movie.currentTime;
    seek(current);
    assert.equal(movie.hidden, true);
    next()(current);
    movie.currentTime += 0.0005;
    test.mock.timers.tick(100);
    assert.equal(movie.hidden, true);
    assert.ok(Number.isNaN(movie.duration));
    seek(3.65);
    movie.duration = 9;
    movie.onloadedmetadata();
    assert.equal(movie.currentTime, 3.65);
    next()(3.65);
    assert.equal(movie.hidden, false);
    assert.equal(requests.size, 0);
});

test("pausing in a gesture still checks the held frame when the worker confirms the same position", async (test) => {
    const { mixer, seek, next, requests } = await presented(test);
    mixer.sync(frame, true);
    movie.currentTime = 1.3;
    mixer.pause();
    seek(1.3);
    assert.equal(movie.hidden, true);
    next()(1.333);
    assert.equal(movie.hidden, true);
    next()(1.3);
    assert.equal(movie.hidden, false);
    seek(1.3);
    assert.equal(requests.size, 0);
});

test("a queued future picture arriving during the seek cannot stay on screen until timeout", async (test) => {
    const { mixer, seek, next, requests } = await presented(test);
    mixer.sync(frame, true);
    movie.currentTime = 1.3;
    seek(1.3);
    movie.seeking = true;
    next()(1.333);
    movie.currentTime += 0.0003;
    movie.seeking = false;
    movie.onseeked({ type: "seeked" });
    assert.equal(movie.currentTime, 1.3);
    assert.equal(movie.hidden, true);
    next()(1.3);
    assert.equal(movie.hidden, false);
    assert.equal(requests.size, 0);
});

test("a resumed decoder can advance the clock before submitting a new picture", async (test) => {
    const { seek, next, requests } = await presented(test);
    seek(1.3);
    const old = next();
    await movie.play();
    movie.currentTime = 1.315;
    movie.onplay();
    assert.equal(movie.paused, true);
    assert.equal(movie.currentTime, 1.3);
    old(1.333);
    assert.equal(movie.hidden, true);
    next()(1.3);
    assert.equal(movie.hidden, false);
    assert.equal(requests.size, 0);
});

test("when a stuck decoder cannot reopen, the cover stays visible and pending work is cancelled", async (test) => {
    test.mock.method(performance, "now", () => 0);
    const { mixer, seek, next, requests } = await presented(test);
    mixer.sync(frame, true);
    mixer.sync({ ...frame, rate: 1 }, true);
    seek(1.3);
    const reload = test.mock.method(movie, "load", () => { throw new DOMException("Unavailable"); });
    try {
        next()(1.333);
        test.mock.timers.tick(300);
        assert.equal(reload.mock.callCount(), 1);
        assert.equal(requests.size, 0);
        assert.equal(movie.hidden, true);
        assert.match(elements.notice.textContent, /Video unavailable/);
    } finally {
        reload.mock.restore();
    }
});

test("a second picture after a rate change cannot overtake playback or reopen a closed movie", async (test) => {
    test.mock.method(performance, "now", () => 0);
    const { mixer, seek, next, requests } = await presented(test);
    mixer.sync(frame, true);
    mixer.sync({ ...frame, rate: 1 }, true);
    seek(1.3);
    next()(1.3);
    const previous = next();
    mixer.sync({ ...frame, visual: 2.2 }, true);
    previous(1.333);
    test.mock.timers.tick(300);
    assert.equal(movie.currentTime, 2.2);
    assert.equal(movie.paused, false);
    seek(1.3);
    mixer.clear();
    test.mock.timers.tick(300);
    assert.equal(movie.hasAttribute("src"), false);
    assert.equal(movie.currentTime, 0);
    assert.equal(requests.size, 0);
});

test("a future frame after seeking is retried once and old callbacks cannot replace a new seek", async (test) => {
    const { seek, next, requests } = await presented(test);
    seek(1.3);
    next()(2.5);
    assert.equal(movie.hidden, true);
    const first = next();
    seek(3.65);
    first(1.3);
    assert.equal(movie.currentTime, 3.65);
    assert.equal(movie.hidden, true);
    next()(4.2);
    next()(4.2);
    assert.equal(requests.size, 0);
    assert.equal(movie.currentTime, 3.65);
});

test("a suppressed frame callback cannot hide paused video forever or survive closing the preview", async (test) => {
    const { mixer, seek, requests } = await presented(test);
    seek(1.3);
    test.mock.timers.tick(500);
    assert.equal(movie.hidden, false);
    assert.equal(requests.size, 0);
    seek(0.5);
    assert.equal(requests.size, 1);
    mixer.clear();
    assert.equal(requests.size, 0);
    test.mock.timers.tick(500);
    assert.equal(movie.hidden, true);
});

test("going back into pre-roll supersedes an unpresented paused picture", async (test) => {
    const { seek, requests } = await presented(test);
    seek(1.3);
    const delayed = requests.values().next().value;
    seek(-0.5);
    assert.equal(requests.size, 0);
    delayed(0, { mediaTime: 2.5 });
    assert.equal(movie.currentTime, 0);
    assert.equal(movie.hidden, true);
});

test("a decoder rejecting the corrective seek falls back to the still image", async (test) => {
    const { seek, next, requests } = await presented(test);
    seek(1.3);
    const original = Object.getOwnPropertyDescriptor(movie, "currentTime");
    Object.defineProperty(movie, "currentTime", {
        configurable: true,
        get: () => 1.3,
        set() { throw new DOMException("Seek unavailable", "InvalidStateError"); },
    });
    try {
        next()(2.5);
        assert.equal(requests.size, 0);
        assert.equal(movie.hidden, true);
        assert.match(elements.notice.textContent, /Video unavailable/);
    } finally {
        Object.defineProperty(movie, "currentTime", original);
    }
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
