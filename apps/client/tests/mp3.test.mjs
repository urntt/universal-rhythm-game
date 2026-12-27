import assert from "node:assert/strict";
import test from "node:test";

import { elements, frame, music, prefs } from "./media-fixture.mjs";
import { mp3Timing, retainedPadding, variableMp3 } from "../web/mp3.mjs";
import { temporaryPcm } from "../web/pcm.mjs";

const { Mixer, waveform } = await import("../web/media.mjs");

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
        const size = Math.floor(576 * 125 * 64 / rate);
        assert.deepEqual(mp3Timing(bytes), { ...timing, payload: [metadata + size, bytes.length] });
        assert.deepEqual(mp3Timing(frame), { ...timing, payload: [size, frame.length] });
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
    const timing = { rate: 48000, raw: 4.032, start: 1105 / 48000, duration: 4, payload: [384, bytes.length] };
    assert.deepEqual(mp3Timing(bytes), timing);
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

function decoded(rate, duration, offset = 0) {
    const samples = new Float32Array(Math.round(rate * duration));
    if (offset) {
        samples[offset - 1] = samples[offset + 4 * rate] = 1;
        samples[offset] = 0.5;
        samples[offset + 4 * rate - 1] = 0.75;
    }
    return { sampleRate: rate, duration, length: samples.length, numberOfChannels: 1, getChannelData: () => samples };
}

test("a short MP3 decode can recover the final peak from the audio frames alone", async (test) => {
    player(test);
    const bytes = paddedMp3(), reads = [];
    test.mock.method(OfflineAudioContext.prototype, "decodeAudioData", async (buffer) => {
        reads.push(buffer.byteLength);
        if (reads.length === 1) return decoded(12000, 3.97);
        if (reads.length === 2) return decoded(12000, 4.032, Math.round(1105 / 4));
        return decoded(48000, 4.032, 1105);
    });
    const wave = await waveform(bytes);
    assert.equal(wave.duration, 4);
    assert.equal(wave.peaks[0], 0.5);
    assert.equal(wave.peaks.at(-1), 0.75);
    const copy = new DataView((await temporaryPcm(bytes, wave, () => true)).buffer);
    assert.equal(copy.byteLength, 44 + 4 * 48000 * 2);
    assert.equal(copy.getInt16(44, true), 16384);
    assert.equal(copy.getInt16(copy.byteLength - 2, true), 24576);
    assert.deepEqual(reads, [bytes.length, bytes.length - 384, bytes.length - 384]);
    assert.deepEqual(bytes, paddedMp3());
});

test("an invalid MP3 retry keeps the original analysis and cannot leak padding into PCM", async (test) => {
    player(test);
    const original = decoded(12000, 3.95);
    const bytes = paddedMp3();
    let result;
    const read = test.mock.method(OfflineAudioContext.prototype, "decodeAudioData", async (buffer) => {
        if (buffer.byteLength === bytes.length) return original;
        if (!result) throw Error("not a supported stream");
        return result;
    });
    for (const value of [null, decoded(12000, 4.02)]) {
        result = value;
        const wave = await waveform(bytes);
        assert.equal(wave.duration, original.duration);
    }
    assert.equal(read.mock.callCount(), 4);
    result = decoded(12000, 4.032);
    const repaired = await waveform(bytes);
    result = decoded(48000, 4.01);
    assert.equal(await temporaryPcm(bytes, repaired, () => true), undefined);
    assert.equal(read.mock.callCount(), 7);
});

test("a switched song retires its short MP3 analysis before a second decoder can start", async (test) => {
    const { mixer, ready } = player(test);
    const read = test.mock.method(OfflineAudioContext.prototype, "decodeAudioData");
    await mixer.load({ media: { music: "old.mp3" } }, { music: paddedMp3() }, () => {}, () => assert.fail("stale"));
    music.duration = 4;
    music.onloadedmetadata();
    mixer.clear();
    ready.resolve(decoded(12000, 3.95));
    await new Promise(setImmediate);
    assert.equal(read.mock.callCount(), 1);
});

test("the full MP3 frame count controls the retry budget even for a short decode", async (test) => {
    player(test);
    // 32 kbit/s MPEG-1 frames at 48 kHz occupy at least 96 bytes.
    const bytes = new Uint8Array(384 + 96 * 30000);
    bytes.set(paddedMp3());
    new DataView(bytes.buffer).setUint32(29, 30000);
    assert.equal(mp3Timing(bytes).raw, 720);
    const original = { ...decoded(12000, 3.95), numberOfChannels: 2 };
    const read = test.mock.method(OfflineAudioContext.prototype, "decodeAudioData", async () => original);
    assert.equal((await waveform(bytes)).duration, 3.95);
    assert.equal(read.mock.callCount(), 1);
});

