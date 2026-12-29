import assert from "node:assert/strict";
import test from "node:test";

import { LoopPictures } from "../web/loop-pictures.mjs";

const first = 67 / 60, middle = 87 / 60, last = 91 / 60;
const timing = { frames: Float64Array.of(0, first, middle, last, 115 / 60), period: 1 / 60, delay: 0.25 };
const loop = { playing: true, position: 1.41, loop: [1.41, 2.1], visualEnd: 1.85, laps: 2, rate: 1 };

function fixture(test) {
    const pending = new Map();
    const drawn = [], mounted = [];
    let sequence = 0;
    globalThis.requestAnimationFrame = (callback) => {
        pending.set(++sequence, callback);
        return sequence;
    };
    globalThis.cancelAnimationFrame = (id) => pending.delete(id);
    const video = {
        videoWidth: 64, videoHeight: 36, parentNode: {}, currentTime: first, paused: true, readyState: 2, alpha: 255,
        requestVideoFrameCallback() {}, cancelVideoFrameCallback() {},
        after(canvas) { mounted.push(canvas); },
    };
    globalThis.document = {
        createElement() {
            const canvas = {
                setAttribute(name, value) { this[name] = value; },
                remove() { this.removed = true; },
                getContext() {
                    return {
                        drawImage(source) { canvas.picture = source.currentTime; },
                        getImageData() {
                            if (video.blocked) throw new Error("Readback denied");
                            return { data: [0, 0, 0, video.alpha] };
                        },
                    };
                },
            };
            drawn.push(canvas);
            return canvas;
        },
    };
    const bank = new LoopPictures();
    test.after(() => {
        bank.clear();
        delete globalThis.document;
        delete globalThis.requestAnimationFrame;
        delete globalThis.cancelAnimationFrame;
    });
    const flush = () => {
        for (const [key, callback] of pending) {
            pending.delete(key);
            callback();
        }
    };
    const save = (picture) => {
        video.currentTime = picture + 0.01;
        bank.remember(video, picture);
        flush();
    };
    bank.select(video, timing, loop);
    return { video, bank, drawn, mounted, pending, flush, save };
}

test("a complete delayed loop reuses only its current picture across laps", (test) => {
    const { bank, video, mounted, save } = fixture(test);
    assert.equal(bank.sparse(loop), true);
    assert.equal(bank.sparse({ ...loop, rate: 2 }), false);
    for (const key of [first, middle, last, last, 0, 115 / 60]) save(key);
    assert.equal(mounted.length, 3);
    for (const canvas of mounted) {
        assert.deepEqual([canvas.width, canvas.height, canvas.hidden, canvas["aria-hidden"]], [64, 36, true, "true"]);
    }
    const next = { ...loop, laps: 80 };
    bank.select(video, timing, next);
    assert.equal(bank.sparse(next), true);
    assert.equal(bank.picture(1.15), undefined);
    assert.equal(bank.picture(1.16), first);
    assert.equal(bank.picture(middle - Number.EPSILON), first);
    assert.equal(bank.picture(middle), middle);
    assert.equal(bank.picture(loop.visualEnd), last);
    assert.equal(bank.picture(loop.visualEnd + Number.EPSILON), undefined);
    for (const key of [last, first, middle, middle, undefined]) {
        assert.equal(bank.show(key), key !== undefined);
        const visible = mounted.filter(item => !item.hidden);
        assert.deepEqual(visible.map(item => item.picture), key === undefined ? [] : [key + 0.01]);
    }
});

