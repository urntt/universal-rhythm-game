import assert from "node:assert/strict";
import test from "node:test";
import { setImmediate } from "node:timers/promises";

import { Audio, elements, music, prefs, tones, tonePeak } from "./media-fixture.mjs";

const { Client } = await import("../web/client.mjs");
const { Mixer } = await import("../web/media.mjs");
const { playbackCues } = await import("../web/hit-levels.mjs");
const { RATE, temporaryPcm } = await import("../web/pcm.mjs");
const section = {
    playing: true, position: 0.125, at: 0.125, visual: 0.125, rate: 1, end: 1, auto: true, laps: 0,
    loop: [0.125, 0.375],
};

function audioOutput(test) {
    const sources = [];
    const audio = new Audio();
    audio.createBuffer = (channels, length, rate) => ({
        channels, length, duration: length / rate, samples: [],
        getChannelData(channel) { return this.samples[channel] ??= new Float32Array(length); },
        copyFromChannel(data, channel) { data.set(this.samples[channel]); },
        copyToChannel(data, channel) { this.samples[channel] = data; },
    });
    const createGain = audio.createGain;
    audio.createGain = () => ({ ...createGain(), disconnect() { this.disconnected = true; } });
    audio.createBufferSource = () => {
        const source = {
            playbackRate: {}, connect(gain) { this.gain = gain; },
            start(when, offset) { Object.assign(this, { when, offset }); },
            stop(when) { this.stopAt = when; this.stopped = when === undefined; },
            disconnect() { this.disconnected = true; },
        };
        sources.push(source);
        return source;
    };
    const original = globalThis.AudioContext;
    globalThis.AudioContext = class { constructor() { return audio; } };
    test.after(() => { globalThis.AudioContext = original; });
    return { audio, sources };
}

async function mixerTest(test, hold, settings = {}, recover = false) {
    const output = audioOutput(test);
    const options = { ...prefs, ...settings };
    test.mock.timers.enable({ apis: ["setTimeout"] });
    let wall = 0;
    test.mock.method(performance, "now", () => wall);
    const tick = (ms, elapsed = ms) => {
        wall += elapsed;
        test.mock.timers.tick(ms);
    };
    const events = { ready: 0, interrupted: 0, decodes: 0 };
    const mixer = new Mixer(options, () => ++events.interrupted);
    mixer.onReady = () => ++events.ready;
    const peaks = Promise.withResolvers();
    globalThis.OfflineAudioContext = class {
        constructor(_, length, rate) { this.rate = rate; }
        async decodeAudioData(bytes) {
            if (this.rate === RATE) {
                events.decodes++;
                await hold;
            }
            const level = new Uint8Array(bytes)[0] === 42 ? 0.25 : 1;
            const samples = new Float32Array(this.rate / 2).fill(-1).fill(level, this.rate / 8, 3 * this.rate / 8);
            return {
                length: samples.length, sampleRate: this.rate, duration: 0.5, numberOfChannels: 1,
                getChannelData: () => samples,
            };
        }
    };
    test.after(() => {
        mixer.clear();
        delete music.muted;
        delete music.error;
        delete globalThis.OfflineAudioContext;
    });
    tones.length = 0;
    await mixer.load({ media: { music: "loop.wav" } }, { music: new Uint8Array(8) }, () => {}, peaks.resolve);
    if (recover) {
        const original = music.src;
        music.error = { code: 4 };
        music.onerror();
        await peaks.promise;
        await setImmediate();
        assert.notEqual(music.src, original);
        music.error = null;
    }
    music.duration = 0.5;
    music.onloadedmetadata();
    await peaks.promise;
    mixer.unlock();
    return { ...output, mixer, tick, events, options };
}

async function prepare(mixer, state = section) {
    mixer.sync({ ...state, playing: false }, true);
    await setImmediate();
}

test("recovered music reads new cuts from the same PCM even after a difficulty change", async (test) => {
    const { mixer, sources, events } = await mixerTest(test, undefined, {}, true);
    const copy = music.src;
    await prepare(mixer);
    mixer.sync(section, true);
    assert.equal(events.decodes, 1);
    assert.ok(sources[0].buffer.samples[0].every((sample) => sample === 32767 / 32768));
    const shorter = { ...section, position: 0.25, loop: [0.25, 0.375] };
    await prepare(mixer, shorter);
    mixer.sync(shorter, true);
    assert.equal(sources[1].buffer.length, RATE / 8);
    await mixer.load({ media: { music: "loop.wav" } }, {}, () => {}, () => {}, ["music"]);
    assert.equal(music.src, copy);
    const first = { ...section, position: 0, loop: [0, 0.125] };
    await prepare(mixer, first);
    mixer.sync(first, true);
    assert.ok(sources[2].buffer.samples[0].every((sample) => sample === -1));
    assert.equal(events.decodes, 1);
});

test("loop latency remains visible with cues off and belongs only to the running output", async (test) => {
    const { mixer, audio, sources, options } = await mixerTest(test, undefined, { hits: 0, guide: 0 });
    audio.baseLatency = 0.01;
    audio.outputLatency = 0.032;
    await prepare(mixer);
    mixer.sync(section, true);
    assert.equal(sources.length, 1);
    const sample = mixer.sampleFrame();
    const read = () => mixer.frameAudio(section, sample);
    assert.equal(read().baseMs, 10);
    assert.equal(read().outputMs, 32);
    assert.equal(read().loopAudio, true);
    assert.equal(read().leadMs, 0);
    assert.equal(read().clockSeconds, sample.now);
    assert.equal(mixer.frameAudio({ ...section, resync: true }, sample).leadMs, undefined);
    assert.equal(mixer.frameAudio({ ...section, laps: 1 }, sample).leadMs, undefined);
    assert.equal(mixer.frameAudio(section, { ...sample, now: 1 }).leadMs, undefined);
    audio.state = "suspended";
    assert.equal(read().leadMs, undefined);
    assert.equal(read().baseMs, undefined);
    audio.state = "running";
    audio.outputLatency = 0;
    assert.equal(read().baseMs, 10);
    assert.equal(read().outputMs, undefined);
    options.music = 0;
    mixer.volume();
    assert.ok(sources[0].stopped);
    assert.equal(read().loopAudio, undefined);
    assert.equal(read().clockSeconds, undefined);
    assert.equal(read().baseMs, undefined);
});