// One metadata frame followed by complete 48 kHz mono frames.
// The one-byte slot can vary even when the bitrate does not.
function framedMp3(variable = true, count = 168) {
    const frames = [];
    for (let index = 0; index < count; index++) {
        const high = variable && index % 3 === 1;
        const pad = index % 2;
        const frame = new Uint8Array((high ? 480 : 384) + pad);
        frame.set([0xff, 0xfb, (high ? 0xa4 : 0x94) + pad * 2, 0xc0]);
        frames.push(frame);
    }
    const bytes = new Uint8Array(frames.reduce((n, frame) => n + frame.length, 384));
    bytes.set(paddedMp3().subarray(0, 384));
    new DataView(bytes.buffer).setUint32(29, count);
    bytes.set(new TextEncoder().encode("Xing"), 21);
    let offset = 384;
    for (const frame of frames) {
        bytes.set(frame, offset);
        offset += frame.length;
    }
    return bytes;
}

test("only complete variable-rate audio frames with verified song time request a seek copy", async (test) => {
    player(test);
    let result = decoded(12000, 4);
    test.mock.method(OfflineAudioContext.prototype, "decodeAudioData", async () => result);
    const bytes = framedMp3();
    const wave = await waveform(bytes);
    assert.equal(wave.seekCopy, true);
    assert.equal(wave.framesOnly, false);
    const wrongCount = bytes.slice();
    new DataView(wrongCount.buffer).setUint32(29, 167);
    assert.equal(variableMp3(wrongCount, mp3Timing(wrongCount)), false);
    const badRate = bytes.slice();
    badRate[384 + 384 + 2] = 0xa2;
    const invalid = bytes.slice();
    invalid[invalid.length - 385] = 0;
    for (const other of [paddedMp3(), framedMp3(false), wrongCount, badRate, invalid, bytes.slice(0, -1)]) {
        assert.equal((await waveform(other)).seekCopy, false);
    }
    assert.equal((await waveform(bytes, Infinity, 10, () => false)).seekCopy, false);
    result = decoded(12000, 4.032, 276);
    assert.equal((await waveform(bytes)).seekCopy, true);
    result = decoded(12000, 4.008);
    assert.equal((await waveform(bytes)).seekCopy, false);
    result = decoded(48000, 3.992);
    assert.equal(await temporaryPcm(bytes, wave, () => true), undefined);
    result = decoded(48000, 4.032, 1105);
    const copy = new DataView((await temporaryPcm(bytes, wave, () => true)).buffer);
    assert.equal(copy.byteLength, 44 + 4 * 48000 * 2);
    assert.equal(copy.getInt16(44, true), 16384);
    assert.equal(copy.getInt16(copy.byteLength - 2, true), 24576);
    assert.deepEqual(bytes, framedMp3());
});

test("verified VBR stays native over the stereo preview budget", async (test) => {
    player(test);
    const bytes = framedMp3(true, 15000);
    const timing = mp3Timing(bytes);
    assert.equal(timing.raw, 360);
    assert.equal(variableMp3(bytes, timing), true);
    // Only the length and channel count are needed to decide the budget.
    const original = { ...decoded(12000, 0), numberOfChannels: 2, duration: timing.duration };
    const read = test.mock.method(OfflineAudioContext.prototype, "decodeAudioData", async () => original);
    assert.equal((await waveform(bytes)).seekCopy, false);
    assert.equal(read.mock.callCount(), 1);
});

async function mp3Stream(test, bytes = paddedMp3(), duration = 3.95) {
    const { mixer, ready } = player(test);
    const scheduler = globalThis.scheduler;
    globalThis.scheduler = { yield: async () => {} };
    test.after(() => {
        if (scheduler) globalThis.scheduler = scheduler;
        else delete globalThis.scheduler;
        delete music.error;
        delete music.currentSrc;
        delete music.networkState;
        music.readyState = 3;
        music.seeking = false;
    });
    const info = { media: { music: "vbr.mp3" } };
    const lengths = [], reads = [];
    const create = test.mock.method(URL, "createObjectURL");
    const revoke = test.mock.method(URL, "revokeObjectURL");
    test.mock.method(OfflineAudioContext.prototype, "decodeAudioData", async (buffer) => {
        reads.push(buffer.byteLength);
        if (reads.length === 1) return decoded(12000, duration);
        if (duration < 4 && reads.length === 2) return decoded(12000, 4.032, 276);
        return ready.promise;
    });
    const load = (keep = false) => mixer.load(info, keep ? {} : { music: bytes },
        (seconds) => lengths.push(seconds), () => {}, keep ? ["music"] : []);
    await load();
    const original = music.src;
    music.duration = 4;
    music.onloadedmetadata();
    const finish = async (duration = 4.032) => {
        ready.resolve(decoded(48000, duration, 1105));
        await new Promise(setImmediate);
    };
    return { mixer, load, original, finish, lengths, create, revoke, reads };
}

