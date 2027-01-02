import assert from "node:assert/strict";
import test from "node:test";

import "./media-fixture.mjs";
import { loopSamples, RATE } from "../web/pcm.mjs";

const { waveform } = await import("../web/media.mjs");
const always = () => true;
const text = (word) => new TextEncoder().encode(word);

function chunk(tag, bytes) {
    const part = new Uint8Array(8 + bytes.length + bytes.length % 2);
    part.set(text(tag));
    new DataView(part.buffer).setUint32(4, bytes.length, true);
    part.set(bytes, 8);
    return part;
}

function music(channels, before = [], after = []) {
    const format = new Uint8Array(16);
    const view = new DataView(format.buffer);
    view.setUint16(0, 1, true);
    view.setUint16(2, channels, true);
    view.setUint32(4, RATE, true);
    view.setUint32(8, RATE * channels * 2, true);
    view.setUint16(12, channels * 2, true);
    view.setUint16(14, 16, true);
    const samples = new Uint8Array(20 * channels);
    const pcm = new DataView(samples.buffer);
    for (let i = 0; i < samples.length; i += 2) pcm.setInt16(i, i * 1543 - 32768, true);
    const parts = [chunk("fmt ", format), ...before, chunk("data", samples), ...after];
    const file = new Uint8Array(12 + parts.reduce((sum, p) => sum + p.length, 0));
    file.set(text("RIFF"));
    new DataView(file.buffer).setUint32(4, file.length - 8, true);
    file.set(text("WAVE"), 8);
    let offset = 12;
    for (const part of parts) {
        file.set(part, offset);
        offset += part.length;
    }
    return file;
}

function decoder(test, channels = 1) {
    // The actual decoder chooses how to scale positive PCM values. Return
    // distinguishable output so a direct, platform-specific conversion fails.
    const read = test.mock.fn(async (buffer) => {
        const data = new DataView(buffer);
        const length = buffer.byteLength >= 44 && data.getUint32(36) === 0x64617461
            ? data.getUint32(40, true) / (channels * 2) : 10;
        return {
            length, sampleRate: RATE, numberOfChannels: channels, duration: length / RATE,
            getChannelData: (i) => Float32Array.from({ length }, (_, j) => (j + 1) * (i ? -1 : 1)),
        };
    });
    globalThis.OfflineAudioContext = class {
        decodeAudioData = read;
    };
    test.after(() => { delete globalThis.OfflineAudioContext; });
    return read;
}

test("crop original stereo WAV data around metadata and keep the native decoder's scaling", async (test) => {
    const read = decoder(test, 2);
    const info = chunk("LIST", text("INFO"));
    const pad = chunk("JUNK", Uint8Array.of(1, 2, 3));
    const bytes = music(2, [info, pad], [pad]);
    const analysis = await waveform(bytes);
    const blob = new Blob([bytes]);
    const slice = test.mock.method(blob, "slice");
    const tracks = await loopSamples(blob, analysis, [8, 10], always);
    const start = 44 + info.length + pad.length + 8 * 4;
    assert.deepEqual(slice.mock.calls.map((call) => call.arguments), [[start, start + 8]]);
    assert.deepEqual(tracks.map((t) => [...t]), [[1, 2], [-1, -2]]);
    const clip = new Uint8Array(read.mock.calls[1].arguments[0]);
    assert.equal(clip.length, 56);
    assert.deepEqual(clip.slice(44, 52), bytes.slice(start, start + 8));
    assert.deepEqual(clip.slice(52), new Uint8Array(4));
    const view = new DataView(clip.buffer);
    assert.equal(view.getUint32(4, true), 48);
    assert.equal(view.getUint32(40, true), 12);
    assert.deepEqual(clip.slice(8, 36), bytes.slice(8, 36));
});