test("chart music trims the running loop and media equally without overriding mute", async test => {
    const { mixer, sources, options } = await mixerTest(test, undefined, { musicOffset: -12 });
    await prepare(mixer);
    mixer.sync(section, true);
    const [voice] = sources;
    assert.equal(voice.gain.gain.value, 0.58);
    assert.equal(music.volume, 0.58);
    for (const [volume, offset, level] of [[80, -15, 0.65], [90, 25, 1], [0, 20, 0]]) {
        options.music = volume;
        options.musicOffset = offset;
        mixer.volume();
        assert.equal(music.volume, level);
        if (level) {
            assert.equal(voice.gain.gain.value, level);
            assert.equal(sources.length, 1);
        } else assert.ok(voice.stopped);
    }
    options.music = 20;
    options.musicOffset = -50;
    assert.equal(mixer.musicPercent(), 0);
});

test("the same source spans a late lap reply and both clocks stay on the rendered samples", async (test) => {
    const { mixer, audio, sources, events, tick, options } = await mixerTest(test);
    await prepare(mixer);
    mixer.sync(section, true);
    assert.equal(music.paused, true);
    assert.equal(mixer.starting, false);
    const [voice] = sources;
    assert.equal(voice.loop, true);
    assert.equal(voice.offset, 0);
    assert.equal(voice.buffer.duration, 0.25);
    assert.ok(voice.buffer.samples[0].every((sample) => sample === 1));
    assert.equal(voice.gain.gain.value, 0.7);
    options.music = 31;
    mixer.volume();
    assert.equal(voice.gain.gain.value, 0.31);
    tick(800);
    audio.currentTime += 0.125;
    const frame = { ...section, position: 0.25, at: 0.25, visual: 0.25 };
    const sample = mixer.sampleFrame();
    assert.equal(sample.now, 0.125);
    assert.equal(sample.audible, undefined);
    audio.currentTime += 0.015625;
    const report = mixer.frameAudio(frame, sample);
    assert.equal(report.buffered, 0.25);
    assert.equal(report.leadMs, -15.625);
    assert.equal(report.clockSeconds, sample.now + 0.015625);
    mixer.syncFrame(frame, sample);
    assert.equal(mixer.elapsed, 0.015625);
    audio.currentTime += 0.125;
    assert.ok(mixer.holdLoop());
    assert.equal(voice.stopped, undefined);
    audio.currentTime += 0.5;
    const back = { ...section, position: 0.140625, at: 0.140625, laps: 3 };
    mixer.sync(back);
    mixer.cues(back, [[0.12], [0.125], [0.16], [0.375]]);
    assert.equal(tones.length, 2);
    assert.equal(sources.length, 1);
    assert.equal(events.decodes, 1);
    assert.equal(mixer.time, 0.765625);
    mixer.pause();
    assert.ok(voice.stopped && voice.disconnected && voice.gain.disconnected);
    assert.equal(mixer.time, 0.765625);
    audio.currentTime += 10;
    tick(1000);
    assert.equal(mixer.time, 1.765625);
    assert.equal(events.interrupted, 0);
});

test("seek, resume and pitch-follow speed changes reuse only the selected audio", async (test) => {
    const { mixer, sources, events } = await mixerTest(test, undefined, { pitch: false });
    await prepare(mixer);
    mixer.sync(section, true);
    const seek = { ...section, position: 0.25, rate: 1.5 };
    mixer.sync(seek, true);
    assert.equal(sources[0].stopped, true);
    assert.equal(sources[1].buffer, sources[0].buffer);
    assert.equal(sources[1].playbackRate.value, 1.5);
    assert.equal(sources[1].offset, 0.125);
    mixer.pause();
    mixer.sync({ ...seek, playing: false }, true);
    assert.equal(music.currentTime, 0.25);
    mixer.sync(seek, true);
    assert.equal(sources.length, 3);
    assert.equal(events.decodes, 1);
    mixer.sync({ ...section, position: 0.4 }, true);
    assert.equal(sources[2].stopped, true);
    assert.equal(music.currentTime, 0.4);
    assert.equal(music.paused, false);
    mixer.sync(section, true);
    assert.equal(sources.length, 4);
    assert.equal(music.paused, true);
    mixer.sync({ ...section, loop: null }, true);
    assert.equal(sources[3].stopped, true);
    assert.equal(music.paused, false);
});

test("a short wait holds the head, cancellation never starts an old source", async (test) => {
    const gate = Promise.withResolvers();
    const { mixer, sources, events, tick } = await mixerTest(test, gate.promise);
    mixer.sync(section, true);
    assert.equal(mixer.starting, true);
    assert.equal(music.paused, true);
    tick(80);
    assert.equal(mixer.time, 0);
    assert.equal(events.ready, 0);
    mixer.pause();
    gate.resolve();
    await setImmediate();
    tick(500);
    assert.equal(sources.length, 0);
    assert.equal(events.ready, 0);
    mixer.sync(section, true);
    assert.equal(sources.length, 1);
    mixer.clear();
    tick(4000);
    assert.equal(sources[0].stopped, true);
    assert.equal(events.interrupted, 0);
});

