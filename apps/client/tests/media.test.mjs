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
const { Mixer, mediaBlob } = await import("../web/media.mjs");
const { temporaryPcm } = await import("../web/pcm.mjs");
const prefs = { music: 70, hits: 20, guide: 0, pitch: true };
const frame = { playing: true, position: 5.25, at: 5.25, visual: 5.5, auto: true, rate: 2, end: 12, laps: 0 };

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
        assert.notEqual(elements.notice.hidden, false);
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
    assert.match(elements.notice.textContent, /silent/i);
    assert.doesNotMatch(elements.notice.textContent, /temporary/i);
    assert.equal(mixer.audible(), undefined);
    assert.deepEqual(mixer.reusable, {});
});

test("an over-budget track stays silent without a second full-rate decode", async (test) => {
    const { begin, ready, create, decodes } = recoveredMusic(test);
    await begin();
    ready.resolve({ ...samples, duration: 3600 });
    await new Promise(setImmediate);
    assert.deepEqual(decodes, [12000]);
    assert.equal(create.mock.callCount(), 1);
    assert.match(elements.notice.textContent, /silent/i);
});

test("a slow decode reports progress only while the same recovery is pending", async (test) => {
    const { begin, mixer, ready } = recoveredMusic(test, Promise.resolve(samples));
    await begin();
    const notify = setTimeout.mock.calls[0].arguments[0];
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
    assert.equal(elements.notice.textContent, "音乐不可用，继续无声预览。");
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

test("unreadable local audio keeps the cover and reports a silent preview", async (test) => {
    const { mixer } = mediaTest(test);
    test.mock.method(Response.prototype, "blob", async () => { throw Error("private details"); });
    const bytes = new Uint8Array(4);
    const media = { music: "private.mp3", illustration: "picture.jpg" };
    await mixer.load({ media }, { music: bytes, illustration: bytes });
    assert.equal(music.hasAttribute("src"), false);
    assert.equal(elements.illustration.hidden, false);
    assert.match(elements.notice.textContent, /silent/i);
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
    for (const part of [/music/i, /silent/i, /video/i, /artwork/i]) assert.match(message, part);
    assert.doesNotMatch(message, /private|waveform/i);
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
    assert.match(elements.notice.textContent, /无声/);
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

async function videoTest(test, options = {}) {
    test.mock.method(globalThis, "setTimeout", () => 0);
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
    assert.equal(movie.currentTime, 10);
    assert.equal(movie.hidden, false);
    assert.equal(movie.paused, true);
    mixer.sync({ ...frame, visual: -1 });
    assert.equal(movie.hidden, true);
    assert.equal(cover.hidden, false);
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

const { Client } = await import("../web/client.mjs");
const { Player } = await import("../web/player.mjs");

function pendingPlayer(test) {
    globalThis.ResizeObserver = class { observe() {} };
    elements.wave = { querySelector() {} };
    for (const method of ["controls", "createPainter", "appearance", "invalidate", "reveal"]) {
        test.mock.method(Player.prototype, method, () => {});
    }
    const calls = [];
    test.mock.method(Client.prototype, "call", (_, { command, now, offset }) =>
        new Promise((resolve, reject) => calls.push({ command, now, offset, resolve, reject })));
    const player = new Player(prefs);
    player.info = { sounds: [] };
    player.mixer.clear();
    music.src = "test";
    music.duration = 10;
    test.after(() => player.mixer.clear());
    return { player, calls };
}

function timedPlayer(test) {
    const pending = pendingPlayer(test);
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

test("a route change invalidates a calibration even when the context remains running", async (test) => {
    const audio = calibrationAudio(test);
    const mixer = new Mixer(prefs);
    const trial = new AbortController();
    const elapsed = await mixer.calibration([1, 2], trial.signal);
    audio.onsinkchange?.();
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