test("a VBR seek copy waits for pause and restores song time without a recovery warning", async (test) => {
    const { mixer, original, finish, create, revoke, reads } = await mp3Stream(test, framedMp3(), 4);
    elements.notice.textContent = "";
    mixer.sync({ ...frame, position: 2.25 }, true);
    await finish(4);
    assert.equal(music.src, original);
    assert.equal(music.paused, false);
    assert.equal(revoke.mock.callCount(), 0);
    mixer.pause();
    music.seeking = true;
    mixer.sync({ ...frame, position: 3.25, playing: false }, true);
    assert.equal(music.src, original);
    music.seeking = false;
    music.onseeked();
    assert.notEqual(music.src, original);
    const copy = create.mock.calls[1].arguments[0];
    assert.equal(copy.type, "audio/wav");
    assert.equal(copy.size, 44 + 2 * 4 * 48000);
    music.currentTime = 0;
    music.onloadedmetadata();
    assert.equal(music.currentTime, 3.25);
    assert.equal(revoke.mock.calls[0].arguments[0], original);
    assert.deepEqual(reads, [framedMp3().length, framedMp3().length]);
    assert.equal(elements.notice.textContent, "");
    assert.deepEqual(mixer.reusable, { music: "vbr.mp3" });
});

test("a VBR copy that fails to open warns about seeking and leaves the original playable", async (test) => {
    const { mixer, original, finish, revoke, reads } = await mp3Stream(test, framedMp3(), 4.032);
    await finish(4);
    const copy = music.src;
    assert.notEqual(copy, original);
    const paused = { ...frame, position: 1.75, playing: false, loop: [1.75, 2.25], rate: 1 };
    mixer.sync(paused, true);
    await new Promise(setImmediate);
    assert.equal(reads.length, 2);
    music.error = { code: 4 };
    music.onerror();
    assert.equal(music.src, original);
    assert.equal(revoke.mock.calls[0].arguments[0], copy);
    assert.match(elements.notice.textContent, /seek/i);
    assert.doesNotMatch(elements.notice.textContent, /cut short|unavailable/i);
    delete music.error;
    music.onloadedmetadata();
    await new Promise(setImmediate);
    assert.deepEqual(reads, Array(3).fill(framedMp3().length));
    mixer.sync({ ...frame, position: 1.75 }, true);
    assert.equal(mixer.audible(), 1.75);
});

test("a VBR length mismatch keeps the original without a false missing-tail notice", async (test) => {
    const { original, finish, create, reads } = await mp3Stream(test, framedMp3(), 4);
    elements.notice.textContent = "";
    await finish(3.99);
    assert.equal(music.src, original);
    assert.equal(create.mock.callCount(), 1);
    assert.equal(reads.length, 2);
    assert.match(elements.notice.textContent, /seek/i);
    assert.doesNotMatch(elements.notice.textContent, /cut short|unavailable/i);
});

test("a prepared seek copy opens after the final block even if the chart will never draw again", async (test) => {
    test.mock.timers.enable({ apis: ["setTimeout"] });
    const { mixer, original, finish } = await mp3Stream(test, framedMp3(), 4);
    mixer.sync({ ...frame, position: 3, rate: 1 }, true);
    await finish(4);
    music.currentTime = 3.99;
    const end = { ...frame, end: 4, position: 4, at: 4, playing: false, rate: 1 };
    mixer.syncFrame(end, mixer.sampleFrame());
    assert.equal(music.src, original);
    assert.equal(music.paused, false);
    test.mock.timers.tick(51);
    assert.equal(music.paused, true);
    music.onpause();
    assert.notEqual(music.src, original);
    music.onloadedmetadata();
    mixer.sync({ ...frame, position: 1 }, true);
    assert.equal(mixer.audible(), 1);
});