test("a pause after loop preparation cannot start an unconfirmed cut on resume", async (test) => {
    const gate = Promise.withResolvers();
    const { mixer, sources, tick, events } = await mixerTest(test, gate.promise);
    mixer.sync(section, true);
    tick(80);
    gate.resolve();
    await setImmediate();
    tick(20);
    assert.equal(events.ready, 1);
    assert.equal(mixer.time, 0);
    mixer.pause();
    mixer.sync({ ...section, playing: false }, true);
    tick(200);
    assert.equal(mixer.starting, false);
    assert.equal(sources.length, 0);
    assert.equal(events.ready, 1);
    mixer.sync({ ...section, position: 0.3125 }, true);
    assert.equal(sources.length, 1);
    assert.equal(sources[0].offset, 0.1875);
});

test("a slow decode leaves the current native lap alone until a fresh start", async (test) => {
    const gate = Promise.withResolvers();
    const { mixer, sources, events, tick } = await mixerTest(test, gate.promise);
    mixer.sync(section, true);
    tick(400);
    assert.equal(events.ready, 0);
    tick(650);
    assert.equal(events.ready, 1);
    tick(32);
    assert.equal(mixer.time, 0);
    mixer.sync(section);
    assert.equal(music.paused, false);
    music.currentTime = 0.14;
    tick(20);
    gate.resolve();
    await setImmediate();
    mixer.sync({ ...section, position: 0.15 });
    assert.equal(music.paused, false);
    assert.equal(sources.length, 0);
    mixer.holdLoop();
    mixer.sync({ ...section, laps: 1 });
    assert.equal(sources.length, 1);
    assert.equal(music.paused, true);
});

test("audio interruption, output changes and frozen rendering retire a looping source", async (test) => {
    const { mixer, audio, sources, events, tick } = await mixerTest(test);
    await prepare(mixer);
    mixer.sync(section, true);
    audio.state = "interrupted";
    audio.onstatechange();
    assert.equal(events.interrupted, 1);
    audio.state = "running";
    audio.onstatechange();
    assert.equal(sources.length, 1);
    mixer.sync(section, true);
    audio.onsinkchange();
    assert.equal(events.interrupted, 2);
    mixer.sync(section, true);
    audio.currentTime += 0.15;
    tick(3000);
    assert.equal(events.interrupted, 2);
    tick(3000);
    assert.equal(events.interrupted, 3);
    assert.ok(sources.every((source) => source.stopped && source.disconnected));
});

test("discard intermediate ranges without a second concurrent full-song decode", async (test) => {
    const gate = Promise.withResolvers();
    const { mixer, events, sources } = await mixerTest(test, gate.promise);
    await prepare(mixer);
    assert.equal(events.decodes, 1);
    await prepare(mixer, { ...section, loop: [0.25, 0.375] });
    const last = { ...section, loop: [0.125, 0.1875] };
    await prepare(mixer, last);
    assert.equal(events.decodes, 1);
    gate.resolve();
    await setImmediate();
    assert.equal(events.decodes, 2);
    mixer.sync(last, true);
    assert.equal(sources.length, 1);
    assert.equal(sources[0].buffer.duration, 0.0625);
});

test("changing speed during a pending decode stretches only the last request from that decode", async (test) => {
    const gate = Promise.withResolvers();
    const { mixer, events, sources } = await mixerTest(test, gate.promise);
    const stretch = test.mock.method(Client.prototype, "call", async (_, { left, rate }) => {
        assert.equal(rate, 1.5);
        return { samples: left.slice(0, left.length / rate) };
    });
    await prepare(mixer);
    await prepare(mixer, { ...section, rate: 2 });
    const last = { ...section, rate: 1.5 };
    await prepare(mixer, last);
    assert.equal(stretch.mock.callCount(), 0);
    gate.resolve();
    await setImmediate();
    mixer.sync(last, true);
    assert.equal(events.decodes, 1);
    assert.equal(stretch.mock.callCount(), 1);
    assert.equal(sources[0].buffer.length, RATE / 6);
});

test("a pitch worker can own its input without losing or changing the original section", async (test) => {
    const { mixer, events, sources, options } = await mixerTest(test);
    const rates = [];
    test.mock.method(Client.prototype, "call", async (type, args, transfer) => {
        assert.equal(type, "stretchLoop");
        const { left, rate } = structuredClone(args, { transfer });
        assert.equal(args.left.byteLength, 0);
        assert.equal(left.length, RATE / 4);
        assert.ok(left.every((sample) => sample === 1));
        rates.push(rate);
        left.fill(0);
        return { samples: new Float32Array(left.length / rate).fill(rate) };
    });
    const play = async (rate) => {
        const state = { ...section, rate };
        await prepare(mixer, state);
        mixer.sync(state, true);
        return sources.at(-1).buffer;
    };
    assert.equal((await play(2)).length, RATE / 8);
    const original = await play(1);
    assert.equal((await play(0.5)).length, RATE / 2);
    options.pitch = false;
    assert.equal(await play(0.5), original);
    assert.ok(original.samples[0].every((sample) => sample === 1));
    assert.equal(events.decodes, 1);
    assert.deepEqual(rates, [2, 0.5]);
    await prepare(mixer, { ...section, loop: null });
    assert.notEqual(await play(1), original);
    assert.equal(events.decodes, 2);
});

