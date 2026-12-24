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
