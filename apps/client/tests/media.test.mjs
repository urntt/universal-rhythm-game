import assert from "node:assert/strict";
import test from "node:test";

class Track {
    currentTime = 0;
    duration = NaN;
    paused = true;
    readyState = 3;
    removeAttribute(key) { delete this[key]; }
    hasAttribute(key) { return key in this; }
    pause() { this.paused = true; }
    play() { this.paused = false; return Promise.resolve(); }
    load() { this.duration = NaN; this.currentTime = 0; }
}

const tones = [];
class Audio {
    currentTime = 2;
    createOscillator() {
        const source = {
            frequency: { setValueAtTime() {}, exponentialRampToValueAtTime() {} },
            connect: (node) => node,
            start(when) { tones.push({ when, source }); },
            stop(when) { this.stopAt = when; },
        };
        return source;
    }
    createGain() {
        return {
            gain: { setValueAtTime() {}, linearRampToValueAtTime() {}, exponentialRampToValueAtTime() {} },
            connect() {},
        };
    }
}

const music = new Track();
const movie = new Track();
const elements = { music, movie, illustration: new Track(), cover: new Track(), notice: {} };
globalThis.HTMLMediaElement = Track;
globalThis.document = { documentElement: { lang: "en" }, getElementById: (id) => elements[id] };
globalThis.window = globalThis;
globalThis.AudioContext = Audio;
const { Mixer } = await import("../web/media.mjs");
const prefs = { music: 70, hits: 20, guide: 0, pitch: true };
const frame = { playing: true, position: 5.25, at: 5.25, visual: 5.5, auto: true, rate: 2, end: 12, laps: 0 };

test("metadata arriving after a paused seek immediately positions the video", (test) => {
    test.mock.method(globalThis, "setTimeout", () => 0);
    const mixer = new Mixer(prefs);
    mixer.load({ media: { video: "clip.mp4" } }, { video: new Uint8Array(10) });
    mixer.sync({ ...frame, playing: false, visual: frame.at }, true);
    movie.duration = 10;
    movie.onloadedmetadata?.();
    assert.equal(movie.currentTime, frame.position);
    assert.equal(movie.paused, true);
    mixer.clear();
});

test("the video follows the corrected stage, music follows the uncorrected transport", () => {
    const mixer = new Mixer(prefs);
    mixer.clear();
    for (const track of [movie, music]) {
        track.src = "preview";
        track.duration = 10;
    }
    mixer.sync(frame, true);
    assert.equal(movie.currentTime, 5.5);
    assert.equal(music.currentTime, 5.25);
    assert.equal(mixer.audible(), 5.25);
    music.seeking = true;
    assert.equal(mixer.audible(), undefined);
    music.seeking = false;
    mixer.sync({ ...frame, position: -0.5, visual: -0.25 });
    assert.equal(music.currentTime, 0);
    assert.equal(movie.currentTime, 0);
    assert.equal(mixer.audible(), undefined);
    mixer.clear();
});

test("a forced seek and a loop cannot queue tones from just before A or at B", () => {
    tones.length = 0;
    const mixer = new Mixer(prefs);
    mixer.clear();
    mixer.unlock();
    const state = { ...frame, loop: [5.25, 5.375] };
    const notes = [[5.24], [5.25], [5.25], [5.3125], [5.375]];
    mixer.sync(state, true);
    mixer.cues(state, notes);
    mixer.cues(state, notes);
    assert.deepEqual(tones.map(({ when }) => when), [2, 2.03125]);
    const back = { ...state, position: 5.26, at: 5.26, laps: 1 };
    mixer.sync(back);
    assert.equal(tones[1].source.stopAt, undefined);
    mixer.cues(back, notes);
    assert.equal(tones.length, 4);
    mixer.pause();
    assert.ok(tones.every(({ source }) => source.stopAt === undefined));
    mixer.clear();
});