test("a short loop at a typed rate between the listed ones is stretched or resampled (D814)", async (test) => {
    const { mixer, sources, options } = await mixerTest(test);
    const rates = [];
    test.mock.method(Client.prototype, "call", async (_, { left, rate }) => {
        rates.push(rate);
        return { samples: new Float32Array(Math.round(left.length / rate)).fill(rate) };
    });
    for (const rate of [0.83, 1.37]) {
        const state = { ...section, rate };
        await prepare(mixer, state);
        mixer.sync(state, true);
        const { buffer, playbackRate } = sources.at(-1);
        assert.equal(buffer.length, Math.round(RATE / 4 / rate), String(rate));
        assert.equal(buffer.samples[0][0], Math.fround(rate));
        // Only the rounding of the stretched length is made up by the playback rate.
        assert.ok(Math.abs((playbackRate.value ?? 1) - 1) < 1e-4, String(playbackRate.value));
    }
    assert.deepEqual(rates, [0.83, 1.37]);
    // Following the speed plays the original section at the typed rate instead.
    options.pitch = false;
    const state = { ...section, rate: 1.37 };
    await prepare(mixer, state);
    mixer.sync(state, true);
    assert.equal(sources.at(-1).playbackRate.value, 1.37);
    assert.equal(sources.at(-1).buffer.length, RATE / 4);
    assert.deepEqual(rates, [0.83, 1.37]);
});

test("a small pitch worker survives original speed and expires after the last request", async (test) => {
    const { mixer, tick } = await mixerTest(test);
    const workers = [];
    const disposed = test.mock.method(Client.prototype, "dispose");
    test.mock.method(Client.prototype, "call", async function(_, { left, rate }) {
        workers.push(this);
        return { samples: new Float32Array(left.length / rate), wasmBytes: 8 * 1024 * 1024 };
    });
    const set = (rate) => prepare(mixer, { ...section, rate });
    await set(2);
    await set(1);
    tick(4000);
    assert.equal(disposed.mock.callCount(), 0);
    await set(0.5);
    assert.equal(workers.length, 2);
    assert.equal(workers[0], workers[1]);
    tick(1500);
    assert.equal(disposed.mock.callCount(), 0);
    tick(3500);
    assert.equal(disposed.mock.callCount(), 1);
    assert.equal(disposed.mock.calls[0].this, workers[0]);
    await set(2);
    assert.notEqual(workers[2], workers[0]);
    await prepare(mixer, { ...section, loop: null });
    assert.equal(disposed.mock.calls[1].this, workers[2]);
    tick(6000);
    assert.equal(disposed.mock.callCount(), 2);
});

test("a throttled idle timer cannot extend a pitch worker's lifetime", async (test) => {
    const { mixer, events, tick } = await mixerTest(test);
    const disposed = test.mock.method(Client.prototype, "dispose");
    const jobs = test.mock.method(Client.prototype, "call", async (_, { left }) =>
        ({ samples: left, wasmBytes: 1024 }));
    await prepare(mixer, { ...section, rate: 2 });
    tick(0, 5000);
    await prepare(mixer, { ...section, rate: 0.5 });
    assert.equal(disposed.mock.callCount(), 1);
    assert.equal(disposed.mock.calls[0].this, jobs.mock.calls[0].this);
    assert.notEqual(jobs.mock.calls[0].this, jobs.mock.calls[1].this);
    assert.equal(events.decodes, 1);
    tick(4999);
    assert.equal(disposed.mock.callCount(), 1);
    tick(1);
    assert.equal(disposed.mock.calls[1].this, jobs.mock.calls[1].this);
});

test("suspension releases a busy pitch worker after saving its result", async (test) => {
    const { mixer, events, sources, tick } = await mixerTest(test);
    const gate = Promise.withResolvers();
    const disposed = test.mock.method(Client.prototype, "dispose");
    const jobs = test.mock.method(Client.prototype, "call", async (_, { left, rate }) => {
        await gate.promise;
        return { samples: new Float32Array(left.length / rate), wasmBytes: 1024 };
    });
    const fast = { ...section, rate: 2 };
    await prepare(mixer, fast);
    assert.equal(jobs.mock.callCount(), 1);
    mixer.releasePitchWorker();
    assert.equal(disposed.mock.callCount(), 0);
    gate.resolve();
    await setImmediate();
    assert.equal(disposed.mock.calls[0].this, jobs.mock.calls[0].this);
    mixer.sync(fast, true);
    assert.equal(sources[0].buffer.length, RATE / 8);
    assert.equal(jobs.mock.callCount(), 1);
    await prepare(mixer, { ...section, rate: 0.5 });
    assert.notEqual(jobs.mock.calls[0].this, jobs.mock.calls[1].this);
    assert.equal(disposed.mock.callCount(), 1);
    mixer.releasePitchWorker();
    mixer.releasePitchWorker();
    tick(6000);
    assert.equal(disposed.mock.callCount(), 2);
    assert.equal(disposed.mock.calls[1].this, jobs.mock.calls[1].this);
    assert.equal(events.decodes, 1);
});

test("late rate changes cannot leave a pitch worker idle off screen", async (test) => {
    const { mixer, events } = await mixerTest(test);
    const disposed = test.mock.method(Client.prototype, "dispose");
    test.mock.method(Client.prototype, "call", async (_, { left }) => ({ samples: left, wasmBytes: 1024 }));
    test.after(() => {
        delete document.hidden;
        delete elements.player.hidden;
    });
    document.hidden = true;
    await prepare(mixer, { ...section, rate: 2 });
    assert.equal(disposed.mock.callCount(), 1);
    document.hidden = false;
    elements.player.hidden = true;
    await prepare(mixer, { ...section, rate: 0.5 });
    assert.equal(disposed.mock.callCount(), 2);
    elements.player.hidden = false;
    await prepare(mixer, { ...section, rate: 2 });
    assert.equal(disposed.mock.callCount(), 2);
    assert.equal(events.decodes, 1);
});