test("one sample needs only its own bytes, a whole-track selection needs no new header", async (test) => {
    const read = decoder(test);
    const bytes = music(1);
    const blob = new Blob([bytes]);
    const analysis = await waveform(bytes);
    const [track] = await loopSamples(blob, analysis, [0, 1], always);
    assert.deepEqual([...track], [1]);
    const padded = new Uint8Array(read.mock.calls[1].arguments[0]);
    assert.equal(padded.length, 54);
    assert.deepEqual(padded.slice(46), new Uint8Array(8));
    await loopSamples(blob, analysis, [0, 10], always);
    assert.deepEqual(new Uint8Array(read.mock.calls[2].arguments[0]), bytes);
    assert.equal(await loopSamples(blob, analysis, [9, 11], always), undefined);
});

test("tiny excerpts decode with silence outside the selected range without reading the rest of the song", async (t) => {
    const read = decoder(t, 2);
    const bytes = music(2);
    const blob = new Blob([bytes]);
    const slice = t.mock.method(blob, "slice");
    const analysis = await waveform(bytes);
    for (const [first, last] of [[0, 1], [9, 10], [7, 9], [4, 7]]) {
        const size = (last - first) * 4;
        const start = 44 + first * 4;
        const tracks = await loopSamples(blob, analysis, [first, last], always);
        assert.deepEqual(tracks.map((track) => track.length), [last - first, last - first]);
        const segment = new Uint8Array(read.mock.calls.at(-1).arguments[0]);
        assert.equal(segment.length, 56);
        assert.deepEqual(segment.slice(44, 44 + size), bytes.slice(start, start + size));
        assert.deepEqual(segment.slice(44 + size), new Uint8Array(12 - size));
        assert.deepEqual(slice.mock.calls.at(-1).arguments, [start, start + size]);
    }
    assert.equal(slice.mock.callCount(), 4);
});

test("ambiguous music, bad RIFF boundaries and edits retain the complete WAV decode", async (test) => {
    const read = decoder(test);
    const original = music(1);
    const invalid = [
        original.slice(0, -1), music(1, [chunk("LIST", text("wavl"))]),
        music(1, [], [chunk("data", Uint8Array.of(0, 0))]),
        music(1, [chunk("fact", new Uint8Array(4))]), music(1, Array(65).fill(chunk("JUNK", new Uint8Array()))),
    ];
    for (const at of [0, 4, 8, 12, 16, 20, 22, 24, 28, 32, 34, 36, 40]) {
        invalid.push(original.with(at, original[at] ^ 1));
    }
    for (const bytes of [...invalid, original]) {
        const analysis = await waveform(bytes, bytes === original ? 5 / RATE : Infinity);
        await loopSamples(new Blob([bytes]), analysis, [1, 3], always);
        assert.deepEqual(new Uint8Array(read.mock.calls.at(-1).arguments[0]), bytes);
    }
});

test("a superseded WAV range cannot start a decode or retry the original", async (test) => {
    const read = decoder(test);
    const bytes = music(1);
    const analysis = await waveform(bytes);
    let active = true;
    const pending = loopSamples(new Blob([bytes]), analysis, [3, 4], () => active);
    active = false;
    assert.equal(await pending, undefined);
    assert.equal(read.mock.callCount(), 1);
});

test("a short read or a decoder rejecting the local excerpt retries only with the original", async (test) => {
    const read = decoder(test);
    const bytes = music(1);
    const analysis = await waveform(bytes);
    const short = new Blob([bytes]);
    test.mock.method(short, "slice", (start, end) => new Blob([bytes.slice(start, end ? end - 1 : undefined)]));
    const [one] = await loopSamples(short, analysis, [3, 5], always);
    assert.deepEqual([...one], [4, 5]);
    assert.equal(read.mock.callCount(), 2);
    const warn = test.mock.method(console, "warn", () => {});
    read.mock.mockImplementationOnce(async () => { throw new Error("no short files"); });
    const [two] = await loopSamples(new Blob([bytes]), analysis, [3, 5], always);
    assert.deepEqual([...two], [4, 5]);
    assert.equal(warn.mock.callCount(), 1);
    assert.deepEqual(read.mock.calls.map((call) => call.arguments[0].byteLength), [64, 64, 54, 64]);
});
