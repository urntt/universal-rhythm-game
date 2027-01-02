import assert from "node:assert/strict";
import test from "node:test";
import { frame, music, prefs, resetMedia } from "./media-fixture.mjs";

const { Client } = await import("../web/client.mjs");
const { Mixer } = await import("../web/media.mjs");
const { MusicLevel } = await import("../web/music-level.mjs");
const { default: options } = await import("../web/options.mjs");

test.beforeEach(resetMedia);
const tick = () => new Promise(setImmediate);
const measured = { gain: 1.25, lufs: -15, peak: 0.8 };

function scans(test) {
    const pending = [];
    test.mock.method(Client.prototype, "call", (type, { bytes }, transfer) => {
        assert.equal(type, "musicLevel");
        assert.deepEqual(transfer, [bytes.buffer]);
        const request = Promise.withResolvers();
        pending.push({ ...request, bytes });
        return request.promise;
    });
    const dispose = test.mock.method(Client.prototype, "dispose", () => {});
    return { pending, dispose };
}

test("music matching changes just the fader after pausing, then reuses the complete reading", async test => {
    const { pending, dispose } = scans(test);
    const settings = { ...prefs, musicOffset: -10, normalizeMusic: false };
    const mixer = new Mixer(settings);
    test.after(() => mixer.clear());
    const name = "song.wav";
    await mixer.load({ media: { music: name } }, { music: new Uint8Array([11, 12, 13]) },
        undefined, undefined, [], async () => new Uint8Array([1, 2, 3]));
    mixer.volume();
    assert.equal(mixer.musicLevel.state, "off");
    assert.equal(music.volume, 0.6);
    assert.equal(pending.length, 0);
    settings.normalizeMusic = true;
    mixer.volume();
    mixer.volume();
    await tick();
    assert.equal(mixer.musicLevel.state, "measuring");
    assert.equal(pending.length, 1);
    assert.deepEqual([...pending[0].bytes], [1, 2, 3]);
    music.duration = 12;
    mixer.sync(frame, true);
    const before = music.currentTime;
    pending[0].resolve(measured);
    await tick();
    assert.equal(dispose.mock.callCount(), 1);
    assert.equal(mixer.musicLevel.state, "onPause");
    mixer.volume();
    assert.equal(music.volume, 0.6);
    assert.equal(music.currentTime, before);
    mixer.sync({ ...frame, playing: false });
    assert.equal(music.volume, 0.75);
    assert.equal(mixer.musicLevel.lufs, -15);
    assert.ok(Math.abs(mixer.musicLevel.db - 1.9382) < 0.001);
    settings.musicOffset = 22;
    mixer.volume();
    assert.equal(music.volume, 1);
    assert.ok(mixer.musicLevel.db < 1);
    settings.music = 0;
    mixer.volume();
    assert.equal(music.volume, 0);
    assert.equal(mixer.musicLevel.db, 0);
    settings.normalizeMusic = false;
    mixer.volume();
    settings.normalizeMusic = true;
    mixer.volume();
    assert.equal(mixer.musicLevel.state, "ready");
    assert.equal(pending.length, 1);
});

test("a superseded or failed measurement cannot change the next selection", async test => {
    const { pending, dispose } = scans(test);
    const settings = { ...prefs, normalizeMusic: true };
    const mixer = new Mixer(settings);
    test.after(() => mixer.clear());
    const select = async name => {
        await mixer.load({ media: { music: name } }, { music: new Uint8Array([4, 5]) },
            undefined, undefined, [], async () => new Uint8Array([4, 5]));
        mixer.volume();
        await tick();
    };
    await select("one.wav");
    settings.normalizeMusic = false;
    mixer.volume();
    assert.equal(dispose.mock.callCount(), 1);
    settings.normalizeMusic = true;
    mixer.volume();
    await tick();
    await select("two.wav");
    assert.equal(dispose.mock.callCount(), 2);
    pending[0].resolve(measured);
    pending[1].reject(Error("late failure"));
    await tick();
    assert.equal(mixer.musicLevel.state, "measuring");
    assert.equal(music.volume, 0.7);
    pending[2].reject(Error("bad data"));
    await tick();
    assert.equal(mixer.musicLevel.state, "unavailable");
    assert.equal(dispose.mock.callCount(), 3);
    assert.equal(music.volume, 0.7);
    mixer.volume();
    assert.equal(pending.length, 3);
    settings.normalizeMusic = false;
    mixer.volume();
    settings.normalizeMusic = true;
    mixer.volume();
    await tick();
    pending[3].resolve(measured);
    await tick();
    assert.equal(mixer.musicLevel.state, "ready");
    assert.equal(music.volume, 0.875);
});

test("the decoder can fail after a difficulty has already claimed the same original", async test => {
    const { pending, dispose } = scans(test);
    const settings = { ...prefs, normalizeMusic: true };
    const mixer = new Mixer(settings);
    test.after(() => mixer.clear());
    const info = { media: { music: "song.ogg" } };
    const read = async () => new Uint8Array([1, 2]);
    await mixer.load(info, { music: await read() }, undefined, undefined, [], read);
    mixer.volume();
    await tick();
    const shared = Object.keys(mixer.reusable);
    assert.deepEqual(shared, ["music"]);
    music.error = { code: 2 };
    music.onerror();
    assert.deepEqual(mixer.reusable, {});
    await mixer.load(info, {}, undefined, undefined, shared, read);
    mixer.volume();
    assert.equal(dispose.mock.callCount(), 0);
    pending[0].resolve(measured);
    await tick();
    assert.equal(pending.length, 1);
    assert.equal(mixer.musicLevel.state, "ready");
    assert.equal(music.volume, 0.875);
    assert.equal(music.hasAttribute("src"), false);
});

test("missing or stale source bytes never reach the measurement worker", async test => {
    const { pending } = scans(test);
    const meter = new MusicLevel(7, async () => null);
    test.after(() => meter.disable());
    meter.enable(() => false, () => {});
    await tick();
    assert.equal(pending.length, 0);
    assert.equal(meter.state, "unavailable");
});

test("oversized sources and stalled reads retain the original gain and never start a late worker", async test => {
    const { pending } = scans(test);
    const read = Promise.withResolvers();
    const timer = test.mock.method(globalThis, "setTimeout", () => 0);
    let changes = 0;
    const enable = meter => meter.enable(() => false, () => changes++);
    const large = new MusicLevel(options.previewAudioBytes + 1, () => assert.fail("read"));
    enable(large);
    assert.equal(large.state, "unavailable");
    assert.equal(timer.mock.callCount(), 0);
    const meter = new MusicLevel(5, () => read.promise);
    enable(meter);
    assert.equal(meter.state, "measuring");
    timer.mock.calls[0].arguments[0]();
    assert.equal(meter.state, "unavailable");
    read.resolve(new Uint8Array(5));
    await tick();
    assert.equal(pending.length, 0);
    assert.equal(changes, 1);
});