test("an idle timeout cannot terminate a second job, but changing tempo can", async (test) => {
    const { mixer, tick, sources } = await mixerTest(test);
    const gate = Promise.withResolvers();
    const workers = [];
    const disposed = test.mock.method(Client.prototype, "dispose");
    test.mock.method(Client.prototype, "call", async function(_, { left, rate }) {
        workers.push(this);
        if (workers.length === 2) await gate.promise;
        return { samples: new Float32Array(left.length / rate), wasmBytes: 1024 };
    });
    await prepare(mixer, { ...section, rate: 2 });
    tick(4500);
    await prepare(mixer, { ...section, rate: 0.5 });
    assert.equal(workers[1], workers[0]);
    tick(1000);
    assert.equal(disposed.mock.callCount(), 0);
    const latest = { ...section, rate: 1.5 };
    await prepare(mixer, latest);
    assert.equal(disposed.mock.calls[0].this, workers[0]);
    gate.resolve();
    await setImmediate();
    assert.equal(disposed.mock.callCount(), 1);
    assert.notEqual(workers[2], workers[0]);
    mixer.sync(latest, true);
    assert.equal(sources[0].buffer.length, RATE / 6);
});

test("large and failed pitch jobs release their worker and a new selection forgets idle workers", async (test) => {
    const { mixer, tick } = await mixerTest(test);
    const workers = [];
    const disposed = test.mock.method(Client.prototype, "dispose");
    test.mock.method(console, "warn", () => {});
    test.mock.method(Client.prototype, "call", async function(_, { left, rate }) {
        workers.push(this);
        if (workers.length === 2) throw Error("failed");
        const wasmBytes = workers.length === 1 ? 8 * 1024 * 1024 + 1 : 1024;
        return { samples: new Float32Array(left.length / rate), wasmBytes };
    });
    for (const rate of [2, 0.5, 1.5]) await prepare(mixer, { ...section, rate });
    assert.equal(disposed.mock.callCount(), 2);
    assert.equal(new Set(workers).size, 3);
    await prepare(mixer, { ...section, loop: [0, 0.125], rate: 2 });
    assert.equal(disposed.mock.calls[2].this, workers[2]);
    assert.notEqual(workers[2], workers[3]);
    mixer.clear();
    tick(5000);
    assert.equal(disposed.mock.calls[3].this, workers[3]);
    assert.equal(disposed.mock.callCount(), 4);
});

test("switching songs during a decode never reuses an identically timed crop", async (test) => {
    const gate = Promise.withResolvers();
    const { mixer, events, sources } = await mixerTest(test, gate.promise);
    await prepare(mixer);
    const peaks = Promise.withResolvers();
    const second = new Uint8Array(16).fill(42);
    await mixer.load({ media: { music: "another.wav" } }, { music: second }, () => {}, peaks.resolve);
    music.duration = 0.5;
    music.onloadedmetadata();
    await peaks.promise;
    await prepare(mixer);
    assert.equal(events.decodes, 1);
    gate.resolve();
    await setImmediate();
    mixer.sync(section, true);
    assert.equal(events.decodes, 2);
    assert.equal(sources.length, 1);
    assert.equal(sources[0].buffer.length, RATE / 4);
    assert.ok(sources[0].buffer.samples[0].every(sample => sample === 0.25));
});

test("a stale pitch worker is terminated and cannot override the user's latest tempo", async (test) => {
    const { mixer, sources } = await mixerTest(test);
    const jobs = [];
    test.mock.method(Client.prototype, "call", function(type, args, transfer) {
        const job = Promise.withResolvers();
        jobs.push({ ...job, worker: this, type, args, transfer });
        return job.promise;
    });
    const disposed = test.mock.method(Client.prototype, "dispose");
    await prepare(mixer, { ...section, rate: 2 });
    const [old] = jobs;
    assert.equal(old.type, "stretchLoop");
    assert.equal(old.transfer[0], old.args.left.buffer);
    const next = { ...section, rate: 0.5 };
    await prepare(mixer, next);
    assert.equal(disposed.mock.calls[0].this, old.worker);
    old.resolve({ samples: new Float32Array(RATE / 8) });
    await setImmediate();
    assert.equal(jobs.length, 2);
    assert.equal(disposed.mock.callCount(), 1);
    jobs[1].resolve({ samples: new Float32Array(RATE / 2).fill(0.5) });
    await setImmediate();
    mixer.sync(next, true);
    assert.equal(sources.length, 1);
    assert.equal(sources[0].buffer.duration, 0.5);
    assert.equal(sources[0].playbackRate.value, 1);
    assert.equal(sources[0].buffer.samples[0][0], 0.5);
});

test("a failed or unsupported loop uses native music without retrying on each lap", async (test) => {
    const { mixer, audio, sources, events } = await mixerTest(test);
    const warnings = test.mock.method(console, "warn", () => {});
    const attempt = test.mock.method(audio, "createBufferSource", () => { throw Error("private name"); });
    await prepare(mixer);
    mixer.sync(section, true);
    assert.equal(music.paused, false);
    mixer.holdLoop();
    mixer.sync({ ...section, laps: 1 });
    assert.equal(music.paused, false);
    assert.equal(attempt.mock.callCount(), 1);
    assert.equal(warnings.mock.callCount(), 1);
    assert.doesNotMatch(JSON.stringify(warnings.mock.calls[0].arguments), /private name/);
    for (const loop of [[-0.1, 0.3], [0.25, 0.55], [0.1, 0.1]]) {
        mixer.sync({ ...section, loop }, true);
        assert.equal(music.paused, false);
    }
    music.muted = true;
    mixer.sync(section, true);
    assert.equal(mixer.starting, false);
    assert.equal(sources.length, 0);
    assert.equal(events.decodes, 1);
});

