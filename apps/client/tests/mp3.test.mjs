import assert from "node:assert/strict";
import test from "node:test";

import { frame, music, prefs } from "./media-fixture.mjs";
import { mp3Timing, retainedPadding } from "../web/mp3.mjs";
import { temporaryPcm } from "../web/pcm.mjs";

const { Mixer } = await import("../web/media.mjs");

function player(test) {
    const mixer = new Mixer(prefs);
    const ready = Promise.withResolvers();
    globalThis.OfflineAudioContext = class {
        decodeAudioData() { return ready.promise; }
    };
    test.after(() => {
        mixer.clear();
        delete globalThis.OfflineAudioContext;
    });
    return { mixer, ready };
}

function paddedMp3() {
    // MPEG-1 Layer III, mono at 48 kHz. 168 frames include a 576-sample
    // encoder delay and 960 samples of end padding around four seconds.
    const bytes = new Uint8Array(169 * 384);
    bytes.set([0xff, 0xfb, 0x94, 0xc0]);
    bytes.set(new TextEncoder().encode("Info"), 21);
    bytes.set([0, 0, 0, 1, 0, 0, 0, 168], 25);
    bytes.set(new TextEncoder().encode("LAME3.100"), 33);
    bytes.set([0x24, 0x03, 0xc0], 54);
    return bytes;
}

test("an MP3 player retaining priming uses song time for seeks, observations and the end", async (test) => {
    const { mixer, ready } = player(test);
    const info = { media: { music: "priming.mp3" } };
    const received = [], peaks = [];
    const start = 1105 / 48000;
    const length = 4.032;
    const duration = (value) => received.push(value);
    const waveform = (value) => peaks.push(value);
    await mixer.load(info, { music: paddedMp3() }, duration, waveform);
    music.duration = length;
    music.onloadedmetadata();
    assert.deepEqual(received, [4]);
    assert.equal(mixer.musicEnd, 4);
    mixer.sync({ ...frame, position: 0 }, true);
    assert.equal(music.currentTime, start);
    mixer.sync({ ...frame, position: 2 }, true);
    assert.equal(music.currentTime, 2 + start);
    assert.equal(mixer.audible(), 2);
    music.buffered = { length: 1, start: () => 0, end: () => length };
    test.after(() => { delete music.buffered; });
    const stats = mixer.frameAudio({ ...frame, visual: 2.01 }, { audible: 2 });
    assert.ok(Math.abs(stats.leadMs - 5) < 1e-6);
    assert.equal(stats.buffered, 2);
    music.currentTime = 4 + start;
    assert.equal(mixer.audible(), undefined);
    mixer.sync({ ...frame, position: 4 });
    assert.equal(music.paused, true);
    // Web Audio can already be gapless on a browser with an untrimmed media element.
    const decoded = new Float32Array(48000);
    decoded[12000] = 0.75;
    ready.resolve({ numberOfChannels: 1, getChannelData: () => decoded, duration: 4, sampleRate: 12000 });
    await new Promise(setImmediate);
    assert.equal(peaks[0].duration, 4);
    assert.equal(peaks[0].peaks[600], 0.75);
    await mixer.load(info, {}, duration, waveform, ["music"]);
    assert.deepEqual(received, [4, 4]);
    mixer.sync({ ...frame, position: 1 }, true);
    assert.equal(music.currentTime, 1 + start);
});

