import assert from "node:assert/strict";
import test from "node:test";

import { music, prefs } from "./media-fixture.mjs";

const { Mixer } = await import("../web/media.mjs");

// The worker has parsed the single edit. Only its segment fields may change.
const info = {
    media: { music: "intro.m4a" },
    aacEdit: { offset: 8, segment: [0, 0, 15, 184, 0, 0, 0, 0], duration: 4 },
};

function source() {
    const bytes = new Uint8Array(32).fill(21);
    bytes.set([0, 0, 15, 160, 0, 0, 4, 0], 8);
    return bytes;
}

function earlyMarker() {
    const samples = new Float32Array(7169);
    samples[2700] = samples[3700] = 0.04;
    return { length: samples.length, sampleRate: 44100, getChannelData: () => samples };
}

test("a measured early AAC packet corrects only the playback copy and caps both music and waveform", async (test) => {
    const bytes = source();
    const corrected = bytes.slice();
    corrected.set(info.aacEdit.segment, info.aacEdit.offset);
    const blobs = [];
    test.mock.method(URL, "createObjectURL", (blob) => {
        blobs.push(blob);
        return "blob:preview";
    });
    const reads = [];
    globalThis.OfflineAudioContext = class {
        constructor(_, __, rate) { this.rate = rate; }
        async decodeAudioData(buffer) {
            reads.push(this.rate);
            if (this.rate === 44100) return earlyMarker();
            assert.deepEqual(new Uint8Array(buffer), corrected);
            const samples = new Float32Array(48256);
            samples[47990] = 0.5;
            samples[48013] = 1;
            return { numberOfChannels: 1, getChannelData: () => samples, duration: 48256 / 12000, sampleRate: 12000 };
        }
    };
    const mixer = new Mixer(prefs);
    test.after(() => {
        mixer.clear();
        delete globalThis.OfflineAudioContext;
    });
    const durations = [], waves = [];
    const receive = (value) => durations.push(value);
    const peaks = (value) => waves.push(value);
    await mixer.load(info, { music: bytes }, receive, peaks);
    assert.deepEqual(bytes, source());
    assert.deepEqual(new Uint8Array(await blobs[0].arrayBuffer()), corrected);
    music.duration = 4.023;
    music.onloadedmetadata();
    await new Promise(setImmediate);
    assert.deepEqual(durations, [4]);
    assert.equal(mixer.musicEnd, 4);
    assert.equal(waves[0].duration, 4);
    assert.equal(waves[0].peaks.at(-1), 0.5);
    await mixer.load(info, {}, receive, peaks, ["music"]);
    assert.equal(blobs.length, 1);
    assert.deepEqual(durations, [4, 4]);
    assert.equal(waves[1], waves[0]);
    await mixer.load(info, { music: bytes }, receive, peaks);
    assert.deepEqual(reads, [44100, 12000]);
    assert.deepEqual(new Uint8Array(await blobs[1].arrayBuffer()), corrected);
    assert.deepEqual(bytes, source());
});

test("AAC correction requires both the missing packet and the early marker", async (test) => {
    const { skipsAacPacket } = await import("../web/aac.mjs");
    const marker = earlyMarker();
    const successful = marker.getChannelData(0);
    let buffer = marker;
    let input;
    globalThis.OfflineAudioContext = class {
        async decodeAudioData(data) {
            input = new Uint8Array(data);
            return buffer;
        }
    };
    test.after(() => { delete globalThis.OfflineAudioContext; });
    assert.equal(await skipsAacPacket(), true);
    assert.equal(new TextDecoder().decode(input.slice(4, 8)), "ftyp");
    assert.equal(input.length < 1024, true);
    for (const change of [{ length: 8192 }, { sampleRate: 48000 }, { length: 7100 }]) {
        buffer = { ...marker, ...change };
        assert.equal(await skipsAacPacket(), false);
    }
    buffer = marker;
    successful[2700] = 0;
    successful[4300] = 0.04;
    assert.equal(await skipsAacPacket(), false);
    successful[2700] = 0.04;
    assert.equal(await skipsAacPacket(), false);
    successful.fill(0);
    assert.equal(await skipsAacPacket(), false);
    delete globalThis.OfflineAudioContext;
    assert.equal(await skipsAacPacket(), false);
});

test("an unavailable, denied or stalled probe keeps the original file playable", async (test) => {
    const bytes = source();
    const blobs = [];
    test.mock.method(URL, "createObjectURL", (blob) => {
        blobs.push(blob);
        return "blob:original";
    });
    test.mock.method(globalThis, "setTimeout", () => 0);
    test.after(() => { delete globalThis.OfflineAudioContext; });
    for (const mode of ["absent", "denied", "stalled"]) {
        const mixer = new Mixer(prefs);
        if (mode !== "absent") {
            globalThis.OfflineAudioContext = class {
                async decodeAudioData() {
                    if (mode === "denied") throw Error("codec unavailable");
                    return new Promise(() => {});
                }
            };
        }
        const load = mixer.load(info, { music: bytes }, () => {}, () => {});
        if (mode === "stalled") setTimeout.mock.calls.at(-1).arguments[0]();
        await load;
        assert.equal(music.src, "blob:original");
        assert.deepEqual(new Uint8Array(await blobs.at(-1).arrayBuffer()), bytes);
        assert.equal(mixer.musicEnd, Infinity);
        mixer.clear();
    }
});

test("a late probe cannot replace a new chart or start decoding an unedited source", async (test) => {
    const mixer = new Mixer(prefs);
    const pending = Promise.withResolvers();
    globalThis.OfflineAudioContext = class {
        decodeAudioData() { return pending.promise; }
    };
    test.after(() => {
        delete globalThis.OfflineAudioContext;
        mixer.clear();
    });
    const decode = test.mock.method(OfflineAudioContext.prototype, "decodeAudioData");
    const create = test.mock.method(URL, "createObjectURL");
    const old = mixer.load(info, { music: source() });
    await mixer.load({ media: { music: "other.m4a" } }, { music: source() });
    assert.equal(create.mock.callCount(), 1);
    const url = music.src;
    pending.resolve(earlyMarker());
    await old;
    assert.equal(music.src, url);
    assert.equal(decode.mock.callCount(), 1);
    assert.equal(create.mock.callCount(), 1);
});