test("a ready clip starts at the requested position after the cold worker finishes", async (test) => {
    const gate = Promise.withResolvers();
    const { mixer, sources, events, tick } = await mixerTest(test, gate.promise);
    const state = { ...section, position: 0.25 };
    mixer.sync(state, true);
    tick(450);
    assert.equal(mixer.time, 0);
    assert.equal(music.paused, true);
    gate.resolve();
    await setImmediate();
    tick(20);
    assert.equal(events.ready, 1);
    // The host may read the clock on a later tick than the readiness callback.
    // Rust integrates elapsed time from the requested start, even on a "state" read.
    tick(12);
    const now = mixer.time;
    assert.equal(now, 0);
    tick(9);
    mixer.sync({ ...state, position: state.position + now * state.rate }, false, now);
    assert.equal(mixer.starting, false);
    assert.equal(music.paused, true);
    assert.equal(sources[0].offset, 0.125);
    assert.equal(mixer.time, 0);
});

test("if a worker cannot receive the compiled module it gets one ordinary load with intact samples", async (test) => {
    const compiled = {};
    const attempts = [];
    globalThis.Worker = class extends EventTarget {
        postMessage({ serial, type, requestModule, compiled: code, left }, transfer) {
            if (code) {
                assert.equal(code, compiled);
                attempts.push(type);
                throw new DOMException("unavailable", "DataCloneError");
            }
            if (left) {
                attempts.push(type);
                assert.equal(transfer[0], left.buffer);
                assert.deepEqual([...left], [0.25, 0.5]);
            }
            queueMicrotask(() => {
                if (requestModule) this.onmessage({ data: { compiled } });
                this.onmessage({ data: { serial, value: type } });
            });
        }
        terminate() {}
    };
    test.after(() => { delete globalThis.Worker; });
    const chart = new Client();
    const clip = new Client();
    assert.equal(await chart.call("open"), "open");
    const left = new Float32Array([0.25, 0.5]);
    assert.equal(await clip.call("stretchLoop", { left }, [left.buffer]), "stretchLoop");
    assert.deepEqual(attempts, ["stretchLoop", "stretchLoop"]);
    chart.dispose();
    clip.dispose();
});

test("refill by audio time across A while drawing and the next worker reply are both late", async (test) => {
    const { mixer, audio, tick } = await mixerTest(test);
    await prepare(mixer);
    const cues = [[0.12], [0.125], [0.125], [0.35], [0.375], [0.4]];
    mixer.sync(section, true);
    mixer.cues(section, cues);
    assert.deepEqual(tones.map(({ when }) => when), [2]);
    // The page clock and timer are well past B. The audio has 50 ms still to play.
    audio.currentTime = 2.2;
    tick(520);
    assert.deepEqual(tones.map(({ when }) => when), [2, 2.225, 2.25]);
    audio.currentTime = 2.26;
    mixer.holdLoop();
    assert.equal(tones[1].source.stopAt, 2.225 + 0.06);
    assert.equal(tones[2].source.stopAt, 2.25 + 0.06);
    const back = { ...section, at: 0.135, position: 0.135, laps: 1 };
    audio.currentTime = 2.36;
    mixer.sync(back, false, 0.26);
    mixer.cues(back, cues, mixer.elapsed);
    assert.equal(tones.length, 3);
    audio.currentTime = 2.42;
    tick(100);
    assert.deepEqual(tones.map(({ when }) => when), [2, 2.225, 2.25, 2.475, 2.5]);
    mixer.pause();
    assert.ok(tones.every(({ source }) => source.stopAt === undefined));
    tick(500);
    assert.equal(tones.length, 5);
});

test("a seek, auto change and loop exit each cancel future laps of the previous queue", async (test) => {
    const { mixer, audio, tick } = await mixerTest(test);
    const fast = { ...section, rate: 1, loop: [0.125, 0.1875] };
    await prepare(mixer, fast);
    const sounds = [[0.125], [0.14], [0.1875]];
    mixer.sync(fast, true);
    mixer.cues(fast, sounds);
    assert.equal(tones.length, 4);
    mixer.sync({ ...fast, at: 0.16, position: 0.16 }, true);
    assert.ok(tones.every(({ source }) => source.stopAt === undefined));
    mixer.cues(fast, sounds);
    assert.equal(tones.length, 6);
    assert.ok(Math.abs(tones[4].when - 2.0275) < 1e-9);
    mixer.cancel();
    mixer.cues({ ...fast, auto: false }, sounds);
    audio.currentTime += 0.04;
    tick(80);
    assert.equal(tones.length, 6);
    mixer.cues(fast, sounds);
    assert.ok(tones.length > 6);
    assert.ok(tones.slice(6).every(({ when }) => when >= audio.currentTime));
    mixer.sync({ ...fast, loop: null }, true);
    assert.ok(tones.every(({ source }) => source.stopAt === undefined));
});

