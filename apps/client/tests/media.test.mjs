import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { Audio, elements, frame, movie, music, prefs, resetMedia, tones, tonePeak } from "./media-fixture.mjs";

const { Mixer, mediaBlob } = await import("../web/media.mjs");
const { LAST_FRAME_INSET } = await import("../web/video-sync.mjs");
const { temporaryPcm } = await import("../web/pcm.mjs");

test.beforeEach(resetMedia);

function mediaTest(test) {
    test.mock.method(globalThis, "setTimeout", () => 0);
    const mixer = new Mixer(prefs);
    const ready = Promise.withResolvers();
    globalThis.OfflineAudioContext = class {
        decodeAudioData() { return ready.promise; }
    };
    test.after(() => {
        mixer.clear();
        delete music.error;
        document.documentElement.lang = "en";
        delete globalThis.OfflineAudioContext;
    });
    return { mixer, ready };
}

test("local audio and video use response bodies without fetching or including neighboring bytes", async (test) => {
    const network = test.mock.method(globalThis, "fetch", () => { throw Error("unexpected network request"); });
    const read = test.mock.method(Response.prototype, "blob");
    const bytes = new Uint8Array([0, 1, 2, 3]).subarray(1, 3);
    for (const [name, type] of [["a.OGG", "audio/ogg"], ["b.webm", "video/webm"]]) {
        const blob = await mediaBlob(name, bytes);
        assert.equal(blob.type, type);
        assert.deepEqual(new Uint8Array(await blob.arrayBuffer()), bytes);
    }
    assert.equal((await mediaBlob("cover.png", bytes)).type, "image/png");
    assert.equal(read.mock.callCount(), 2);
    assert.equal(network.mock.callCount(), 0);
});

test("a stalled local response falls back to the selected bytes and never replaces them later", async (test) => {
    const { mixer } = mediaTest(test);
    const request = Promise.withResolvers();
    test.mock.method(Response.prototype, "blob", () => request.promise, { times: 1 });
    const create = test.mock.method(URL, "createObjectURL");
    const musicBytes = new Uint8Array([12, 27, 65, 84]).subarray(1, 3);
    const load = mixer.load({ media: { music: "name.wav" } }, { music: musicBytes });
    const deadline = setTimeout.mock.calls.at(-1);
    assert.ok(deadline && deadline.arguments[1] > 0 && deadline.arguments[1] < 3000);
    deadline.arguments[0]();
    await load;
    assert.equal(create.mock.callCount(), 1);
    const blob = create.mock.calls[0].arguments[0];
    assert.equal(blob.type, "audio/wav");
    assert.deepEqual(new Uint8Array(await blob.arrayBuffer()), musicBytes);
    const url = music.src;
    request.reject(Error("late read failed"));
    await new Promise(setImmediate);
    assert.equal(music.src, url);
    assert.equal(create.mock.callCount(), 1);
    assert.equal(elements.notice.hidden, true);
});

test("late media results cannot attach to or report errors on a newer chart", async (test) => {
    const { mixer } = mediaTest(test);
    const bytes = new Uint8Array(4);
    const create = test.mock.method(URL, "createObjectURL");
    for (const failed of [false, true]) {
        const response = Promise.withResolvers();
        const read = test.mock.method(Response.prototype, "blob", () => response.promise, { times: 1 });
        const pending = mixer.load({ media: { music: "old.ogg", video: "old.webm" } }, { music: bytes, video: bytes });
        assert.equal(read.mock.callCount(), 1);
        assert.equal(music.hasAttribute("src"), false);
        await mixer.load({ media: { music: "next.wav" } }, { music: bytes });
        const current = music.src;
        const count = create.mock.callCount();
        if (failed) response.reject(Error("old resource failed"));
        else response.resolve(new Blob([bytes]));
        await pending;
        assert.ok(current);
        assert.equal(music.src, current);
        assert.equal(movie.hasAttribute("src"), false);
        assert.equal(create.mock.callCount(), count);
        assert.equal(elements.notice.hidden, true);
    }
});

test("waveform decoding waits for the media stream to open, even across an early selection", async (test) => {
    const { mixer, ready } = mediaTest(test);
    const decode = test.mock.method(OfflineAudioContext.prototype, "decodeAudioData");
    const media = { music: "song.ogg" };
    const durations = [], peaks = [];
    music.readyState = 0;
    test.after(() => { music.readyState = 3; });
    await mixer.load({ media }, { music: new Uint8Array(17) }, () => assert.fail("stale metadata"), () => {});
    assert.equal(decode.mock.callCount(), 0);
    const stale = music.onloadedmetadata;
    await mixer.load({ media }, {}, (v) => durations.push(v), (v) => peaks.push(v), ["music"]);
    music.readyState = 1;
    music.duration = 163.3674375;
    stale();
    assert.equal(decode.mock.callCount(), 0);
    music.onloadedmetadata();
    assert.equal(decode.mock.callCount(), 1);
    assert.equal(decode.mock.calls[0].arguments[0].byteLength, 17);
    assert.deepEqual(durations, [163.3674375]);
    ready.resolve({ numberOfChannels: 1, getChannelData: () => [0.3], duration: 163.3675 });
    await new Promise(setImmediate);
    assert.equal(peaks.length, 1);
});

test("a late duration without a second media event extends a short chart exactly once", async (test) => {
    const { mixer, ready } = mediaTest(test);
    const durations = [], peaks = [];
    const receive = (v) => durations.push(v);
    await mixer.load({ media: { music: "no-index.mp3" } }, { music: new Uint8Array(9) },
        receive, (data) => peaks.push(data));
    music.duration = 0;
    music.onloadedmetadata();
    music.onloadeddata?.();
    music.oncanplay?.();
    assert.deepEqual(durations, []);
    ready.resolve({ numberOfChannels: 1, getChannelData: () => [1], duration: 4.049 });
    await new Promise(setImmediate);
    assert.equal(peaks.length, 1);
    const pending = setTimeout.mock.calls.at(-1).arguments[0];
    music.duration = 4.049;
    pending();
    assert.deepEqual(durations, [4.049]);
    music.ondurationchange();
    music.oncanplay();
    assert.deepEqual(durations, [4.049]);
    music.duration = 4.5;
    music.ondurationchange();
    assert.deepEqual(durations, [4.049, 4.5]);
    assert.equal(peaks.length, 1);
});

test("an unknown duration stops polling at the startup deadline but still accepts media events", async (test) => {
    const { mixer } = mediaTest(test);
    let now = 0;
    test.mock.method(performance, "now", () => now);
    const durations = [];
    await mixer.load({ media: { music: "unknown.mp3" } }, { music: new Uint8Array(9) },
        (v) => durations.push(v), () => {});
    music.duration = NaN;
    music.onloadedmetadata();
    const timeouts = setTimeout.mock;
    const before = timeouts.callCount();
    const [check, delay] = timeouts.calls.at(-1).arguments;
    now = delay;
    check();
    assert.ok(timeouts.calls.at(-1).arguments[1] > delay);
    now = 3000;
    check();
    music.oncanplay();
    assert.equal(timeouts.callCount(), before + 1);
    assert.deepEqual(durations, []);
    music.duration = 12;
    music.onplaying();
    assert.deepEqual(durations, [12]);
    music.error = { code: 3 };
    music.onerror();
    music.duration = 14;
    delete music.error;
    check();
    assert.deepEqual(durations, [12]);
});

test("a pending duration cannot update the old difficulty or revive a cleared song", async (test) => {
    const { mixer } = mediaTest(test);
    const info = { media: { music: "no-index.mp3" } };
    const received = [];
    await mixer.load(info, { music: new Uint8Array(9) }, () => assert.fail("old chart"), () => {});
    music.duration = Infinity;
    music.onloadedmetadata();
    const previous = music.ondurationchange;
    const poll = setTimeout.mock.calls.at(-1).arguments[0];
    await mixer.load(info, {}, (v) => received.push(v), () => {}, ["music"]);
    const latest = music.oncanplay;
    music.duration = 10;
    previous();
    poll();
    assert.deepEqual(received, []);
    latest();
    assert.deepEqual(received, [10]);
    mixer.clear();
    music.duration = 12;
    latest();
    assert.deepEqual(received, [10]);
    assert.equal(music.ondurationchange, null);
});

test("waveform peaks stop at the media end without stretching or including the cut tail", async (test) => {
    const { mixer, ready } = mediaTest(test);
    const media = { music: "cut.m4a" };
    const info = { media, musicEnd: 2.6 };
    const durations = [], peaks = [];
    const receive = (v) => peaks.push(v);
    const duration = (v) => durations.push(v);
    const previous = music.duration;
    test.after(() => { music.duration = previous; });
    await mixer.load(info, { music: new Uint8Array(4) }, duration, receive);
    music.duration = 2.6;
    music.onloadedmetadata();
    // Firefox's Web Audio decoder can return all samples after the edit
    // start, including a section the media element never plays.
    const left = new Float32Array(34_000), right = left.slice();
    left[4_000] = 0.5;
    right[14_000] = -0.25;
    left[25_999] = 0.75;
    right[26_000] = 1;
    right[31_000] = 1;
    ready.resolve({
        duration: 3.4, sampleRate: 10_000, numberOfChannels: 2,
        getChannelData: (channel) => channel ? right : left,
    });
    await new Promise(setImmediate);
    const [data] = peaks;
    assert.equal(data.duration, 2.6);
    assert.equal(data.peaks[Math.floor(0.4 / 2.6 * data.peaks.length)], 0.5);
    assert.equal(data.peaks[Math.floor(1.4 / 2.6 * data.peaks.length)], 0.25);
    assert.equal(data.peaks.at(-1), 0.75);
    assert.equal(Math.max(...data.peaks), 0.75);
    // The media element can extend its duration while playing the discarded tail.
    music.duration = 3.4;
    music.ondurationchange();
    assert.deepEqual(durations, [2.6]);
    mixer.sync({ ...frame, position: 2.5 }, true);
    assert.equal(music.paused, false);
    music.currentTime = 2.61;
    assert.equal(mixer.audible(), undefined);
    mixer.sync({ ...frame, position: 2.6 });
    assert.equal(music.paused, true);
    mixer.sync({ ...frame, position: 2.9 }, true);
    assert.equal(music.paused, true);
    mixer.sync({ ...frame, position: 1.4 }, true);
    assert.equal(music.paused, false);
    assert.equal(music.currentTime, 1.4);
    await mixer.load(info, {}, duration, receive, ["music"]);
    assert.deepEqual(durations, [2.6, 2.6]);
    assert.equal(peaks[1], data);
});

test("temporary PCM clips a declared edit without bypassing the full decode budget", async (test) => {
    const { ready } = mediaTest(test);
    const decode = test.mock.method(OfflineAudioContext.prototype, "decodeAudioData");
    const analysis = { duration: 2 / 48000, channels: 2, end: 2 / 48000, decodedDuration: 3600 };
    const run = () => temporaryPcm(new Uint8Array(8), analysis, () => true);
    assert.equal(await run(), undefined);
    assert.equal(decode.mock.callCount(), 0);
    analysis.decodedDuration = 3 / 48000;
    ready.resolve(samples);
    const bytes = new DataView((await run()).buffer);
    assert.equal(bytes.byteLength, 52);
    assert.equal(bytes.getUint32(40, true), 8);
    assert.deepEqual(Array.from({ length: 4 }, (_, i) => bytes.getInt16(44 + 2 * i, true)),
        [32767, -32768, -16384, 8192]);
});