test("verified MP3 audio replaces a short decoder only while paused and restores the latest seek", async (test) => {
    const { mixer, original, finish, create, revoke, lengths, reads } = await mp3Stream(test);
    mixer.sync({ ...frame, position: 1.5 }, true);
    await finish();
    assert.equal(music.src, original);
    assert.equal(music.paused, false);
    assert.equal(music.currentTime, 1.5);
    assert.equal(revoke.mock.callCount(), 0);
    mixer.pause();
    mixer.sync({ ...frame, position: 2.125, playing: false }, true);
    assert.notEqual(music.src, original);
    assert.equal(create.mock.calls[1].arguments[0].type, "audio/wav");
    assert.equal(revoke.mock.callCount(), 0);
    music.currentTime = 0;
    music.onloadedmetadata();
    assert.equal(music.paused, true);
    assert.equal(music.currentTime, 2.125);
    assert.equal(revoke.mock.calls[0].arguments[0], original);
    assert.deepEqual(lengths, [4]);
    assert.equal(reads.length, 3);
    assert.match(elements.notice.textContent, /temporary/i);
    mixer.sync({ ...frame, position: 3.25 }, true);
    assert.equal(mixer.audible(), 3.25);
});

test("a failed MP3 improvement keeps the native file and reports the possible missing tail once", async (test) => {
    const { mixer, original, finish, create, revoke } = await mp3Stream(test);
    await finish();
    const copy = music.src;
    assert.notEqual(copy, original);
    music.error = { code: 4 };
    music.onerror();
    assert.equal(music.src, original);
    assert.equal(revoke.mock.calls[0].arguments[0], copy);
    assert.match(elements.notice.textContent, /end/i);
    assert.doesNotMatch(elements.notice.textContent, /unavailable/i);
    delete music.error;
    music.onloadedmetadata();
    mixer.sync({ ...frame, position: 1.25 }, true);
    assert.equal(mixer.audible(), 1.25);
    assert.equal(create.mock.callCount(), 2);
    assert.deepEqual(mixer.reusable, { music: "vbr.mp3" });
});

test("a new package discards both a pending MP3 correction and an unconfirmed fallback", async (test) => {
    const { mixer, load, original, finish, revoke, reads } = await mp3Stream(test);
    await load(true);
    await finish();
    const copy = music.src;
    assert.notEqual(copy, original);
    assert.equal(reads.length, 3);
    mixer.clear();
    const urls = revoke.mock.calls.map((call) => call.arguments[0]);
    assert.deepEqual(urls.sort(), [copy, original].sort());
});

test("a second decode with inconsistent MP3 samples never displaces the native source", async (test) => {
    const { original, finish, create } = await mp3Stream(test);
    await finish(4.012);
    assert.equal(create.mock.callCount(), 1);
    assert.equal(music.src, original);
    assert.match(elements.notice.textContent, /end/i);
});

test("a verified MP3 copy waits for an in-flight seek and is discarded if the user changes songs", async (test) => {
    const { mixer, original, finish, create, revoke } = await mp3Stream(test);
    music.seeking = true;
    mixer.sync({ ...frame, position: 1.25, playing: false }, true);
    await finish();
    assert.equal(music.src, original);
    assert.equal(create.mock.callCount(), 2);
    assert.equal(revoke.mock.callCount(), 0);
    const copy = create.mock.calls[1].result;
    mixer.clear();
    assert.deepEqual(revoke.mock.calls.map((call) => call.arguments[0]).sort(), [copy, original].sort());
    music.seeking = false;
    music.onseeked();
    assert.equal(music.hasAttribute("src"), false);
});

test("a stalled temporary MP3 copy reopens the original once after the pending seek settles", async (test) => {
    const { mixer, original, finish, reads } = await mp3Stream(test);
    music.seeking = true;
    mixer.sync({ ...frame, position: 1.25, playing: false }, true);
    await finish();
    music.seeking = false;
    music.onseeked();
    assert.notEqual(music.src, original);
    Object.assign(music, { readyState: 0, networkState: 2, currentSrc: music.src });
    music.onstalled();
    music.onstalled();
    assert.equal(music.src, original);
    Object.assign(music, { readyState: 3, currentSrc: music.src, duration: 4 });
    music.onloadedmetadata();
    assert.equal(music.currentTime, 1.25);
    assert.equal(reads.length, 3);
    assert.match(elements.notice.textContent, /end/i);
});

test("switching packages cancels optional full-rate MP3 conversion", async (test) => {
    const { mixer, finish, reads, create } = await mp3Stream(test);
    await new Promise(setImmediate);
    assert.equal(reads.length, 3);
    await mixer.load({ media: { music: "later.wav" } }, { music: new Uint8Array(4) }, () => {}, () => {});
    const later = music.src;
    await finish();
    assert.equal(music.src, later);
    assert.equal(create.mock.callCount(), 2);
    assert.notEqual(elements.notice.hidden, false);
});