test("a short or crowded loop uses ordinary playback and caps memory at two 1080p boundaries", (test) => {
    const { bank, video, save, drawn } = fixture(test);
    const single = { ...loop, visualEnd: middle - Number.EPSILON };
    bank.select(video, timing, single);
    save(first);
    assert.equal(bank.sparse(single), false);
    bank.select(video, timing, { ...loop, visualEnd: last + 0.001 });
    assert.equal(bank.sparse(loop), false);
    for (const [videoWidth, videoHeight] of [[4097, 1], [1, 4097], [3840, 2160]]) {
        Object.assign(video, { videoWidth, videoHeight });
        bank.select(video, timing, loop);
        save(first);
        assert.equal(bank.sparse(loop), false);
    }
    assert.equal(drawn.length, 0);
    Object.assign(video, { videoWidth: 1920, videoHeight: 1080 });
    bank.select(video, timing, loop);
    assert.equal(bank.sparse(loop), false);
    for (const key of [middle, last, first]) save(key);
    assert.deepEqual(drawn.map(canvas => canvas.picture), [last + 0.01, first + 0.01]);
    assert.equal(bank.picture(middle), undefined);
    bank.select(video, timing, { ...loop, position: 2.1 });
    for (const canvas of drawn) assert.deepEqual([canvas.removed, canvas.width, canvas.height], [true, 0, 0]);
});

test("missing callbacks, too many pictures and incomplete loops leave normal decoding available", (test) => {
    const { bank, video, save, drawn } = fixture(test);
    assert.equal(bank.sparse({ ...loop, laps: 4 }), true);
    assert.equal(bank.sparse({ ...loop, laps: 5 }), false);
    const many = { ...timing, frames: Float64Array.of(first, 1.25, 1.35, middle, last) };
    bank.select(video, many, loop);
    assert.equal(bank.sparse(loop), false);
    save(middle);
    delete video.requestVideoFrameCallback;
    bank.select(video, timing, loop);
    assert.equal(bank.sparse(loop), false);
    save(first);
    assert.equal(drawn.length, 0);
});

test("pause, loop edits, resize and media replacement discard pending and visible pictures", (test) => {
    const { bank, video, save, drawn, pending, flush } = fixture(test);
    for (const state of [{ playing: false }, { loop: undefined }, { position: 1.4 }, { visualEnd: 1.8 },
        { loop: [1.4, 2.1] }, {}, { resize: true }]) {
        bank.select(video, timing, loop);
        save(first);
        assert.equal(bank.show(first), true);
        video.currentTime = middle;
        bank.remember(video, middle);
        assert.equal(pending.size, 1);
        if (state.resize) video.videoWidth *= 2;
        bank.select(video, Object.keys(state).length ? timing : { ...timing }, { ...loop, ...state });
        assert.equal(pending.size, 0);
        flush();
        assert.equal(drawn.at(-1).removed, true);
        assert.equal(bank.show(first), false);
    }
});

test("a callback cannot capture a different, playing or unavailable picture on the next draw", (test) => {
    const { bank, video, drawn, pending, flush } = fixture(test);
    bank.remember(video, middle);
    assert.equal(pending.size, 0);
    for (const changes of [{ seeking: true }, { paused: false }, { hidden: true }, { readyState: 1 },
        { currentTime: middle }, { videoWidth: 128 }, { videoHeight: 72 }]) {
        const snapshot = { ...video };
        bank.remember(video, first);
        bank.remember(video, first);
        assert.equal(pending.size, 1);
        Object.assign(video, changes);
        flush();
        for (const key of Object.keys(changes)) video[key] = snapshot[key];
    }
    assert.equal(drawn.length, 0);
});

test("blank or blocked readback and lost canvas pixels never replace live video", (test) => {
    const { bank, video, save, drawn, mounted } = fixture(test);
    video.alpha = 0;
    for (let i = 0; i < 10; ++i) save(first);
    assert.equal(drawn.length, 3);
    assert.ok(drawn.every(item => item.removed && !item.width && !item.height));
    assert.equal(mounted.length, 0);
    assert.equal(bank.sparse(loop), false);
    bank.select(video, { ...timing }, loop);
    video.alpha = 255;
    video.blocked = true;
    save(first);
    save(first);
    assert.equal(drawn.length, 4);
    assert.equal(bank.show(first), false);
    assert.equal(bank.sparse(loop), false);
    bank.select(video, timing, loop);
    video.blocked = false;
    save(first);
    assert.equal(bank.show(first), true);
    const lost = mounted[0].oncontextlost;
    lost();
    lost();
    assert.equal(mounted[0].width, 0);
    assert.equal(bank.sparse(loop), false);
    assert.equal(bank.picture(1.25), undefined);
    assert.equal(bank.show(first), false);
});