test("retaining shared music hands both pending and ready waveform data to the new difficulty", async (test) => {
    const { mixer, ready } = mediaTest(test);
    const decode = test.mock.method(OfflineAudioContext.prototype, "decodeAudioData");
    const release = test.mock.method(URL, "revokeObjectURL");
    const manifest = { music: "track.ogg", illustration: "bg.png", video: "pv.mp4" };
    const data = new Uint8Array(4);
    const durations = [], peaks = [];
    await mixer.load({ media: manifest }, { music: data, illustration: data, video: data },
        (v) => durations.push(["first", v]), (v) => peaks.push(["first", v]));
    const [track, artwork, clip] = [music.src, elements.cover.src, movie.src];
    music.duration = 120;
    movie.duration = 90;
    music.onloadedmetadata();
    assert.equal(decode.mock.callCount(), 1);
    mixer.sync(frame, true);
    assert.deepEqual(mixer.reusable, manifest);
    await mixer.load({ media: manifest }, {}, (v) => durations.push(["second", v]),
        (v) => peaks.push(["second", v]), Object.keys(manifest));
    assert.deepEqual(durations, [["first", 120], ["second", 120]]);
    assert.equal(music.paused && movie.paused, true);
    assert.deepEqual([music.src, elements.cover.src, movie.src], [track, artwork, clip]);
    assert.equal(release.mock.callCount(), 0);
    ready.resolve({ numberOfChannels: 1, getChannelData: () => [0.5], duration: 120 });
    await new Promise(setImmediate);
    assert.equal(peaks.length, 1);
    assert.equal(peaks[0][0], "second");
    assert.equal(peaks[0][1].peaks[0], 0.5);
    const changed = { music: "track.ogg", illustration: "next.png" };
    await mixer.load({ media: changed }, { illustration: data }, (v) => durations.push(["third", v]),
        (v) => peaks.push(["third", v]), ["music"]);
    assert.equal(music.src, track);
    assert.notEqual(elements.cover.src, artwork);
    assert.equal(movie.hasAttribute("src"), false);
    assert.equal(release.mock.callCount(), 2);
    assert.equal(decode.mock.callCount(), 1);
    assert.equal(peaks[1][0], "third");
    assert.equal(peaks[1][1], peaks[0][1]);
    assert.deepEqual(durations[2], ["third", 120]);
    music.onerror();
    assert.deepEqual(mixer.reusable, { illustration: "next.png" });
    await mixer.load({ media: changed }, { music: data, illustration: data }, () => {}, () => {});
    assert.notEqual(music.src, track);
    music.duration = 121;
    music.onloadedmetadata();
    assert.equal(decode.mock.callCount(), 2);
    assert.equal(release.mock.callCount(), 4);
    assert.equal(elements.notice.hidden, true);
});

function recoveredMusic(test, retry) {
    const { mixer, ready } = mediaTest(test);
    const create = test.mock.method(URL, "createObjectURL");
    const revoke = test.mock.method(URL, "revokeObjectURL");
    const decodes = [];
    globalThis.OfflineAudioContext = class {
        constructor(_, __, rate) { this.rate = rate; }
        decodeAudioData() {
            decodes.push(this.rate);
            return this.rate === 12000 ? ready.promise : retry;
        }
    };
    const begin = async () => {
        await mixer.load({ media: { music: "private.ogg" } }, { music: new Uint8Array(9) }, () => {}, () => {});
        music.error = { code: 4 };
        music.onerror();
        return music.src;
    };
    return { begin, mixer, ready, create, revoke, decodes };
}

const samples = {
    numberOfChannels: 2, sampleRate: 48000, length: 3, duration: 3 / 48000,
    getChannelData: (channel) => channel ? [-1, 0.25, 1.5] : [1, -0.5, 0],
};

test("a rejected stream can recover as bounded local PCM once and then fails closed", async (test) => {
    const { begin, mixer, ready, create, revoke, decodes } = recoveredMusic(test, Promise.resolve(samples));
    const original = await begin();
    ready.resolve(samples);
    await new Promise(setImmediate);
    assert.deepEqual(decodes, [12000, 48000]);
    assert.equal(create.mock.callCount(), 2);
    assert.notEqual(music.src, original);
    assert.equal(music.preload, "metadata");
    assert.equal(revoke.mock.calls[0].arguments[0], original);
    const copy = create.mock.calls[1].arguments[0];
    assert.equal(copy.type, "audio/wav");
    const bytes = new DataView(await copy.arrayBuffer());
    const word = (at) => new TextDecoder().decode(new Uint8Array(bytes.buffer, at, 4));
    assert.deepEqual([word(0), word(8), word(12), word(36)], ["RIFF", "WAVE", "fmt ", "data"]);
    assert.equal(bytes.getUint32(4, true) + 8, bytes.byteLength);
    assert.equal(bytes.getUint16(20, true), 1);
    assert.equal(bytes.getUint16(22, true), 2);
    assert.equal(bytes.getUint32(24, true), 48000);
    assert.equal(bytes.getUint32(28, true), 192000);
    assert.equal(bytes.getUint16(32, true), 4);
    assert.equal(bytes.getUint16(34, true), 16);
    assert.equal(bytes.getUint32(40, true), 12);
    assert.deepEqual(Array.from({ length: 6 }, (_, i) => bytes.getInt16(44 + 2 * i, true)),
        [32767, -32768, -16384, 8192, 0, 32767]);
    music.duration = 20;
    music.error = null;
    music.onloadedmetadata();
    assert.match(elements.notice.textContent, /temporary/i);
    assert.doesNotMatch(elements.notice.textContent, /silent|private/i);
    mixer.sync(frame, true);
    assert.equal(mixer.audible(), frame.position);
    music.error = { code: 3 };
    music.onerror();
    await new Promise(setImmediate);
    assert.equal(create.mock.callCount(), 2);
    assert.match(elements.notice.textContent, /chart preview/i);
    assert.doesNotMatch(elements.notice.textContent, /temporary/i);
    assert.equal(mixer.audible(), undefined);
    assert.deepEqual(mixer.reusable, {});
});

async function loadingMusic(test) {
    const state = recoveredMusic(test, Promise.resolve(samples));
    const { mixer } = state;
    const media = { music: "private.ogg" };
    const durations = [];
    const open = (keep) => mixer.load({ media }, keep ? {} : { music: new Uint8Array(9) },
        (value) => durations.push(value), () => {}, keep ? ["music"] : []);
    await open(false);
    const reload = test.mock.method(music, "load");
    Object.assign(music, { currentSrc: music.src, readyState: 0, networkState: 2 });
    test.after(() => {
        delete music.currentSrc;
        delete music.networkState;
        music.readyState = 3;
    });
    return { ...state, open, durations, reload };
}

test("a stalled local header retries the same URL once before decoding the waveform", async (test) => {
    const { mixer, durations, reload, decodes, create, ready } = await loadingMusic(test);
    const original = music.src;
    music.onstalled?.();
    assert.equal(reload.mock.callCount(), 1);
    assert.equal(music.src, original);
    assert.deepEqual(decodes, []);
    music.readyState = 1;
    music.duration = 20;
    music.onloadedmetadata();
    music.onstalled?.();
    music.readyState = 0;
    music.onstalled?.();
    ready.resolve(samples);
    await new Promise(setImmediate);
    assert.deepEqual(durations, [20]);
    assert.deepEqual(decodes, [12000]);
    assert.equal(create.mock.callCount(), 1);
    assert.equal(reload.mock.callCount(), 1);
    assert.deepEqual(mixer.reusable, { music: "private.ogg" });
    assert.equal(elements.notice.hidden, true);
});

test("a late, aborted or inactive stall cannot restart another chart or a playing decoder", async (test) => {
    const { mixer, open, reload, decodes } = await loadingMusic(test);
    const first = music.onstalled;
    await open(false);
    const afterChange = reload.mock.callCount();
    music.onstalled?.();
    music.currentSrc = music.src;
    first?.();
    for (const [key, value] of Object.entries({
        readyState: 1, paused: false, networkState: 1, error: { code: 1 }, src: "other",
    })) {
        const previous = music[key];
        music[key] = value;
        music.onstalled?.();
        music[key] = previous;
    }
    assert.equal(reload.mock.callCount(), afterChange);
    music.onstalled?.();
    assert.equal(reload.mock.callCount(), afterChange + 1);
    const last = music.onstalled;
    mixer.clear();
    last?.();
    assert.equal(music.onstalled, null);
    assert.deepEqual(decodes, []);
});

test("shared difficulties bound retries for the original and for its temporary WAV", async (test) => {
    const { mixer, open, reload, decodes, create, ready } = await loadingMusic(test);
    const first = music.onstalled;
    music.onstalled?.();
    await open(true);
    first?.();
    assert.deepEqual(decodes, []);
    assert.equal(reload.mock.callCount(), 1);
    music.onstalled?.();
    music.onstalled?.();
    assert.deepEqual(decodes, [12000]);
    assert.equal(music.hasAttribute("src"), false);
    ready.resolve(samples);
    await new Promise(setImmediate);
    assert.equal(create.mock.callCount(), 2);
    assert.notEqual(music.currentSrc, music.src);
    music.onstalled?.();
    music.currentSrc = music.src;
    const before = reload.mock.callCount();
    music.onstalled?.();
    assert.equal(reload.mock.callCount(), before + 1);
    assert.equal(elements.notice.hidden, true);
    music.onstalled?.();
    music.onstalled?.();
    assert.match(elements.notice.textContent, /chart preview/i);
    assert.deepEqual(mixer.reusable, {});
    assert.deepEqual(decodes, [12000, 48000]);
    assert.equal(create.mock.callCount(), 2);
});

test("an over-budget track stays silent without a second full-rate decode", async (test) => {
    const { begin, ready, create, decodes } = recoveredMusic(test);
    await begin();
    ready.resolve({ ...samples, duration: 3600 });
    await new Promise(setImmediate);
    assert.deepEqual(decodes, [12000]);
    assert.equal(create.mock.callCount(), 1);
    assert.match(elements.notice.textContent, /chart preview/i);
});

test("a slow decode reports progress only while the same recovery is pending", async (test) => {
    const { begin, mixer, ready } = recoveredMusic(test, Promise.resolve(samples));
    await begin();
    const notify = setTimeout.mock.calls.at(-1).arguments[0];
    assert.equal(elements.notice.hidden, true);
    notify();
    assert.match(elements.notice.textContent, /preparing/i);
    ready.resolve(samples);
    await new Promise(setImmediate);
    music.error = null;
    music.duration = 2;
    music.onloadedmetadata();
    notify();
    assert.doesNotMatch(elements.notice.textContent, /preparing/i);
    assert.match(elements.notice.textContent, /temporary/i);
    mixer.clear();
    notify();
    assert.equal(elements.notice.hidden, true);
});

test("recovery checks both the estimated size and the full-rate decode before reading samples", async (test) => {
    const { ready } = mediaTest(test);
    const decode = test.mock.method(OfflineAudioContext.prototype, "decodeAudioData");
    const run = (options = {}) => temporaryPcm(new Uint8Array(9), { duration: 5, channels: 2, ...options }, () => true);
    for (const duration of [0, -1, NaN, Infinity, (64 * 1024 * 1024 - 40) / (4 * 48000)]) {
        assert.equal(await run({ duration }), undefined);
    }
    assert.equal(await run({ channels: 3 }), undefined);
    assert.equal(decode.mock.callCount(), 0);
    const decoded = {};
    ready.resolve(decoded);
    for (const props of [{ length: 16777216 }, { sampleRate: 44100 }, { numberOfChannels: 1 }]) {
        Object.assign(decoded, samples, props, { getChannelData: () => assert.fail("invalid data accessed") });
        assert.equal(await run(), undefined);
    }
    assert.equal(decode.mock.callCount(), 3);
});