test("an already gapless MP3 stream leaves the browser cursor alone but trims raw waveform and PCM", async (test) => {
    const { mixer, ready } = player(test);
    const bytes = paddedMp3();
    const peaks = [];
    await mixer.load({ media: { music: "priming.mp3" } }, { music: bytes }, (v) => assert.equal(v, 4),
        (value) => peaks.push(value));
    music.duration = 4;
    music.onloadedmetadata();
    mixer.sync({ ...frame, position: 1.5 }, true);
    assert.equal(music.currentTime, 1.5);
    assert.equal(mixer.audible(), 1.5);
    const data = new Float32Array(168 * 1152);
    data[1104] = data[1105 + 192000] = 1;
    data[1105] = 0.5;
    data[1105 + 48000] = 0.75;
    data[1105 + 191999] = -0.25;
    ready.resolve({
        duration: 4.032, sampleRate: 48000, numberOfChannels: 1, length: data.length, getChannelData: () => data,
    });
    await new Promise(setImmediate);
    assert.equal(peaks[0].duration, 4);
    assert.equal(peaks[0].peaks[0], 0.5);
    assert.equal(peaks[0].peaks[600], 0.75);
    assert.equal(peaks[0].peaks.at(-1), 0.25);
    const copy = new DataView((await temporaryPcm(bytes, peaks[0], () => true)).buffer);
    assert.equal(copy.byteLength, 44 + 192000 * 2);
    assert.equal(copy.getInt16(44, true), 16384);
    assert.equal(copy.getInt16(44 + 48000 * 2, true), 24576);
    assert.equal(copy.getInt16(copy.byteLength - 2, true), -8192);
});


test("Xing after ID3 can describe MPEG-2 and MPEG-2.5 stereo with optional fields", () => {
    // Skip 130 bytes of ID3v2.4 metadata and its ten-byte footer.
    const metadata = 150;
    const bytes = new Uint8Array(metadata + 16384);
    bytes.set([0x49, 0x44, 0x33, 4, 0, 16, 0, 0, 1, 2]);
    const frame = bytes.subarray(metadata);
    frame.set([0xff, 0xf3, 0x80, 0]);
    frame.set(new TextEncoder().encode("Xing"), 21);
    frame.set([0, 0, 0, 15, 0, 0, 0, 32, 0, 0, 0x40, 0], 25);
    frame.set(new TextEncoder().encode("Lavc61.19"), 141);
    frame.set([0x24, 0x04, 0x38], 162);
    for (const [version, rate] of [[0xf3, 22050], [0xe3, 11025]]) {
        frame[1] = version;
        const timing = { rate, raw: 18432 / rate, start: 1105 / rate, duration: 16776 / rate };
        assert.deepEqual(mp3Timing(bytes), timing);
        assert.deepEqual(mp3Timing(frame), timing);
        assert.equal(retainedPadding(timing, timing.raw - 1 / rate, 48000), timing);
        assert.equal(retainedPadding(timing, timing.raw + 1 / 12000, 12000), timing);
        assert.equal(retainedPadding(timing, timing.duration, 48000), undefined);
        assert.equal(retainedPadding(timing, timing.raw + 0.002), undefined);
        assert.equal(retainedPadding(timing, NaN), undefined);
    }
    frame[35] = 0x41;
    assert.equal(mp3Timing(bytes), undefined);
    frame[35] = 0x40;
    bytes[8] = 128;
    assert.equal(mp3Timing(bytes), undefined);
});

test("missing, unknown or incomplete MPEG metadata never warrants cutting samples", () => {
    const bytes = paddedMp3();
    assert.deepEqual(mp3Timing(bytes), { rate: 48000, raw: 4.032, start: 1105 / 48000, duration: 4 });
    for (let length = 0; length < 384; ++length) {
        assert.equal(mp3Timing(bytes.subarray(0, length)), undefined);
    }
    assert.equal(mp3Timing(bytes.subarray(0, 768)), undefined);
    for (const [at, value] of [
        [0, 0], [1, 0xfe], [1, 0xeb], [2, 0xfc], [2, 0x9c], [2, 0], [2, 0xf4], [3, 0],
        [21, 0], [28, 0], [28, 17], [29, 1], [32, 0], [33, 0], [55, 0],
    ]) {
        const damaged = bytes.slice();
        damaged[at] = value;
        assert.equal(mp3Timing(damaged), undefined, "byte " + at);
    }
    assert.equal(retainedPadding(undefined, 4.032), undefined);
});