async function pendingWaveform(test, { delay, rejected, seconds = 0.5, frames = 6000 } = {}) {
    const playback = await mixerTest(test);
    const { mixer } = playback;
    const hold = Promise.withResolvers();
    const peaks = Promise.withResolvers();
    // Reopen a standard mono WAV as a fresh input with no recovery metadata.
    const input = await temporaryPcm(new Uint8Array(8), { duration: 0.5, channels: 1 }, () => true);
    const lengths = [];
    test.mock.method(OfflineAudioContext.prototype, "decodeAudioData", async function(buffer) {
        let length = frames;
        if (this.rate === RATE) {
            length = (buffer.byteLength - 44) / 2;
            lengths.push(length);
            await delay;
            if (rejected && length < RATE / 2) throw Error("short input rejected");
        } else {
            await hold.promise;
        }
        const samples = new Float32Array(length).fill(1);
        return {
            length, sampleRate: this.rate, duration: length / this.rate, numberOfChannels: 1,
            getChannelData: () => samples,
        };
    });
    await mixer.load({ media: { music: "known.wav" } }, { music: input }, () => {}, peaks.resolve);
    music.duration = seconds;
    music.onloadedmetadata();
    const finish = async () => {
        hold.resolve();
        await peaks.promise;
        await setImmediate();
    };
    return { ...playback, lengths, finish, release: hold.resolve };
}

test("a verified file can play a short loop before the waveform without restarting on confirmation", async (test) => {
    const { mixer, sources, lengths, finish } = await pendingWaveform(test);
    await prepare(mixer);
    assert.deepEqual(lengths, [RATE / 4]);
    mixer.sync(section, true);
    assert.equal(sources.length, 1);
    await finish();
    mixer.sync({ ...section, laps: 1 });
    assert.deepEqual(lengths, [RATE / 4]);
    assert.equal(sources.length, 1);
    assert.ok(!sources[0].stopped);
});

test("confirming a waveform during the first crop does not issue a second decode", async (test) => {
    const gate = Promise.withResolvers();
    const { mixer, sources, lengths, finish } = await pendingWaveform(test, { delay: gate.promise });
    await prepare(mixer);
    assert.deepEqual(lengths, [RATE / 4]);
    await finish();
    gate.resolve();
    await setImmediate();
    mixer.sync(section, true);
    assert.deepEqual(lengths, [RATE / 4]);
    assert.equal(sources.length, 1);
});

test("a doubtful duration waits for waveform analysis and a conflicting waveform rules out a crop", async (test) => {
    const { mixer, lengths, finish } = await pendingWaveform(test, { seconds: 1, frames: 7200 });
    await prepare(mixer);
    assert.deepEqual(lengths, []);
    await finish();
    assert.deepEqual(lengths, [RATE / 2]);
});

test("only the verified waveform may retry a rejected early section with the full track", async (test) => {
    test.mock.method(console, "warn", () => {});
    const { mixer, sources, lengths, finish } = await pendingWaveform(test, { rejected: true });
    await prepare(mixer);
    assert.deepEqual(lengths, [RATE / 4]);
    await finish();
    mixer.sync(section, true);
    assert.equal(sources[0].buffer.length, RATE / 4);
    assert.deepEqual(lengths, [RATE / 4, RATE / 2]);
});

test("a late rejection after waveform confirmation retries the full track once", async (test) => {
    test.mock.method(console, "warn", () => {});
    const gate = Promise.withResolvers();
    const { mixer, sources, lengths, finish } = await pendingWaveform(test, { delay: gate.promise, rejected: true });
    await prepare(mixer);
    await finish();
    assert.deepEqual(lengths, [RATE / 4]);
    gate.resolve();
    await setImmediate();
    mixer.sync(section, true);
    assert.equal(sources[0].buffer.length, RATE / 4);
    assert.deepEqual(lengths, [RATE / 4, RATE / 2]);
});

test("a conflicting waveform invalidates the early crop even when the duration originally matched", async (test) => {
    const { mixer, sources, lengths, finish } = await pendingWaveform(test, { frames: 7200 });
    await prepare(mixer);
    assert.deepEqual(lengths, [RATE / 4]);
    await finish();
    mixer.sync(section, true);
    assert.equal(sources[0].buffer.length, RATE / 4);
    assert.deepEqual(lengths, [RATE / 4, RATE / 2]);
});

test("clearing a selection while its waveform is pending never restarts a failed crop", async (test) => {
    test.mock.method(console, "warn", () => {});
    const { mixer, lengths, finish } = await pendingWaveform(test, { rejected: true });
    await prepare(mixer);
    await prepare(mixer, { ...section, rate: 2 });
    await prepare(mixer, { ...section, loop: undefined });
    await finish();
    assert.deepEqual(lengths, [RATE / 4]);
});

test("a waveform finishing after close cannot retry or play the old selection", async (test) => {
    const gate = Promise.withResolvers();
    const { mixer, lengths, release, sources } = await pendingWaveform(test, { delay: gate.promise });
    await prepare(mixer);
    assert.deepEqual(lengths, [RATE / 4]);
    mixer.clear();
    release();
    gate.resolve();
    await setImmediate();
    assert.deepEqual(lengths, [RATE / 4]);
    assert.equal(sources.length, 0);
});

test("queued loop cues follow independent volume changes without restarting the loop", async (test) => {
    const { mixer, options, sources } = await mixerTest(test, undefined, { hits: 30, guide: 40 });
    await prepare(mixer);
    mixer.sync(section, true);
    mixer.cues(section, [[0.15]]);
    assert.equal(tones.length, 2);
    const [hit, guide] = tones.map(({ source }) => source);
    options.guide = 0;
    options.hits = 50;
    mixer.volume();
    assert.equal(tonePeak(guide), 0);
    assert.ok(Math.abs(tonePeak(hit) - 0.09) < 1e-8);
    assert.equal(sources.length, 1);
    assert.ok(!sources[0].stopped);
    assert.equal(tones.length, 2);
});