test("an audio resync discards scheduled tones and realigns a drift under one video frame", () => {
    tones.length = 0;
    const mixer = new Mixer(prefs);
    mixer.clear();
    mixer.unlock();
    music.src = "test";
    music.duration = 10;
    mixer.sync(frame, true);
    mixer.cues(frame, [[5.30]]);
    music.currentTime = 5.24;
    mixer.sync({ ...frame, resync: true });
    assert.equal(music.currentTime, 5.25);
    assert.equal(tones[0].source.stopAt, undefined);
    mixer.clear();
});

function calibrationAudio(test, extra = {}) {
    const audio = Object.assign(new Audio(), { state: "running", baseLatency: 0.01, outputLatency: 0.05 }, extra);
    test.mock.method(globalThis, "AudioContext", function () { return audio; });
    tones.length = 0;
    return audio;
}

test("calibration follows fresh output samples, compensates stale readings and stops on blur", async (test) => {
    let now = 2000;
    test.mock.method(performance, "now", () => now);
    const audio = calibrationAudio(test);
    const mixer = new Mixer({ ...prefs, guide: 0, hits: 0 });
    const trial = new AbortController();
    const elapsed = await mixer.calibration([0.9, 1.5, 2.1], trial.signal);
    assert.deepEqual(tones.map(({ when }) => when), [2.9, 3.5, 4.1]);
    assert.equal(elapsed(), 0);
    mixer.sync({ ...frame, playing: false });
    mixer.volume();
    assert.ok(tones.every(({ source }) => source.stopAt > 2));
    audio.currentTime = 3;
    now += 1000;
    assert.ok(Math.abs(elapsed() - 0.94) < 1e-9);
    audio.getOutputTimestamp = () => ({ contextTime: 2.94, performanceTime: 2960 });
    assert.ok(Math.abs(elapsed() - 0.98) < 1e-9);
    audio.currentTime = 3.01;
    audio.getOutputTimestamp = () => ({ contextTime: 2.8, performanceTime: 3000 });
    assert.ok(Math.abs(elapsed() - 0.98) < 1e-9);
    audio.currentTime = 3.4;
    now += 400;
    assert.ok(Math.abs(elapsed() - 1.34) < 1e-9);
    audio.getOutputTimestamp = () => ({ contextTime: 12.5, performanceTime: now });
    assert.ok(Math.abs(elapsed() - 1.34) < 1e-9);
    now += 1001;
    assert.throws(elapsed, /interrupted/);
    audio.currentTime += 1;
    audio.state = "suspended";
    assert.throws(elapsed, /interrupted/);
    trial.abort();
    assert.ok(tones.every(({ source }) => source.stopAt === undefined));
});

test("calibration honors mute and cancellation while waiting for AudioContext resume", async (test) => {
    let resume;
    calibrationAudio(test, {
        state: "suspended",
        resume() {
            this.state = "running";
            return new Promise((resolve) => { resume = resolve; });
        },
    });
    const trial = new AbortController();
    await assert.rejects(new Mixer({ ...prefs, music: 0 }).calibration([1], trial.signal), /Music/);
    const waiting = new Mixer(prefs).calibration([1], trial.signal);
    trial.abort();
    resume();
    await assert.rejects(waiting, { name: "AbortError" });
    assert.equal(tones.length, 0);
});

test("a failed tone schedule cancels already queued beats", async (test) => {
    const audio = calibrationAudio(test);
    const oscillator = audio.createOscillator;
    audio.createOscillator = () => {
        if (tones.length) throw new Error("audio allocation failed");
        return oscillator();
    };
    await assert.rejects(new Mixer(prefs).calibration([1, 2], new AbortController().signal), /allocation/);
    assert.equal(tones.length, 1);
    assert.equal(tones[0].source.stopAt, undefined);
});

function videoTest(test, options = {}) {
    test.mock.method(globalThis, "setTimeout", () => 0);
    const mixer = new Mixer({ ...prefs, brightness: 18, video: true, ...options });
    const media = { video: "clip.mp4", illustration: "cover.png" };
    mixer.load({ media }, { video: new Uint8Array(10), illustration: new Uint8Array(10) });
    test.after(() => mixer.clear());
    return mixer;
}