test("a cancelled mono conversion stops between chunks and never returns a truncated file", async (test) => {
    const { ready } = mediaTest(test);
    const length = 70000;
    const data = new Float32Array(length);
    data[length - 1] = 0.25;
    ready.resolve({ numberOfChannels: 1, sampleRate: 48000, length, getChannelData: () => data });
    const options = { duration: length / 48000, channels: 1 };
    let current = true;
    const scheduler = globalThis.scheduler;
    test.after(() => {
        if (scheduler) globalThis.scheduler = scheduler;
        else delete globalThis.scheduler;
    });
    globalThis.scheduler = { yield: async () => { current = false; } };
    assert.equal(await temporaryPcm(new Uint8Array(5), options, () => current), undefined);
    assert.equal(current, false);
    const output = await temporaryPcm(new Uint8Array(5), options, () => true);
    assert.equal(output.length, 44 + 2 * length);
    const bytes = new DataView(output.buffer);
    assert.equal(bytes.getUint16(22, true), 1);
    assert.equal(bytes.getInt16(output.length - 2, true), 8192);
});

test("a difficulty change during recovery keeps one decoder and only updates the active chart", async (test) => {
    const { begin, mixer, ready, create, decodes } = recoveredMusic(test, Promise.resolve(samples));
    music.readyState = 0;
    test.after(() => { music.readyState = 3; });
    const original = await begin();
    music.onerror();
    const stale = music.onloadedmetadata;
    const durations = [], peaks = [];
    assert.deepEqual(mixer.reusable, { music: "private.ogg" });
    await mixer.load({ media: mixer.reusable }, {}, (v) => durations.push(v), (v) => peaks.push(v), ["music"]);
    ready.resolve(samples);
    await new Promise(setImmediate);
    assert.equal(create.mock.callCount(), 2);
    assert.notEqual(music.src, original);
    assert.equal(peaks.length, 1);
    music.error = null;
    music.duration = 10;
    stale();
    assert.equal(elements.notice.hidden, true);
    music.onloadedmetadata();
    assert.deepEqual(durations, [10]);
    assert.deepEqual(decodes, [12000, 48000]);
    assert.match(elements.notice.textContent, /temporary/i);
});

test("a second decoder failure gives a single localized warning and leaves no reusable stream", async (test) => {
    const pending = Promise.withResolvers();
    const { begin, mixer, ready, create } = recoveredMusic(test, pending.promise);
    document.documentElement.lang = "zh-CN";
    await begin();
    ready.resolve(samples);
    await new Promise(setImmediate);
    pending.reject(Error("private details"));
    await new Promise(setImmediate);
    assert.equal(create.mock.callCount(), 1);
    const load = test.mock.method(music, "load");
    mixer.unlock();
    mixer.sync(frame, true);
    assert.equal(load.mock.callCount(), 0);
    assert.ok(music.paused);
    assert.equal(elements.notice.textContent, "音乐不可用，仍可看谱。");
    assert.deepEqual(mixer.reusable, {});
});

test("an aborted original stream cannot trigger a full-rate decode", async (test) => {
    const { mixer, ready, create, decodes } = recoveredMusic(test, Promise.resolve(samples));
    await mixer.load({ media: { music: "private.ogg" } }, { music: new Uint8Array(9) }, () => {}, () => {});
    music.error = { code: 1 };
    music.onerror();
    ready.resolve(samples);
    await new Promise(setImmediate);
    assert.equal(create.mock.callCount(), 1);
    assert.deepEqual(decodes, [12000]);
    assert.deepEqual(mixer.reusable, {});
});

test("a newer package cancels pending PCM recovery, including a late success", async (test) => {
    const pending = Promise.withResolvers();
    const { begin, mixer, ready, create, decodes } = recoveredMusic(test, pending.promise);
    await begin();
    ready.resolve(samples);
    await new Promise(setImmediate);
    assert.deepEqual(decodes, [12000, 48000]);
    music.error = null;
    await mixer.load({ media: { music: "private.ogg" } }, { music: new Uint8Array(12) });
    const current = music.src;
    pending.resolve(samples);
    await new Promise(setImmediate);
    assert.equal(music.src, current);
    assert.equal(music.preload, "auto");
    assert.equal(create.mock.callCount(), 2);
    assert.equal(elements.notice.hidden, true);
});

test("a failed local response still allows a direct preview", async (test) => {
    test.mock.method(Response.prototype, "blob", async () => { throw Error("failed to read local body"); });
    const bytes = new Uint8Array([5, 8]);
    const blob = await mediaBlob("test.webm", bytes);
    assert.equal(blob.type, "video/webm");
    assert.deepEqual(new Uint8Array(await blob.arrayBuffer()), bytes);
});

test("unreadable local audio keeps the cover and reports the missing soundtrack", async (test) => {
    const { mixer } = mediaTest(test);
    test.mock.method(URL, "createObjectURL", () => { throw Error("private details"); }, { times: 1 });
    const bytes = new Uint8Array(4);
    const media = { music: "private.mp3", illustration: "picture.jpg" };
    await mixer.load({ media }, { music: bytes, illustration: bytes });
    assert.equal(music.hasAttribute("src"), false);
    assert.equal(elements.illustration.hidden, false);
    assert.match(elements.notice.textContent, /chart preview/i);
    assert.doesNotMatch(elements.notice.textContent, /private/i);
});

test("a missing declared cover leaves the selected music available and ignores undeclared video", async (test) => {
    const { mixer } = mediaTest(test);
    const bytes = new Uint8Array(10);
    await mixer.load({ media: { music: "song.ogg", illustration: "private.png" } }, { music: bytes });
    music.duration = 12;
    mixer.sync(frame, true);
    assert.equal(mixer.audible(), frame.position);
    assert.equal(elements.illustration.hidden, true);
    assert.match(elements.notice.textContent, /artwork/i);
    assert.doesNotMatch(elements.notice.textContent, /private|music|video/i);
    const staleDuration = music.onloadedmetadata;
    const staleFailure = music.onerror;
    await mixer.load({ media: { music: "new.ogg" } }, { music: bytes });
    music.duration = 123;
    staleDuration();
    staleFailure();
    assert.equal(elements.notice.hidden, true);
});

test("decoder failures stay grouped for this chart even when waveform analysis fails last", async (test) => {
    const { mixer, ready } = mediaTest(test);
    const data = new Uint8Array(4);
    const media = { music: "private.ogg", video: "private.mp4", illustration: "private.png" };
    await mixer.load({ media }, { music: data, video: data, illustration: data });
    music.onerror();
    movie.onerror();
    elements.illustration.onerror();
    ready.reject(Error("private decoder details"));
    await new Promise(setImmediate);
    const message = elements.notice.textContent;
    for (const part of [/music/i, /chart preview/i, /video/i, /artwork/i]) assert.match(message, part);
    assert.doesNotMatch(message, /private|waveform|silent/i);
    assert.equal(mixer.audible(), undefined);
    assert.equal(movie.hidden, true);
    assert.equal(elements.cover.src, "./icon.svg");
});

test("changing charts clears only media notices and does not seek a new video to an old position", async (test) => {
    const { mixer } = mediaTest(test);
    const { notice } = await import("../web/ui.mjs");
    document.documentElement.lang = "zh-CN";
    await mixer.load({ media: { music: "track.ogg", video: "pv.mp4" } }, {});
    mixer.sync(frame);
    assert.match(elements.notice.textContent, /音乐不可用/);
    assert.match(elements.notice.textContent, /视频/);
    notice("Another action");
    const media = { music: "other.ogg", video: "other.mp4" };
    await mixer.load({ media }, { music: new Uint8Array(1), video: new Uint8Array(1) });
    movie.duration = 20;
    movie.onloadedmetadata();
    assert.equal(movie.currentTime, 0);
    assert.equal(movie.paused, true);
    assert.equal(elements.notice.hidden, false);
    assert.equal(elements.notice.textContent, "Another action");
});