test("a shared loop voice follows Break and Tap once, without replaying the loop", async test => {
    const { mixer, options, sources } = await mixerTest(test, undefined, { hits: 50, guide: 40 });
    await prepare(mixer);
    mixer.sync(section, true);
    mixer.cues(section, [[0.15, 0, 0, -1, 0], [0.15, 0, 0, -1, 5]]);
    assert.equal(tones.length, 2);
    const [hit, guide] = tones.map(({ source }) => source);
    options["hitLevels.tap"] = 0;
    options["hitLevels.break"] = 150;
    mixer.volume();
    assert.ok(Math.abs(tonePeak(hit) - 0.135) < 1e-8);
    assert.ok(Math.abs(tonePeak(guide) - 0.072) < 1e-8);
    options["hitLevels.break"] = 0;
    mixer.volume();
    assert.equal(tonePeak(hit), 0);
    assert.equal(sources.length, 1);
    assert.ok(!sources[0].stopped);
    assert.equal(tones.length, 2);
});

test("fireworks at A repeat once per lap, never at B or on the guide bus", async test => {
    const { mixer, options, sources, audio, tick } = await mixerTest(test, undefined, { hits: 50, guide: 40 });
    await prepare(mixer);
    mixer.sync(section, true);
    const firework = { rate: RATE, pcm: new Float32Array(RATE / 5).fill(0.25) };
    const cues = playbackCues({ sounds: [], fireworkTimes: [0.125, 0.375], firework });
    mixer.cues(section, cues);
    assert.equal(sources.length, 2);
    assert.deepEqual(sources[1].buffer.samples[0], firework.pcm);
    assert.equal(sources[1].when, 2);
    assert.equal(sources[1].stopAt, 2.2);
    options["hitLevels.firework"] = 50;
    mixer.volume();
    assert.equal(sources[1].gain.output.gain.value, 0.5);
    audio.currentTime = 2.2;
    tick(300);
    assert.equal(sources.length, 3);
    assert.equal(sources[2].when, 2.25);
    assert.equal(sources[2].buffer, sources[1].buffer);
    assert.equal(sources[2].gain.output.gain.value, 0.5);
    assert.equal(tones.length, 0);
    mixer.pause();
    assert.ok(sources.every(source => source.stopped));
});

test("a single held voice reconnects at A, follows Touch during playback and stops with the loop", async test => {
    const { mixer, options, sources, audio, tick } = await mixerTest(test, undefined, { hits: 50, guide: 40 });
    await prepare(mixer);
    const riser = { rate: RATE, pcm: new Float32Array(RATE * 1.25), sustain: 1, release: 0.008 };
    mixer.setTouchHolds({ touchHolds: [[-1.25, 0.5]], riser });
    mixer.sync(section, true);
    mixer.cues(section, []);
    mixer.cues(section, []);
    assert.equal(sources.length, 2);
    const body = sources[1];
    assert.equal(body.loop, true);
    assert.equal(body.loopStart, 1);
    assert.equal(body.loopEnd, 1.25);
    assert.equal(body.when, 2);
    assert.equal(body.offset, 1.125);
    assert.equal(body.stopAt, 2.25);
    options["hitLevels.touch"] = 0;
    mixer.volume();
    assert.equal(body.gain.output.gain.value, 0);
    audio.currentTime = 2.2;
    options["hitLevels.touch"] = 125;
    mixer.volume();
    assert.equal(body.gain.output.gain.value, 1.25);
    tick(300);
    assert.equal(sources.length, 3);
    assert.equal(sources[2].when, 2.25);
    assert.equal(sources[2].offset, 1.125);
    assert.equal(sources[2].stopAt, 2.5);
    assert.equal(tones.length, 0);
    mixer.pause();
    assert.ok(sources.every(source => source.stopped));
});

test("the loop reads a numeric copy of optional browser underruns only on an active music clock", async (test) => {
    const { mixer, audio } = await mixerTest(test, undefined, { hits: 0, guide: 0 });
    await prepare(mixer);
    mixer.sync(section, true);
    const sample = mixer.sampleFrame();
    const read = () => mixer.frameAudio(section, sample);
    assert.equal(read().underruns, undefined);
    const stats = { underrunEvents: 3, underrunDuration: 0.125 };
    audio.playbackStats = stats;
    const copy = read().underruns;
    stats.underrunEvents = 4;
    assert.deepEqual(copy, { events: 3, seconds: 0.125 });
    assert.deepEqual(read().underruns, { events: 4, seconds: 0.125 });
    stats.underrunEvents = stats.underrunDuration = 0;
    assert.deepEqual(read().underruns, { events: 0, seconds: 0 });
    for (const events of [undefined, null, NaN, Infinity, -1, 1.5, "2", 2 ** 53]) {
        audio.playbackStats = { underrunEvents: events, underrunDuration: 0.125 };
        assert.equal(read().underruns, undefined);
    }
    for (const seconds of [undefined, null, NaN, Infinity, -1, "0", Number.MAX_VALUE]) {
        audio.playbackStats = { underrunEvents: 3, underrunDuration: seconds };
        assert.equal(read().underruns, undefined);
    }
    let accesses = 0;
    Object.defineProperty(audio, "playbackStats", { get() {
        accesses++;
        throw new DOMException("No counters", "NotAllowedError");
    } });
    assert.equal(read().underruns, undefined);
    assert.equal(accesses, 1);
    audio.state = "suspended";
    assert.equal(read().underruns, undefined);
    audio.state = "running";
    assert.equal(mixer.frameAudio({ ...section, resync: true }, sample).underruns, undefined);
    assert.equal(accesses, 1);
});