test("pre-roll, late data and pending seeks show the cover until the requested frame arrives", (test) => {
    const mixer = videoTest(test);
    const cover = elements.illustration;
    assert.equal(movie.hidden, true);
    movie.duration = 10;
    mixer.sync({ ...frame, visual: -0.1 });
    assert.equal(movie.hidden, true);
    assert.equal(cover.hidden, false);
    movie.readyState = 1;
    mixer.sync(frame, true);
    assert.equal(movie.hidden, true);
    movie.readyState = 2;
    movie.onloadeddata?.();
    assert.equal(movie.hidden, false);
    assert.equal(cover.hidden, true);
    movie.seeking = true;
    mixer.sync({ ...frame, visual: 2, playing: false }, true);
    assert.equal(movie.hidden, true);
    movie.seeking = false;
    movie.onseeked?.();
    assert.equal(movie.hidden, false);
    assert.equal(movie.currentTime, 2);
    mixer.sync({ ...frame, visual: 11 });
    assert.equal(movie.currentTime, 10);
    assert.equal(movie.hidden, false);
    assert.equal(movie.paused, true);
    mixer.sync({ ...frame, visual: -1 });
    assert.equal(movie.hidden, true);
    assert.equal(cover.hidden, false);
});

test("local video switch and zero brightness detach the decoder, then restore the latest frame", (test) => {
    const mixer = videoTest(test, { video: false });
    assert.equal(movie.hasAttribute("src"), false);
    assert.equal(elements.illustration.hidden, false);
    mixer.sync(frame);
    mixer.prefs.video = true;
    mixer.volume();
    assert.ok(movie.src);
    movie.duration = 10;
    movie.onloadedmetadata?.();
    assert.equal(movie.currentTime, frame.visual);
    assert.equal(movie.hidden, false);
    mixer.prefs.brightness = 0;
    mixer.volume();
    assert.equal(movie.paused, true);
    assert.equal(movie.hidden, true);
    assert.equal(movie.hasAttribute("src"), false);
    mixer.sync({ ...frame, playing: false, visual: 2.75 });
    mixer.prefs.brightness = 10;
    mixer.volume();
    movie.duration = 10;
    movie.onloadedmetadata?.();
    assert.equal(movie.currentTime, 2.75);
    assert.equal(movie.paused, true);
    assert.equal(movie.hidden, false);
});

test("a rejected movie leaves the cover and soundtrack available", async (test) => {
    const mixer = videoTest(test);
    music.src = "audio";
    music.duration = movie.duration = 10;
    test.mock.method(movie, "play", () => Promise.reject(new Error("video rejected")));
    mixer.sync(frame, true);
    await Promise.resolve();
    assert.equal(movie.hidden, true);
    assert.equal(elements.illustration.hidden, false);
    assert.equal(mixer.audible(), frame.position);
    assert.match(elements.notice.textContent, /video/i);
});

test("a synchronous video error does not interrupt music or the render loop", (test) => {
    const mixer = videoTest(test);
    music.src = "audio";
    music.duration = movie.duration = 10;
    test.mock.method(movie, "play", () => { throw new Error("unsupported"); });
    assert.doesNotThrow(() => mixer.sync(frame, true));
    assert.equal(movie.hidden, true);
    assert.equal(elements.illustration.hidden, false);
    assert.equal(mixer.audible(), frame.position);
});

test("a slow rejection after changing the video setting cannot hide a fresh stream", async (test) => {
    const mixer = videoTest(test);
    movie.duration = 10;
    let fail;
    test.mock.method(movie, "play", () => new Promise((_, reject) => { fail = reject; }), { times: 1 });
    mixer.sync(frame, true);
    mixer.prefs.video = false;
    mixer.volume();
    mixer.prefs.video = true;
    mixer.volume();
    movie.duration = 10;
    movie.onloadedmetadata?.();
    fail(new Error("old request"));
    await Promise.resolve();
    assert.equal(movie.hidden, false);
    assert.equal(elements.illustration.hidden, true);
});