test("metadata arriving after a paused seek immediately positions the video", async (test) => {
    test.mock.method(globalThis, "setTimeout", () => 0);
    const mixer = new Mixer(prefs);
    await mixer.load({ media: { video: "clip.mp4" } }, { video: new Uint8Array(10) });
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

function pendingMusic(test) {
    const mixer = new Mixer(prefs);
    mixer.clear();
    music.src = "test";
    music.duration = 10;
    music.currentTime = 1;
    music.seeking = true;
    test.after(() => {
        music.seeking = false;
        mixer.clear();
    });
    return mixer;
}

test("seeking to the end leaves the paused music decoder reusable for replay", (test) => {
    const mixer = pendingMusic(test);
    music.seeking = false;
    movie.src = "test";
    movie.duration = music.duration;
    mixer.sync(frame, true);
    assert.equal(music.paused, false);
    const end = { ...frame, position: music.duration, visual: movie.duration, playing: false };
    mixer.sync(end, true);
    assert.equal(music.paused, true);
    assert.equal(music.currentTime, frame.position);
    assert.equal(movie.currentTime, movie.duration - LAST_FRAME_INSET);
    mixer.sync({ ...frame, position: 0, visual: 0 }, true);
    assert.equal(mixer.audible(), 0);
    assert.equal(movie.currentTime, 0);
});

test("an accepted media clock can finish native music while a longer chart continues", (test) => {
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const mixer = pendingMusic(test);
    music.seeking = false;
    mixer.sync(frame, true);
    music.currentTime = 9.932;
    const state = { ...frame, position: 10.01, at: 9.932, rate: 1, resync: false };
    mixer.syncFrame(state, mixer.sampleFrame());
    assert.equal(music.paused, false);
    assert.equal(mixer.audible(), 9.932);
    assert.equal(mixer.sampleFrame().audible, undefined, "the chart clock keeps advancing past the music");
    test.mock.timers.tick(10);
    const next = { ...state, position: 10.0125, at: 10.0125 };
    mixer.syncFrame(next, mixer.sampleFrame());
    tones.length = 0;
    mixer.unlock();
    mixer.cues(next, [[10.0625]]);
    assert.equal(tones.length, 1);
    assert.ok(Math.abs(tones[0].when - 2.05) < 1e-9);
    test.mock.timers.tick(57);
    assert.equal(music.paused, false);
    test.mock.timers.tick(3);
    assert.equal(music.paused, true, "a stuck decoder still stops at the original deadline");

    mixer.sync(frame, true);
    music.currentTime = 9.932;
    mixer.syncFrame(state, mixer.sampleFrame());
    mixer.syncFrame({ ...state, position: 10.1, at: 10.1, resync: true }, mixer.sampleFrame());
    assert.equal(music.paused, true);

    for (const change of [{ laps: 1 }, { position: 11, at: 11 }]) {
        mixer.sync(frame, true);
        music.currentTime = 9.99;
        mixer.sync({ ...state, ...change }, true);
        assert.equal(music.paused, true);
    }
});

test("a natural chart end leaves at most one audio block and never pauses a later replay", (test) => {
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const mixer = pendingMusic(test);
    music.seeking = false;
    const ended = { ...frame, playing: false, position: 10, at: 10, end: 10, resync: false };
    for (const rate of [0.5, 1, 2]) {
        mixer.sync({ ...frame, rate }, true);
        music.currentTime = 10 - rate * 0.025;
        mixer.syncFrame({ ...ended, rate }, mixer.sampleFrame());
        test.mock.timers.tick(20);
        assert.equal(music.paused, false, "still draining");
        mixer.syncFrame({ ...ended, rate }, mixer.sampleFrame());
        test.mock.timers.tick(31);
        assert.equal(music.paused, true, "deadline not extended by another draw");
    }
    for (const action of ["seek", "pause", "clear"]) {
        mixer.sync(frame, true);
        music.currentTime = 9.98;
        mixer.syncFrame(ended, mixer.sampleFrame());
        assert.equal(music.paused, false);
        if (action === "pause") mixer.pause();
        if (action === "clear") {
            mixer.clear();
            music.src = "next";
            music.duration = 10;
        }
        mixer.sync(frame, true);
        test.mock.timers.tick(100);
        assert.equal(music.paused, false, action);
        assert.equal(music.currentTime, frame.position);
    }
    music.currentTime = 9.99;
    mixer.sync(ended, true);
    assert.equal(music.paused, true, "an explicit stop remains immediate");
    mixer.sync(frame, true);
    music.currentTime = 8;
    mixer.syncFrame(ended, mixer.sampleFrame());
    assert.equal(music.paused, true, "do not play a stale sample past the end");
});

test("a late frame cannot restart music or video after a natural end", (test) => {
    const mixer = pendingMusic(test);
    music.seeking = false;
    movie.src = "video";
    movie.duration = music.duration;
    test.after(() => {
        delete music.ended;
        delete movie.ended;
    });
    mixer.sync(frame, true);
    const play = [music, movie].map((track) => test.mock.method(track, "play"));
    const before = { ...frame, position: 9.62, at: 9.62, visual: 9.62 };
    for (const track of [music, movie]) track.currentTime = before.position;
    const sample = mixer.sampleFrame();
    for (const track of [music, movie]) Object.assign(track, { paused: true, currentTime: 10, ended: true });
    mixer.syncFrame(before, sample);
    mixer.sync({ ...before, position: 9.99, visual: 9.99 });
    for (const track of [music, movie]) {
        assert.equal(track.currentTime, 10);
        assert.equal(track.paused, true);
    }
    assert.deepEqual(play.map(({ mock }) => mock.callCount()), [0, 0]);
    assert.equal(mixer.starting, false);

    // A loop return is a new request even if no intermediate frame was presented.
    mixer.sync({ ...frame, laps: 1, loop: [5, 11] });
    assert.deepEqual(play.map(({ mock }) => mock.callCount()), [1, 1]);
    assert.equal(music.currentTime, frame.position);
    assert.equal(movie.currentTime, frame.visual);
});

test("replaying the last millisecond seeks off the ended state even inside the drift tolerance", (test) => {
    const mixer = pendingMusic(test);
    music.seeking = false;
    music.currentTime = music.duration;
    music.ended = true;
    test.after(() => { delete music.ended; });
    const position = music.duration - 0.001;
    const play = test.mock.method(music, "play", () => {
        // Media elements restart from the beginning when played at the end.
        if (music.currentTime === music.duration) music.currentTime = 0;
        music.paused = false;
        return Promise.resolve();
    });
    mixer.sync({ ...frame, position }, true);
    assert.equal(play.mock.callCount(), 1);
    assert.equal(music.currentTime, position);
});

test("a paused cursor at the duration does not swallow an in-range seek before ended arrives", (test) => {
    const mixer = pendingMusic(test);
    music.seeking = false;
    music.currentTime = music.duration;
    const position = music.duration - 0.0005;
    mixer.sync({ ...frame, playing: false, position }, true);
    assert.equal(music.currentTime, position);
    assert.ok(music.paused);
});

test("a decoder restarting at zero after a tail seek receives the requested time once", async (test) => {
    const mixer = pendingMusic(test);
    music.seeking = false;
    const position = music.duration - 0.0005;
    const play = test.mock.method(music, "play", async () => {
        music.paused = false;
        music.currentTime = 0;
    });
    mixer.sync({ ...frame, position }, true);
    await new Promise(setImmediate);
    assert.equal(music.currentTime, position);
    assert.equal(play.mock.callCount(), 1);
});

test("a stale start at zero cannot undo a newer seek, pause or package change", async (test) => {
    for (const action of ["seek", "pause", "clear", "pending"]) {
        const mixer = pendingMusic(test);
        music.seeking = false;
        const starting = Promise.withResolvers();
        const play = test.mock.method(music, "play", () => {
            music.paused = false;
            music.currentTime = 0;
            return starting.promise;
        });
        mixer.sync({ ...frame, position: music.duration - 0.001 }, true);
        if (action === "seek") mixer.sync({ ...frame, position: 0 }, true);
        if (action === "pause") mixer.pause();
        if (action === "clear") mixer.clear();
        if (action === "pending") music.seeking = true;
        starting.resolve();
        await new Promise(setImmediate);
        assert.equal(music.currentTime, 0, action);
        play.mock.restore();
        mixer.clear();
    }
});

async function interruptedSong(test) {
    const { mixer } = mediaTest(test);
    await mixer.load({ media: { music: "song.ogg" } }, { music: new Uint8Array(4) }, () => {}, () => {});
    music.duration = 10;
    music.onloadedmetadata();
    mixer.sync(frame, true);
    assert.equal(music.paused, false);
    music.error = { code: 3 };
    music.onerror();
    assert.equal(mixer.audible(), undefined);
    const load = test.mock.method(music, "load", () => {
        music.duration = NaN;
        music.currentTime = 0;
        music.error = null;
    });
    const play = test.mock.method(music, "play");
    mixer.onReady = () => {};
    return { mixer, load, play };
}

test("a playback error stops the failed stream and only another play can retry the same music", async (test) => {
    const { mixer, load, play } = await interruptedSong(test);
    assert.equal(music.paused, true);
    assert.match(elements.notice.textContent, /play again/i);
    const url = music.src;
    mixer.sync(frame);
    mixer.sync({ ...frame, laps: 1 }, true);
    mixer.pause();
    assert.equal(load.mock.callCount(), 0);
    assert.equal(play.mock.callCount(), 0);
    mixer.unlock();
    assert.equal(load.mock.callCount(), 1);
    assert.equal(music.src, url);
    assert.equal(elements.notice.hidden, true);
    mixer.sync(frame, true);
    assert.ok(mixer.starting);
    const latest = { ...frame, position: 8.25, at: 8.25 };
    mixer.sync(latest, true);
    mixer.sync(latest);
    assert.ok(mixer.starting);
    assert.equal(play.mock.callCount(), 0);
    music.duration = 10;
    music.onloadedmetadata();
    assert.equal(play.mock.callCount(), 1);
    assert.equal(music.currentTime, latest.position);
    assert.equal(music.paused, false);
    assert.equal(mixer.audible(), latest.position);
    assert.equal(load.mock.callCount(), 1);
});

test("late metadata after a retry cannot override a pause, a new package or a silent chart tail", async (test) => {
    for (const action of ["pause", "replace", "tail"]) {
        const { mixer, load, play } = await interruptedSong(test);
        mixer.pause();
        mixer.unlock();
        mixer.sync(frame, true);
        assert.equal(load.mock.callCount(), 1);
        const metadata = music.onloadedmetadata;
        if (action === "pause") mixer.pause();
        if (action === "replace") await mixer.load({ media: {} }, {});
        if (action === "tail") mixer.sync({ ...frame, position: 11, at: 11 }, true);
        assert.equal(mixer.starting, false);
        music.duration = 10;
        metadata();
        assert.equal(play.mock.callCount(), 0);
        assert.equal(music.paused, true);
        mixer.clear();
        load.mock.restore();
        play.mock.restore();
    }
});

test("a retry that fails again keeps the music off until another explicit request", async (test) => {
    const { mixer, load, play } = await interruptedSong(test);
    mixer.pause();
    mixer.unlock();
    mixer.sync(frame, true);
    music.error = { code: 3 };
    music.onerror();
    mixer.sync(frame);
    mixer.sync(frame, true);
    assert.equal(load.mock.callCount(), 1);
    assert.equal(play.mock.callCount(), 0);
    assert.equal(mixer.starting, false);
    assert.match(elements.notice.textContent, /chart preview/i);
    assert.deepEqual(mixer.reusable, {});
});

test("a stalled retry stops holding the clock and cannot play on late metadata", async (test) => {
    let now = 0;
    test.mock.method(performance, "now", () => now);
    const { mixer, load, play } = await interruptedSong(test);
    mixer.pause();
    mixer.unlock();
    let ready = 0;
    mixer.onReady = () => ++ready;
    mixer.sync(frame, true);
    const poll = setTimeout.mock.calls.at(-1).arguments[0];
    now = 2000;
    poll();
    assert.ok(mixer.starting);
    assert.equal(mixer.time, 0);
    now = 3001;
    poll();
    assert.equal(ready, 1);
    assert.equal(mixer.starting, false);
    music.duration = 10;
    music.onloadedmetadata();
    mixer.sync(frame);
    assert.equal(play.mock.callCount(), 0);
    assert.equal(load.mock.callCount(), 1);
});

test("a rejected play retries the intact decoder only on a new unmuted gesture", async (test) => {
    const { mixer } = mediaTest(test);
    const durations = [];
    await mixer.load({ media: { music: "song.ogg" } }, { music: new Uint8Array(4) },
        (v) => durations.push(v), () => {});
    music.duration = 10;
    music.onloadedmetadata();
    const load = test.mock.method(music, "load");
    const denied = new DOMException("denied", "NotAllowedError");
    test.mock.method(music, "play", () => Promise.reject(denied), { times: 1 });
    mixer.sync(frame, true);
    await new Promise(setImmediate);
    mixer.sync(frame, true);
    assert.ok(music.paused);
    music.muted = true;
    test.after(() => { music.muted = false; });
    mixer.unlock();
    mixer.sync(frame, true);
    assert.ok(music.paused);
    music.muted = false;
    mixer.unlock();
    mixer.sync(frame, true);
    assert.equal(music.paused, false);
    assert.equal(load.mock.callCount(), 0);
    music.duration = 11;
    music.ondurationchange?.();
    assert.deepEqual(durations, [10, 11]);
});

test("retrying the music keeps the artwork warning and the original dismissal timer", async (test) => {
    const { mixer } = mediaTest(test);
    const media = { music: "private.ogg", illustration: "private.png" };
    await mixer.load({ media }, { music: new Uint8Array(4) }, () => {}, () => {});
    music.duration = 10;
    music.onloadedmetadata();
    test.mock.method(music, "play", () => Promise.reject(Error("denied")), { times: 1 });
    mixer.sync(frame, true);
    await new Promise(setImmediate);
    assert.match(elements.notice.textContent, /Music unavailable.*Artwork unavailable/);
    const dismiss = elements.notice.onclick;
    mixer.unlock();
    assert.equal(elements.notice.hidden, false);
    assert.equal(elements.notice.textContent, "Artwork unavailable.");
    assert.equal(elements.notice.onclick, dismiss);
    dismiss();
    assert.equal(elements.notice.hidden, true);
    document.documentElement.lang = "zh-CN";
    assert.equal(mixer.mediaStatus, "曲绘不可用。");
    mixer.clear();
    assert.equal(mixer.mediaStatus, "");
});

for (const state of ["visible", "dismissed", "superseded"]) {
    test(`retrying cues respects a ${state} media warning`, async (test) => {
        const { mixer } = mediaTest(test);
        const { notice } = await import("../web/ui.mjs");
        await mixer.load({ media: { video: "private.mp4" } }, {});
        const create = test.mock.method(globalThis, "AudioContext", function () { throw Error("No output"); });
        mixer.unlock();
        assert.match(elements.notice.textContent, /Hit sounds/);
        if (state === "dismissed") elements.notice.onclick();
        if (state === "superseded") notice("Another action");
        create.mock.mockImplementation(Audio);
        mixer.unlock();
        assert.equal(elements.notice.hidden, state === "dismissed");
        if (state === "visible") {
            assert.match(elements.notice.textContent, /Music unavailable.*Video unavailable/);
            assert.doesNotMatch(elements.notice.textContent, /Hit sounds|play again/);
        } else if (state === "superseded") {
            assert.equal(elements.notice.textContent, "Another action");
        }
    });
}

test("cue failure and decoder failure both remain visible before a retry", async (test) => {
    const { mixer } = mediaTest(test);
    await mixer.load({ media: { music: "song.ogg" } }, { music: new Uint8Array(4) }, () => {}, () => {});
    music.duration = 10;
    music.onloadedmetadata();
    test.mock.method(globalThis, "AudioContext", function () { throw Error("Device missing"); });
    mixer.unlock();
    mixer.sync(frame, true);
    music.error = { code: 3 };
    music.onerror();
    assert.match(elements.notice.textContent, /Hit sounds/);
    assert.match(elements.notice.textContent, /Music/);
    assert.match(elements.notice.textContent, /play again/);
});

test("the chart tail cancels a deferred seek without seeking past the final audio sample", (test) => {
    const mixer = pendingMusic(test);
    mixer.sync(frame, true);
    mixer.sync({ ...frame, position: music.duration + 1 }, true);
    music.seeking = false;
    music.onseeked();
    assert.equal(music.paused, true);
    assert.equal(music.currentTime, 1);
    assert.equal(mixer.starting, false);
    mixer.sync({ ...frame, position: music.duration - 0.01 }, true);
    assert.equal(mixer.audible(), music.duration - 0.01);
});

test("a paused decoder receives only the latest seek after the first one completes", (test) => {
    const mixer = pendingMusic(test);
    const paused = { ...frame, playing: false };
    mixer.sync({ ...paused, position: 3 }, true);
    mixer.sync({ ...paused, position: 4 }, true);
    assert.equal(music.currentTime, 1);
    music.onseeked(); // A stale event while the decoder is still seeking.
    assert.equal(music.currentTime, 1);
    music.seeking = false;
    music.onseeked();
    assert.equal(music.currentTime, 4);
    assert.equal(music.paused, true);
    music.currentTime = 4.03;
    music.onseeked();
    assert.equal(music.currentTime, 4.03);
});

test("returning to the in-flight position cancels an intermediate loop marker", (test) => {
    const mixer = pendingMusic(test);
    const paused = { ...frame, playing: false };
    mixer.sync({ ...paused, position: 3 }, true);
    assert.equal(music.currentTime, 1);
    mixer.sync({ ...paused, position: 1, loop: [1, 3] }, true);
    music.seeking = false;
    music.onseeked();
    assert.equal(music.currentTime, 1);
    assert.equal(music.paused, true);
});

test("a pending seek holds playback until the chosen position starts advancing", (test) => {
    const mixer = pendingMusic(test);
    let now = 0;
    test.mock.method(performance, "now", () => now);
    test.mock.timers.enable({ apis: ["setTimeout"] });
    let ready = 0;
    mixer.onReady = () => { ++ready; };
    mixer.sync(frame, true, 2);
    assert.equal(music.paused, true);
    assert.equal(mixer.starting, true);
    mixer.sync(frame, false, 2);
    now = 200;
    test.mock.timers.tick(now);
    assert.equal(mixer.time, 2);
    assert.equal(ready, 0);
    music.seeking = false;
    music.onseeked();
    assert.equal(music.currentTime, frame.position);
    assert.equal(music.paused, false);
    music.currentTime += 0.1;
    now += 60;
    test.mock.timers.tick(60);
    assert.equal(ready, 1);
    assert.equal(mixer.starting, false);
});

test("replacing a live seek pauses the old request without interrupting the new one", (test) => {
    const mixer = pendingMusic(test);
    music.seeking = false;
    mixer.sync(frame, true);
    assert.equal(music.paused, false);
    music.seeking = true;
    mixer.sync({ ...frame, position: 2 }, true);
    assert.equal(music.paused, true);
    music.onpause();
    mixer.sync({ ...frame, position: 3 }, true);
    music.seeking = false;
    music.onseeked();
    assert.equal(music.currentTime, 3);
    assert.equal(music.paused, false);
});

test("a pause or replacement retires deferred music and cannot restart the old song", (test) => {
    const mixer = pendingMusic(test);
    for (const replace of [false, true]) {
        music.seeking = true;
        mixer.sync(frame, true);
        if (replace) {
            mixer.clear();
            music.src = "replacement";
            music.duration = 10;
            music.currentTime = 3;
        } else {
            mixer.pause();
        }
        music.seeking = false;
        music.onseeked();
        assert.equal(music.currentTime, replace ? 3 : 1);
        assert.equal(music.paused, true);
    }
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

test("only an expired resync from the current lap can replace the boundary wake", (test) => {
    let wall = 0;
    test.mock.method(performance, "now", () => wall);
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const state = { ...frame, loop: [5, 8], position: 6.24, end: 6.25, resync: true };
    for (const [late, override, expected] of [
        [false, {}, "seek"],
        [true, {}, "wake"],
        [true, { laps: 1 }, "seek"],
        [true, { loop: null }, "seek"],
        [true, { end: 9, position: 8.001 }, "seek"],
        [true, { playing: false }, "pause"],
        [true, { resync: false }, "play"],
    ]) {
        const mixer = new Mixer(prefs);
        mixer.clear();
        music.src = "audio";
        music.duration = 10;
        wall = 0;
        mixer.sync(frame, true);
        let wakes = 0;
        mixer.onReady = () => ++wakes;
        music.currentTime = 6.26;
        const sample = mixer.sampleFrame();
        wall = late ? 10 : 2;
        mixer.syncFrame({ ...state, ...override }, sample);
        assert.equal(wakes, Number(expected === "wake"));
        assert.equal(mixer.starting, expected === "seek");
        assert.equal(music.paused, expected === "pause" || expected === "wake");
        assert.equal(music.currentTime, ["seek", "pause"].includes(expected) ? override.position ?? 6.24 : 6.26);
        mixer.clear();
    }
});

test("a regularly advancing position rounded to the nearest 16 ms does not delay playback", (test) => {
    let now = 0;
    test.mock.method(performance, "now", () => now);
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const mixer = new Mixer(prefs);
    mixer.clear();
    test.after(() => mixer.clear());
    music.src = "test";
    music.duration = 10;
    mixer.onReady = () => {};
    mixer.sync({ ...frame, position: 1, rate: 1.5 }, true);
    for (const delay of [16, 21, 17, 23, 19, 31, 24, 16, 32]) {
        now += delay;
        music.currentTime = 1 + Math.round(now / 16) * 0.016 * 1.5;
        test.mock.timers.tick(delay);
        assert.ok(Math.abs(mixer.sampleFrame().now * 1000 - now) < 1e-6, `${now} ms`);
    }
});

test("settling an initial block is monotonic, time limited and independent of drawing", (test) => {
    let now = 0;
    test.mock.method(performance, "now", () => now);
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const advance = (ms) => {
        now += ms;
        test.mock.timers.tick(ms);
    };
    for (const rate of [0.5, 1.5, 4]) {
        const mixer = new Mixer(prefs);
        mixer.clear();
        music.src = "test";
        music.duration = 10;
        let starts = 0;
        mixer.onReady = () => ++starts;
        const origin = mixer.time;
        mixer.sync({ ...frame, position: 1, rate }, true);
        music.currentTime = 1 + 0.01 * rate;
        advance(20);
        assert.equal(starts, 1);
        music.currentTime = 1 + 0.03 * rate;
        advance(20);
        const first = mixer.sampleFrame();
        assert.ok(Math.abs(first.now - origin - 0.03) < 1e-6);
        music.currentTime = 1 + 0.02 * rate;
        advance(20);
        assert.equal(mixer.time, first.now);
        for (let i = 0; i < 8; ++i) advance(20);
        assert.ok(mixer.time > first.now);
        // Let ordinary output drift detection see an ongoing stall.
        advance(200);
        const last = mixer.sampleFrame();
        assert.ok(last.now - origin > (last.audible - 1) / rate + 0.14);
        assert.equal(starts, 1);
        assert.equal(music.playbackRate, rate);
        assert.equal(music.currentTime, 1 + 0.02 * rate);
        mixer.clear();
    }
});

test("a new seek, loss of music or pause retires any remaining startup checks", (test) => {
    let now = 0;
    test.mock.method(performance, "now", () => now);
    test.mock.timers.enable({ apis: ["setTimeout"] });
    for (const action of ["pause", "mute", "missing", "seek", "loop", "resync"]) {
        const mixer = new Mixer({ ...prefs });
        mixer.clear();
        music.src = "test";
        music.duration = 10;
        mixer.onReady = () => {};
        mixer.sync({ ...frame, position: 1 }, true);
        music.currentTime = 1.02;
        now += 20;
        test.mock.timers.tick(20);
        assert.equal(mixer.starting, false);
        const before = mixer.time;
        if (action === "pause") mixer.pause();
        if (action === "mute") {
            mixer.prefs.music = 0;
            mixer.volume();
        }
        if (action === "missing") {
            music.seeking = true;
            assert.equal(mixer.sampleFrame().audible, undefined);
            music.seeking = false;
        }
        if (["seek", "loop", "resync"].includes(action)) {
            // Landing at the exact current sample need not trigger another decoder seek.
            mixer.sync({ ...frame, position: 1.02, laps: Number(action === "loop"), resync: action === "resync" },
                action === "seek");
        }
        now += 80;
        test.mock.timers.tick(80);
        assert.ok(Math.abs(mixer.time - before - 0.08) < 1e-6, action);
        mixer.clear();
    }
});

test("an advancing media clock can drift in either direction without repeated seeks", (test) => {
    let wall = 0;
    test.mock.method(performance, "now", () => 1000 * wall);
    for (const drift of [-0.02, 0.02]) {
        for (const rate of [0.5, 1.5, 4]) {
            wall = 0;
            const mixer = new Mixer(prefs);
            mixer.clear();
            music.src = "long";
            music.duration = 1000;
            const state = { ...frame, position: 0, at: 0, rate, end: music.duration };
            mixer.sync(state, true);
            for (let i = 1; i <= 900; i++) {
                const sent = wall = i / 6;
                const at = music.currentTime = sent * rate * (1 + drift);
                const sample = mixer.sampleFrame();
                const position = sample.now * rate;
                assert.ok(Math.abs(position - at) / rate < 0.04, `${rate}× drifted at ${sent}s`);
                // An uneven round trip must not move the clock again when the reply arrives.
                wall += i % 9 === 0 ? 0.1 : 0.006;
                const before = mixer.time;
                mixer.syncFrame({ ...state, position, at, visual: at + 0.2, resync: false }, sample);
                assert.ok(Math.abs(before - mixer.time) < 1e-9);
                assert.equal(music.currentTime, at);
                assert.equal(music.playbackRate, rate);
            }
            mixer.clear();
        }
    }
});

test("correcting the host clock cannot skip a cue near B between two audio observations", (test) => {
    let now = 0;
    test.mock.method(performance, "now", () => now);
    test.mock.timers.enable({ apis: ["setTimeout"] });
    calibrationAudio(test);
    const mixer = new Mixer(prefs);
    mixer.clear();
    mixer.unlock();
    test.after(() => mixer.clear());
    music.src = "timing";
    music.duration = 10;
    const start = { ...frame, rate: 1, at: 1, position: 1, loop: [1, 1.97] };
    mixer.sync(start, true);
    for (const ms of [200, 400]) {
        now = ms;
        const position = 1 + ms / 1000;
        const at = music.currentTime = position + 0.1;
        const hud = { ...start, position, at, resync: false };
        mixer.syncFrame(hud, mixer.sampleFrame());
        mixer.cues(hud, [[1.96], [1.97]]);
    }
    now = 820;
    music.currentTime = 1.92;
    test.mock.timers.tick(420);
    assert.ok(mixer.time > 0.87);
    assert.equal(tones.length, 1);
    assert.ok(Math.abs(tones[0].when - 2.04) < 1e-9);
});

test("the clock drops unfinished adjustments on pause, a seek, a lap or a newly silent track", (test) => {
    let wall = 0;
    test.mock.method(performance, "now", () => wall * 1000);
    for (const action of ["pause", "seek", "loop", "mute", "missing", "rejected"]) {
        wall = 0;
        const mixer = new Mixer({ ...prefs });
        mixer.clear();
        music.src = "timing";
        music.duration = 10;
        const start = { ...frame, position: 1, at: 1, rate: 1, loop: [1, 3] };
        mixer.sync(start, true);
        for (const point of [0.2, 0.3]) {
            wall = point;
            const at = music.currentTime = 1 + wall - 0.1;
            mixer.syncFrame({ ...start, at, position: 1 + wall, resync: false }, mixer.sampleFrame());
        }
        wall = 0.5;
        const before = mixer.time;
        assert.ok(before < wall && before > 0.4);
        if (action === "pause") mixer.pause();
        if (action === "seek") mixer.sync(start, true);
        if (action === "loop") mixer.sync({ ...start, laps: 1 });
        if (action === "mute") {
            mixer.prefs.music = 0;
            mixer.volume();
        }
        if (action === "missing") {
            music.seeking = true;
            mixer.syncFrame({ ...start, resync: false }, mixer.sampleFrame());
            music.seeking = false;
        }
        if (action === "rejected") mixer.syncFrame({ ...start, resync: true }, mixer.sampleFrame());
        wall = 1;
        assert.ok(Math.abs(mixer.time - before - 0.5) < 1e-9, action);
        mixer.clear();
    }
});

function calibrationAudio(test, extra = {}) {
    const audio = Object.assign(new Audio(), { state: "running", baseLatency: 0.01, outputLatency: 0.05 }, extra);
    test.mock.method(globalThis, "AudioContext", function () { return audio; });
    tones.length = 0;
    return audio;
}

test("audio diagnostics separate buffered music, cue processing and device output at submission", (test) => {
    const mixer = new Mixer(prefs);
    mixer.clear();
    test.after(() => {
        mixer.clear();
        delete music.buffered;
        delete music.seeking;
        delete music.muted;
    });
    const audio = calibrationAudio(test);
    music.src = "sample";
    music.duration = 12;
    music.buffered = { length: 2, start: (i) => [0, 5][i], end: (i) => [3, 10][i] };
    mixer.sync(frame, true);
    const sample = mixer.sampleFrame();
    assert.equal(sample.audible, 5.25);
    music.currentTime = 5.375;
    // The stage is 0.125 song seconds ahead on a 2x transport.
    const read = (state = {}) => mixer.frameAudio({ ...frame, ...state }, sample);
    assert.deepEqual(read(), { buffered: 4.625, leadMs: 62.5, baseMs: undefined, outputMs: undefined });
    assert.equal(tones.length, 0);
    mixer.unlock();
    assert.deepEqual(read(), { buffered: 4.625, leadMs: 62.5, baseMs: 10, outputMs: 50 });
    assert.equal(read({ visual: 5.25 }).leadMs, -62.5);
    assert.equal(read({ resync: true }).leadMs, undefined);
    assert.equal(read({ laps: 1 }).leadMs, undefined);
    assert.equal(read({ loop: [1, 5.375] }).leadMs, undefined);
    assert.equal(read({ end: 5.375 }).leadMs, undefined);
    assert.equal(music.currentTime, 5.375);
    audio.outputLatency = 0;
    audio.baseLatency = NaN;
    music.currentTime = 4;
    assert.deepEqual(read(), { buffered: 0, leadMs: undefined, baseMs: undefined, outputMs: undefined });
    music.currentTime = 5.375;
    music.muted = true;
    assert.equal(read().leadMs, undefined);
    assert.equal(read().buffered, 4.625);
    music.seeking = true;
    assert.equal(read().buffered, undefined);
    music.seeking = false;
    music.muted = false;
    mixer.clear();
    assert.equal(read().buffered, undefined);
    assert.equal(read().leadMs, undefined);
});

test("unlock prepares each enabled tone once, without starting it or reusing a closed context", (test) => {
    const mixer = new Mixer({ ...prefs, guide: 15 });
    mixer.clear();
    test.after(() => mixer.clear());
    const audio = calibrationAudio(test);
    const create = test.mock.method(Audio.prototype, "createOscillator");
    mixer.unlock();
    mixer.unlock();
    assert.deepEqual(create.mock.calls.map(({ result }) => result.type), ["triangle", "sine"]);
    assert.equal(tones.length, 0);
    const oldOutputs = create.mock.calls.map(({ result }) => result.output.output);
    assert.notEqual(oldOutputs[0], oldOutputs[1]);
    audio.state = "closed";
    calibrationAudio(test);
    mixer.unlock();
    assert.equal(create.mock.callCount(), 4);
    for (const { result } of create.mock.calls.slice(2)) {
        assert.ok(!oldOutputs.includes(result.output.output));
    }
    mixer.sync(frame, true);
    mixer.cues(frame, [[5.3]]);
    assert.deepEqual(tones.map(({ source }) => source), create.mock.calls.slice(2).map(({ result }) => result));
    assert.equal(create.mock.callCount(), 4);
});

test("a failed hit graph leaves music running and can retry on the next play", (test) => {
    const { mixer } = mediaTest(test);
    const audio = calibrationAudio(test);
    const create = test.mock.method(audio, "createGain", () => { throw Error("failed"); });
    music.src = "test";
    music.duration = 10;
    mixer.unlock();
    mixer.sync(frame, true);
    mixer.cues(frame, [[5.3]]);
    assert.equal(music.paused, false);
    assert.equal(create.mock.callCount(), 1);
    assert.match(elements.notice.textContent, /Hit sounds/);
    mixer.pause();
    create.mock.restore();
    mixer.unlock();
    mixer.sync(frame, true);
    mixer.cues(frame, [[5.3]]);
    assert.equal(tones.length, 1);
});

test("a delayed output starts at the current beat without another frame or a backlog of hits", async (test) => {
    let now = 0;
    test.mock.method(performance, "now", () => now);
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const ready = Promise.withResolvers();
    const resume = test.mock.fn(() => ready.promise);
    const audio = calibrationAudio(test, { state: "suspended", resume });
    const mixer = new Mixer(prefs);
    mixer.clear();
    test.after(() => mixer.clear());
    mixer.unlock();
    mixer.unlock();
    mixer.sync(frame, true);
    mixer.cues(frame, [[5.3], [5.55], [6.3], [6.5]]);
    now = 500;
    test.mock.timers.tick(now);
    assert.equal(resume.mock.callCount(), 1);
    assert.equal(tones.length, 0);
    audio.state = "running";
    ready.resolve();
    await new Promise(setImmediate);
    assert.deepEqual(tones.map(({ when }) => when), [2.025]);
    now += 70;
    audio.currentTime += 0.07;
    test.mock.timers.tick(70);
    assert.deepEqual(tones.map(({ when }) => when), [2.025, 2.125]);
});

test("a pending output drops work from an older seek and cannot play after pause", async (test) => {
    test.mock.timers.enable({ apis: ["setTimeout"] });
    test.mock.method(performance, "now", () => 0);
    for (const pause of [false, true]) {
        const ready = Promise.withResolvers();
        const close = test.mock.fn(async () => {});
        const audio = calibrationAudio(test, { state: "suspended", resume: () => ready.promise, close });
        const mixer = new Mixer(prefs);
        mixer.clear();
        mixer.unlock();
        mixer.sync(frame, true);
        mixer.cues(frame, [[5.25]]);
        const next = { ...frame, at: 8, position: 8 };
        mixer.sync(next, true);
        mixer.cues(next, [[8.125]]);
        if (pause) mixer.pause();
        assert.equal(tones.length, 0);
        audio.state = "running";
        ready.resolve();
        await new Promise(setImmediate);
        assert.deepEqual(tones.map(({ when }) => when), pause ? [] : [2.0625]);
        assert.equal(close.mock.callCount(), Number(pause));
        mixer.clear();
    }
});

test("cue startup failure leaves music running and the next play can use a fresh output", async (test) => {
    test.mock.timers.enable({ apis: ["setTimeout"] });
    tones.length = 0;
    const late = Promise.withResolvers();
    const close = test.mock.fn(async () => {});
    const offline = Object.assign(new Audio(), { state: "suspended", resume: () => late.promise, close });
    const contexts = [offline, new Audio()];
    test.mock.method(globalThis, "AudioContext", function () { return contexts.shift(); });
    const mixer = new Mixer(prefs);
    mixer.clear();
    test.after(() => mixer.clear());
    music.src = "song";
    music.duration = 10;
    mixer.unlock();
    mixer.sync(frame, true);
    mixer.cues(frame, [[5.25]]);
    test.mock.timers.tick(3000);
    await new Promise(setImmediate);
    assert.equal(close.mock.callCount(), 1);
    assert.equal(music.paused, false);
    assert.equal(tones.length, 0);
    assert.match(elements.notice.textContent, /Hit sounds/);
    mixer.pause();
    mixer.unlock();
    mixer.sync(frame, true);
    mixer.cues(frame, [[5.3]]);
    offline.state = "running";
    late.resolve();
    offline.onsinkchange();
    await new Promise(setImmediate);
    assert.equal(contexts.length, 0);
    assert.equal(music.paused, false);
    assert.equal(elements.notice.hidden, true);
    assert.deepEqual(tones.map(({ when }) => when), [2.025]);
});

test("ending a short chart retires its pending output without reporting failure during the next song", async (test) => {
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const waiting = Promise.withResolvers();
    const close = test.mock.fn(async () => {});
    calibrationAudio(test, { state: "suspended", resume: () => waiting.promise, close });
    const mixer = new Mixer(prefs);
    mixer.clear();
    mixer.unlock();
    mixer.sync(frame, true);
    mixer.cues(frame, [[5.3]]);
    mixer.sync({ ...frame, playing: false });
    elements.notice.textContent = "Navigation";
    waiting.reject(Error("Output failed"));
    await new Promise(setImmediate);
    assert.equal(close.mock.callCount(), 1);
    assert.equal(elements.notice.textContent, "Navigation");
    assert.equal(tones.length, 0);
});

test("a slow allocation cannot schedule already faded tones in the past", (test) => {
    const { mixer } = mediaTest(test);
    const audio = calibrationAudio(test);
    mixer.unlock();
    test.mock.method(audio, "createOscillator", () => {
        audio.currentTime += 0.1;
        return Audio.prototype.createOscillator();
    });
    mixer.sync(frame, true);
    mixer.cues(frame, [[5.25], [5.3]]);
    assert.deepEqual(tones.map(({ when }) => when), [2, 2.1]);
});

test("calibration follows fresh output samples, compensates stale readings and stops on blur", async (test) => {
    let now = 2000;
    test.mock.method(performance, "now", () => now);
    const audio = calibrationAudio(test);
    const mixer = new Mixer({ ...prefs, guide: 0, hits: 0 });
    const trial = new AbortController();
    const elapsed = await mixer.calibration([0.9, 1.5, 2.1], trial.signal);
    assert.deepEqual(tones.map(({ when }) => when), [2.9, 3.5, 4.1]);
    const trialPeak = prefs.music * 0.0018;
    assert.equal(tonePeak(tones[0].source), trialPeak);
    mixer.prefs.guide = 30;
    mixer.volume();
    assert.equal(tonePeak(tones[0].source), trialPeak);
    mixer.prefs.guide = 0;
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

test("calibration rejects new output underruns even when the context keeps running", async (test) => {
    const stats = { underrunEvents: 3, underrunDuration: 0.12 };
    const audio = calibrationAudio(test, { playbackStats: stats });
    const mixer = new Mixer(prefs);
    const trial = new AbortController();
    const elapsed = await mixer.calibration([0.9, 1.5], trial.signal);
    audio.currentTime += 0.25;
    assert.ok(elapsed() > 0);
    // A duration update alone can still belong to the last event before this trial.
    stats.underrunDuration += 0.02;
    audio.currentTime += 0.1;
    assert.ok(elapsed() > 0);
    stats.underrunEvents++;
    audio.currentTime += 0.5;
    assert.throws(elapsed, /underrun/);
    trial.abort();
    assert.ok(tones.every(({ source }) => source.stopAt === undefined));

    // Restart on the same context. The previous trial's event is now part of the baseline.
    const retry = new AbortController();
    const next = await mixer.calibration([1], retry.signal);
    audio.currentTime += 0.5;
    assert.ok(next() > 0);
    stats.underrunEvents = 0;
    assert.ok(next() > 0);
    stats.underrunEvents++;
    assert.throws(next, /underrun/);
    retry.abort();
});

test("calibration accepts missing output statistics and uses the first valid event count", async (test) => {
    const audio = calibrationAudio(test);
    const mixer = new Mixer(prefs);
    const trial = new AbortController();
    const elapsed = await mixer.calibration([0.9], trial.signal);
    Object.defineProperty(audio, "playbackStats", {
        configurable: true,
        get() { throw Error("Unavailable"); },
    });
    audio.currentTime += 0.15;
    assert.ok(elapsed() > 0);
    delete audio.playbackStats;
    audio.playbackStats = { underrunEvents: -1, underrunDuration: 0 };
    assert.ok(elapsed() > 0);
    audio.playbackStats = { underrunEvents: 5, underrunDuration: 0.25 };
    assert.ok(elapsed() > 0);
    audio.playbackStats = undefined;
    assert.ok(elapsed() > 0);
    audio.playbackStats = { underrunEvents: 6, underrunDuration: 0.28 };
    assert.throws(elapsed, /underrun/);
    trial.abort();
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
    await assert.rejects(Promise.race([waiting, new Promise(setImmediate)]), { name: "AbortError" });
    resume();
    assert.equal(tones.length, 0);
});

test("a suspended output cannot leave a calibration pending or start late tones after a retry", async (test) => {
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const delayed = Promise.withResolvers();
    const close = test.mock.fn(async () => {});
    tones.length = 0;
    const audio = Object.assign(new Audio(), { state: "suspended", resume: () => delayed.promise, close });
    const fresh = Object.assign(new Audio(), { state: "running" });
    const contexts = [audio, fresh];
    test.mock.method(globalThis, "AudioContext", function () { return contexts.shift(); });
    const mixer = new Mixer(prefs);
    const trial = new AbortController();
    const first = mixer.calibration([1, 2], trial.signal);
    test.mock.timers.tick(3000);
    await assert.rejects(Promise.race([first, new Promise(setImmediate)]), /output/);
    assert.equal(tones.length, 0);
    assert.equal(close.mock.callCount(), 1);
    const retry = new AbortController();
    const elapsed = await mixer.calibration([3], retry.signal);
    assert.equal(contexts.length, 0);
    audio.state = "running";
    delayed.resolve();
    audio.onsinkchange();
    await new Promise(setImmediate);
    assert.equal(elapsed(), 0);
    assert.deepEqual(tones.map(({ when }) => when), [5]);
    retry.abort();
    assert.equal(tones[0].source.stopAt, undefined);
});

test("a rejected audio start reports localized guidance and never dispatches a late route", async (test) => {
    const failure = new DOMException("access denied", "NotAllowedError");
    const close = test.mock.fn(async () => {});
    const audio = calibrationAudio(test, { state: "suspended", resume: async () => { throw failure; }, close });
    const mixer = new Mixer(prefs);
    mixer.addEventListener("sinkchange", () => assert.fail("stale output event"));
    document.documentElement.lang = "zh-CN";
    test.after(() => { document.documentElement.lang = "en"; });
    const check = (error) => error.cause === failure && error.message.includes("检查音频输出");
    await assert.rejects(mixer.calibration([1], new AbortController().signal), check);
    audio.onsinkchange();
    assert.equal(close.mock.callCount(), 1);
    test.mock.method(globalThis, "AudioContext", function () { throw failure; });
    await assert.rejects(mixer.calibration([1], new AbortController().signal), check);
    assert.equal(tones.length, 0);
});

test("a failed tone schedule cancels already queued beats", async (test) => {
    const audio = calibrationAudio(test);
    const oscillator = audio.createOscillator;
    audio.createOscillator = () => {
        if (tones.length) throw new Error("audio allocation failed");
        return oscillator();
    };
    const failure = (error) => error.cause.message.includes("allocation") && error.message.includes("output");
    await assert.rejects(new Mixer(prefs).calibration([1, 2], new AbortController().signal), failure);
    assert.equal(tones.length, 1);
    assert.equal(tones[0].source.stopAt, undefined);
});

async function videoTest(test, options = {}) {
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const mixer = new Mixer({ ...prefs, brightness: 18, video: true, ...options });
    const media = { video: "clip.mp4", illustration: "cover.png" };
    await mixer.load({ media }, { video: new Uint8Array(10), illustration: new Uint8Array(10) });
    test.after(() => mixer.clear());
    return mixer;
}

test("pre-roll, late data and pending seeks show the cover until the requested frame arrives", async (test) => {
    const mixer = await videoTest(test);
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
    // The end timestamp itself has no frame in some decoders.
    assert.ok(movie.currentTime < 10 && movie.currentTime >= 9.998);
    assert.equal(movie.hidden, false);
    assert.equal(movie.paused, true);
    mixer.sync({ ...frame, visual: -1 });
    assert.equal(movie.hidden, true);
    assert.equal(cover.hidden, false);
});

test("a decoder becoming ready after seeked can show video without another draw", async (test) => {
    const mixer = await videoTest(test);
    movie.duration = 10;
    movie.readyState = 1;
    test.after(() => { movie.readyState = 3; });
    mixer.sync(frame, true);
    movie.onseeked({ type: "seeked" });
    assert.equal(movie.hidden, true);
    movie.readyState = 3;
    const ready = movie.oncanplay;
    ready?.({ type: "canplay" });
    assert.equal(movie.hidden, false);
    mixer.clear();
    ready({ type: "canplay" });
    assert.equal(movie.hidden, true);
    assert.equal(movie.oncanplay, null);
});

test("local video switch and zero brightness detach the decoder, then restore the latest frame", async (test) => {
    const mixer = await videoTest(test, { video: false });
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

test("a stalled local video reports the wait and resumes at the latest paused position", async (test) => {
    const mixer = await videoTest(test);
    movie.duration = 10;
    movie.readyState = 1;
    const seek = (visual) => mixer.sync({ ...frame, playing: false, visual }, true);
    seek(-0.1);
    test.mock.timers.tick(4000);
    assert.doesNotMatch(mixer.mediaStatus, /video/i);
    seek(1);
    test.mock.timers.tick(2999);
    assert.doesNotMatch(mixer.mediaStatus, /video/i);
    seek(4.5);
    test.mock.timers.tick(1);
    assert.match(mixer.mediaStatus, /Waiting for video/);
    assert.doesNotMatch(mixer.mediaStatus, /clip\.mp4/);
    assert.equal(movie.hidden, true);
    assert.equal(elements.illustration.hidden, false);
    assert.equal(movie.hasAttribute("src"), true);
    movie.readyState = 2;
    movie.onloadeddata();
    assert.equal(movie.currentTime, 4.5);
    assert.equal(movie.paused, true);
    assert.equal(movie.hidden, false);
    assert.equal(elements.illustration.hidden, true);
    assert.doesNotMatch(mixer.mediaStatus, /video/i);
    assert.match(mixer.mediaStatus, /Music unavailable/);
});

test("disabling or replacing a delayed video retires its warning without affecting the next chart", async (test) => {
    const mixer = await videoTest(test);
    const seek = () => {
        movie.readyState = 1;
        movie.duration = 10;
        mixer.sync({ ...frame, playing: false }, true);
    };
    seek();
    test.mock.timers.tick(3000);
    assert.match(mixer.mediaStatus, /Waiting for video/);
    mixer.prefs.video = false;
    mixer.volume();
    assert.doesNotMatch(mixer.mediaStatus, /video/i);
    mixer.prefs.video = true;
    mixer.volume();
    seek();
    test.mock.timers.tick(100);
    await mixer.load({ media: {} }, {});
    test.mock.timers.tick(3000);
    assert.doesNotMatch(mixer.mediaStatus, /video/i);
});

test("an audio-only video keeps the cover and music until pictures arrive for the latest position", async (test) => {
    const mixer = await videoTest(test);
    const cover = elements.illustration;
    music.src = "audio";
    music.duration = movie.duration = 10;
    movie.videoWidth = movie.videoHeight = 0;
    movie.readyState = 1;
    test.after(() => Object.assign(movie, { readyState: 3, videoWidth: 64, videoHeight: 36 }));
    mixer.sync(frame, true);
    assert.doesNotMatch(mixer.mediaStatus, /Video unavailable/);
    movie.readyState = 4;
    movie.onloadeddata();
    assert.equal(movie.hidden, true);
    assert.equal(cover.hidden, false);
    assert.equal(movie.paused, true);
    assert.equal(mixer.audible(), frame.position);
    assert.match(mixer.mediaStatus, /Video unavailable/);
    mixer.sync({ ...frame, visual: 1.25, playing: false }, true);
    movie.videoWidth = 64;
    movie.onresize();
    assert.equal(movie.hidden, true);
    movie.videoHeight = 36;
    movie.onresize();
    assert.equal(movie.currentTime, 1.25);
    assert.equal(movie.paused, true);
    assert.equal(movie.hidden, false);
    assert.equal(cover.hidden, true);
    assert.doesNotMatch(mixer.mediaStatus, /Video unavailable/);
});

test("a lost picture size stops only video and a stale resize cannot revive it", async (test) => {
    const mixer = await videoTest(test);
    movie.duration = 10;
    mixer.sync(frame, true);
    assert.equal(movie.paused, false);
    const resize = movie.onresize;
    test.after(() => { movie.videoWidth = 64; });
    movie.videoWidth = 0;
    resize();
    assert.equal(movie.hidden, true);
    assert.equal(movie.paused, true);
    assert.equal(elements.illustration.hidden, false);
    assert.match(mixer.mediaStatus, /Video unavailable/);
    mixer.prefs.video = false;
    mixer.volume();
    movie.videoWidth = 64;
    movie.duration = 10;
    resize();
    assert.equal(movie.paused, true);
    assert.equal(movie.hidden, true);
    mixer.clear();
    assert.equal(movie.onresize, null);
    resize();
    assert.equal(movie.hidden, true);
});

test("a rejected movie leaves the cover and soundtrack available", async (test) => {
    const mixer = await videoTest(test);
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

test("a synchronous video error does not interrupt music or the render loop", async (test) => {
    const mixer = await videoTest(test);
    music.src = "audio";
    music.duration = movie.duration = 10;
    test.mock.method(movie, "play", () => { throw new Error("unsupported"); });
    assert.doesNotThrow(() => mixer.sync(frame, true));
    assert.equal(movie.hidden, true);
    assert.equal(elements.illustration.hidden, false);
    assert.equal(mixer.audible(), frame.position);
});

test("a slow rejection after changing the video setting cannot hide a fresh stream", async (test) => {
    const mixer = await videoTest(test);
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

test("suspension and output reroutes silence queued hits and require manual playback", (test) => {
    const audio = calibrationAudio(test);
    let events = 0;
    const mixer = new Mixer(prefs, () => events++);
    mixer.clear();
    music.src = "audio";
    music.duration = 10;
    mixer.unlock();
    mixer.sync(frame, true);
    mixer.cues(frame, [[5.3]]);
    audio.state = "interrupted";
    audio.onstatechange?.();
    assert.equal(events, 1);
    assert.equal(music.paused, true);
    assert.equal(tones[0].source.stopAt, undefined);
    audio.state = "running";
    audio.onstatechange?.();
    assert.equal(music.paused, true);
    mixer.sync(frame, true);
    audio.onsinkchange?.();
    assert.equal(events, 2);
    assert.equal(music.paused, true);
    mixer.clear();
});

test("an external media pause is distinct from a seek, natural end, failure or manual pause", () => {
    let events = 0;
    const mixer = new Mixer(prefs, () => events++);
    mixer.clear();
    music.src = "audio";
    music.duration = 10;
    mixer.sync(frame, true);
    mixer.sync({ ...frame, position: -0.5 });
    music.onpause?.();
    mixer.sync(frame, true);
    mixer.pause();
    music.onpause?.();
    mixer.sync(frame, true);
    music.pause();
    music.ended = true;
    music.onpause?.();
    music.ended = false;
    music.error = new Error("decode");
    music.onpause?.();
    music.error = null;
    assert.equal(events, 0);
    music.onpause?.();
    music.onpause?.();
    assert.equal(events, 1);
    mixer.clear();
});

test("a native resume cannot play music outside an active request or cancel a later play", async (test) => {
    const interrupted = test.mock.fn();
    const mixer = new Mixer(prefs, interrupted);
    mixer.clear();
    test.after(() => mixer.clear());
    music.src = "audio";
    music.duration = 10;
    for (const stop of [
        () => mixer.pause(),
        () => { music.pause(); music.onpause(); },
        () => mixer.sync({ ...frame, position: -0.5 }, true),
        () => mixer.sync({ ...frame, position: 11 }, true),
        () => mixer.finishMusic(),
    ]) {
        mixer.sync(frame, true);
        music.onplay();
        assert.equal(music.paused, false);
        stop();
        assert.equal(music.paused, true);
        // A browser media key or an interrupted decoder can restart the
        // native element without restarting URG's worker or its clock.
        await music.play();
        music.onplay();
        assert.equal(music.paused, true);
        music.onpause();
    }
    assert.equal(interrupted.mock.callCount(), 1);
    await music.play();
    assert.equal(mixer.audible(), undefined);
    // The worker can accept a new Play before the old DOM event arrives.
    mixer.sync(frame, true);
    music.onplay();
    music.onpause();
    music.onended?.();
    music.onplay();
    assert.equal(mixer.audible(), frame.position);
    assert.equal(interrupted.mock.callCount(), 1);
});

test("a native end retires its play request even before the next drawing", async (test) => {
    const mixer = pendingMusic(test);
    music.seeking = false;
    mixer.sync(frame, true);
    music.currentTime = music.duration;
    music.ended = true;
    music.pause();
    music.onpause();
    music.onended?.();
    music.ended = false;
    music.currentTime = 0;
    await music.play();
    music.onplay();
    assert.equal(music.paused, true);
    mixer.sync({ ...frame, position: 0 }, true);
    music.onplay();
    assert.equal(mixer.audible(), 0);
});

test("a deferred music seek still starts when the old decoder resumes before seeked", async (test) => {
    const mixer = pendingMusic(test);
    mixer.sync(frame, true);
    assert.equal(music.paused, true);
    await music.play();
    music.seeking = false;
    music.onseeked();
    music.onplay();
    assert.equal(mixer.audible(), frame.position);
});

test("a route change invalidates a calibration even when the context remains running", async (test) => {
    const audio = calibrationAudio(test);
    const mixer = new Mixer(prefs);
    let changes = 0;
    mixer.addEventListener("sinkchange", () => ++changes);
    const trial = new AbortController();
    const elapsed = await mixer.calibration([1, 2], trial.signal);
    audio.onsinkchange?.();
    assert.equal(changes, 1);
    assert.ok(tones.every(({ source }) => source.stopAt === undefined));
    assert.throws(elapsed, /interrupted/);
    trial.abort();
});

test("a frame racing the media pause event cannot restart audio or queue new hits", (test) => {
    calibrationAudio(test);
    let events = 0;
    const mixer = new Mixer(prefs, () => events++);
    mixer.clear();
    mixer.unlock();
    music.src = "audio";
    music.duration = 10;
    mixer.sync(frame, true);
    music.pause();
    mixer.sync(frame);
    mixer.cues(frame, [[5.3]]);
    music.onpause?.();
    assert.equal(music.paused, true);
    assert.equal(tones.length, 0);
    assert.equal(events, 1);
    mixer.clear();
});

test("a late finite video duration restores the most recent paused seek without another draw", async (test) => {
    const mixer = await videoTest(test);
    for (const [initial, event] of [[Infinity, "durationchange"], [NaN, "loadeddata"], [0, "canplay"]]) {
        movie.load();
        movie.duration = initial;
        mixer.sync({ ...frame, playing: false, visual: 0.5 }, true);
        movie.onloadedmetadata();
        mixer.sync({ ...frame, playing: false, visual: 2.2 }, true);
        assert.equal(movie.hidden, true);
        assert.equal(movie.currentTime, 0);
        movie.duration = 3.75;
        movie["on" + event]?.({ type: event });
        assert.equal(movie.currentTime, 2.2, event);
        assert.equal(movie.paused, true);
        assert.equal(movie.hidden, false);
    }
});

test("a duration update can extend a clamped frame without replaying a cleared movie", async (test) => {
    const mixer = await videoTest(test);
    movie.duration = 1;
    mixer.sync({ ...frame, playing: false, visual: 2.2 }, true);
    assert.equal(movie.currentTime, 1 - LAST_FRAME_INSET);
    const changed = movie.ondurationchange;
    movie.duration = 3.75;
    changed?.();
    assert.equal(movie.currentTime, 2.2);
    mixer.clear();
    assert.equal(movie.ondurationchange, null);
    movie.duration = 3.75;
    changed();
    assert.equal(movie.currentTime, 0);
    assert.equal(movie.hidden, true);
});

test("a lost video duration pauses the hidden decoder and ignores late events after detach", async (test) => {
    const mixer = await videoTest(test);
    movie.duration = 10;
    mixer.sync(frame, true);
    assert.equal(movie.paused, false);
    movie.duration = Infinity;
    movie.ondurationchange();
    assert.equal(movie.hidden, true);
    assert.equal(movie.paused, true);
    mixer.prefs.video = false;
    mixer.volume();
    movie.duration = 10;
    movie.ondurationchange();
    assert.equal(movie.hidden, true);
    assert.equal(movie.paused, true);
});

test("changing one volume also reaches already scheduled hits and guide without a new note", (test) => {
    const options = { ...prefs, hits: 20, guide: 50 };
    const mixer = new Mixer(options);
    mixer.clear();
    test.after(() => mixer.clear());
    const audio = calibrationAudio(test);
    mixer.unlock();
    mixer.sync(frame, true);
    mixer.cues(frame, [[5.3]]);
    const [hit, guide] = tones.map(({ source }) => source);
    assert.equal(tones.length, 2);
    assert.ok(tones.every(({ when }) => when > audio.currentTime));
    assert.ok(Math.abs(tonePeak(hit) - 0.036) < 1e-8);
    assert.ok(Math.abs(tonePeak(guide) - 0.09) < 1e-8);
    options.hits = 0;
    mixer.volume();
    assert.equal(tonePeak(hit), 0);
    assert.ok(Math.abs(tonePeak(guide) - 0.09) < 1e-8);
    options.guide = 25;
    mixer.volume();
    assert.ok(Math.abs(tonePeak(guide) - 0.045) < 1e-8);
    assert.equal(tones.length, 2);
    assert.ok(guide.stopAt > audio.currentTime);
});

test("a group can return before a pending hit but never midway through a missed one", test => {
    const options = { ...prefs, "hitLevels.flick": 0 };
    const mixer = new Mixer(options);
    mixer.clear();
    test.after(() => mixer.clear());
    const audio = calibrationAudio(test);
    mixer.unlock();
    mixer.sync(frame, true);
    mixer.cues(frame, [[5.25, 0, 0, -1, 2], [5.35, 0, 0, -1, 2]]);
    assert.equal(tones.length, 2);
    const [missed, pending] = tones.map(({ source }) => source);
    assert.equal(tonePeak(missed), 0);
    assert.equal(tonePeak(pending), 0);
    audio.currentTime += 0.01;
    options["hitLevels.flick"] = 200;
    mixer.volume();
    assert.equal(tonePeak(missed), 0);
    assert.ok(Math.abs(tonePeak(pending) - 0.072) < 1e-8);
    audio.currentTime += 0.05;
    options["hitLevels.flick"] = 0;
    mixer.volume();
    options["hitLevels.flick"] = 100;
    mixer.volume();
    assert.equal(tonePeak(pending), 0);
    assert.equal(tones.length, 2);
});

test("a Vorbis worker requires two failed browser decoders and stops on a package change", async test => {
    const { Client } = await import("../web/client.mjs");
    const { mixer, ready } = mediaTest(test);
    const source = await readFile(new URL("../../../tests/player-checks/audio/rpe.ogg", import.meta.url));
    const info = { media: { music: "private.ogg" } };
    const pending = Promise.withResolvers();
    const call = test.mock.method(Client.prototype, "call", () => pending.promise);
    const dispose = test.mock.method(Client.prototype, "dispose", () => {});
    const create = test.mock.method(URL, "createObjectURL");
    const peaks = [];
    const start = () => mixer.load(info, { music: new Uint8Array(source) }, () => {}, data => peaks.push(data));
    await start();
    music.onloadedmetadata();
    ready.reject(Error("Web Audio cannot read this file"));
    await new Promise(setImmediate);
    assert.equal(call.mock.callCount(), 0, "a working media element stays in use");
    mixer.clear();
    await start();
    music.error = { code: 4 };
    music.onerror();
    music.onerror();
    await new Promise(setImmediate);
    assert.equal(call.mock.callCount(), 1);
    assert.equal(call.mock.calls[0].arguments[0], "decodeVorbis");
    assert.equal(dispose.mock.callCount(), 0);
    mixer.clear();
    assert.equal(dispose.mock.callCount(), 1);
    pending.resolve({ channels: 1, duration: 1 / 48000, samples: new Uint8Array(2), peaks: new Float32Array(1) });
    await new Promise(setImmediate);
    assert.equal(create.mock.callCount(), 2);
    assert.deepEqual(peaks, []);
    assert.equal(mixer.mediaStatus, "");
});

test("a rejected temporary WAV releases both URLs and points to another player without retrying", async test => {
    const { begin, ready, create, revoke, mixer } = recoveredMusic(test, Promise.resolve(samples));
    const original = await begin();
    ready.resolve(samples);
    await new Promise(setImmediate);
    const copy = music.src;
    assert.notEqual(copy, original);
    music.error = { code: 4 };
    music.onerror();
    music.onerror();
    assert.equal(music.hasAttribute("src"), false);
    assert.match(mixer.mediaStatus, /Chart preview.*WAV.*desktop player/);
    assert.deepEqual(mixer.reusable, {});
    mixer.clear();
    assert.equal(create.mock.callCount(), 2);
    assert.deepEqual(revoke.mock.calls.map(call => call.arguments[0]), [original, copy]);
});
