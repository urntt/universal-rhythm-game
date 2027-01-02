import assert from "node:assert/strict";
import test from "node:test";

// A page just large enough for the videos: elements keep their styles, and videos their clock.
function page() {
    const listeners = new WeakMap();
    const element = (tag) => {
        const node = {
            tagName: tag.toUpperCase(), style: {}, children: [], hidden: false, attributes: {},
            append(...nodes) { this.children.push(...nodes); },
            remove() { this.removed = true; },
            setAttribute(key, value) { this.attributes[key] = value; },
            addEventListener(type, listener) {
                const map = listeners.get(this) ?? {};
                (map[type] ??= []).push(listener);
                listeners.set(this, map);
            },
            dispatch(type) { for (const listener of listeners.get(this)?.[type] ?? []) listener(); },
        };
        if (tag === "video") {
            Object.assign(node, {
                currentTime: 0, paused: true, playbackRate: 1, readyState: 0, seeking: false,
                duration: NaN, videoWidth: 0, videoHeight: 0,
                play() { this.paused = false; return Promise.resolve(); },
                pause() { this.paused = true; },
                removeAttribute(key) { delete this[key]; },
                load() { this.readyState = 0; },
            });
        }
        return node;
    };
    globalThis.document = {
        createElement: element,
        createElementNS: (_, tag) => element(tag),
        getElementById: () => null,
        body: { append() {} },
    };
    globalThis.URL.createObjectURL = () => "blob:video";
    globalThis.URL.revokeObjectURL = () => {};
    return element("div");
}

const { ExtraVideos } = await import("../web/extra-videos.mjs");

function placed(overrides = {}) {
    return {
        index: 0, elapsed: 2, center: [300, 200], half: [100, 50], angle: 30, uv: [-0.5, 1], opacity: 0.75,
        color: [1, 1, 1], ...overrides,
    };
}

test("a package video shows where the frame places it once it has a picture, and reports its size", async () => {
    const container = page();
    let redraws = 0;
    const videos = new ExtraVideos(container, () => redraws++);
    await videos.load(["a.webm", "b.mp4"], [new Uint8Array(4), null]);
    assert.equal(container.children.length, 1, "a video the package lacks makes no element");
    const frame = container.children[0];
    const video = frame.children[0];
    assert.deepEqual(videos.clips(["a.webm", "b.mp4"]), [null, null]);
    Object.assign(video, { duration: 4, videoWidth: 320, videoHeight: 180 });
    video.dispatch("loadedmetadata");
    assert.equal(redraws, 1);
    assert.equal(videos.changed, true);
    assert.deepEqual(videos.clips(["b.mp4", "a.webm"]), [null, [4, 320, 180]]);
    assert.equal(videos.changed, false);

    videos.render([placed()], ["a.webm"], 0.5, { playing: false, rate: 1 });
    assert.equal(frame.hidden, true, "no picture yet");
    assert.equal(video.currentTime, 2, "a paused video is moved to the frame's time");
    video.readyState = 4;
    videos.render([placed()], ["a.webm"], 0.5, { playing: false, rate: 1 });
    assert.equal(frame.hidden, false);
    assert.equal(frame.style.width, "100px");
    assert.equal(frame.style.transform, "translate(100px, 75px) rotate(30deg)");
    assert.equal(frame.style.opacity, "0.75");
    // Half the picture shows across, mirrored, so the picture is twice as wide as its frame.
    assert.equal(video.style.width, "200px");
    assert.equal(video.style.left, "-50px");
    assert.equal(video.style.transform, "scale(-1, 1)");
    assert.equal(video.style.filter, "");

    videos.render([], ["a.webm"], 0.5, { playing: false, rate: 1 });
    assert.equal(frame.hidden, true, "a video the frame does not place is hidden");
});

test("a playing package video follows the frame's clock, catching up gently and seeking when far behind", async () => {
    const container = page();
    const videos = new ExtraVideos(container);
    await videos.load(["a.webm"], [new Uint8Array(4)]);
    const video = container.children[0].children[0];
    video.readyState = 4;
    const play = (elapsed, rate = 1) => videos.render([placed({ elapsed })], ["a.webm"], 1, { playing: true, rate });
    play(1);
    assert.equal(video.paused, false);
    assert.equal(video.currentTime, 1, "a video far from the frame's time seeks to it");
    video.currentTime = 1.1;
    play(1);
    assert.equal(video.currentTime, 1.1, "a small drift is not a seek");
    assert.ok(video.playbackRate < 1 && video.playbackRate >= 0.9, String(video.playbackRate));
    video.currentTime = 2;
    play(2, 2);
    assert.equal(video.playbackRate, 2, "a settled video plays at the song's rate");
    videos.render([placed({ elapsed: 2 })], ["a.webm"], 1, { playing: false, rate: 2 });
    assert.equal(video.paused, true);
});

test("package videos paint turned, clipped, faded and mirrored for screen effects", async () => {
    const container = page();
    const videos = new ExtraVideos(container);
    await videos.load(["a.webm"], [new Uint8Array(4)]);
    const video = container.children[0].children[0];
    const calls = [];
    const context = new Proxy({}, {
        get: (_, key) => (...args) => calls.push([key, ...args]),
        set: (_, key, value) => {
            calls.push([key, value]);
            return true;
        },
    });
    assert.equal(videos.paint(context, [placed()], ["a.webm"]), false, "nothing before its first picture");
    Object.assign(video, { readyState: 4, videoWidth: 320 });
    assert.equal(videos.paint(context, [placed({ color: [0.5, 0.5, 0.5] })], ["a.webm"]), true);
    const names = calls.map(([name]) => name);
    assert.deepEqual(names.filter((name) => ["translate", "rotate", "clip", "scale", "drawImage"].includes(name)),
        ["translate", "rotate", "clip", "scale", "drawImage"]);
    assert.deepEqual(calls.find(([name]) => name === "drawImage").slice(2), [-200, -50, 400, 100]);
    assert.deepEqual(calls.find(([name]) => name === "globalAlpha"), ["globalAlpha", 0.75]);
    assert.ok(calls.some(([name, value]) => name === "filter" && /tint-128-128-128/.test(value)));
});

test("disabled videos never attach or leak into effects, and re-enabling follows the paused playhead", async () => {
    const container = page();
    const paths = ["a.webm"];
    const videos = new ExtraVideos(container);
    videos.enabled = false;
    await videos.load(paths, [new Uint8Array(4)]);
    const frame = container.children[0];
    const video = frame.children[0];
    assert.equal(video.src, undefined);
    videos.enabled = true;
    assert.equal(video.src, "blob:video");
    Object.assign(video, { duration: 4, videoWidth: 320, videoHeight: 180, readyState: 4 });
    video.dispatch("loadedmetadata");
    videos.render([placed()], paths, 1, { playing: true, rate: 1 });
    assert.equal(frame.hidden, false);
    assert.equal(video.paused, false);
    videos.enabled = false;
    assert.equal(frame.hidden, true);
    assert.equal(video.src, undefined);
    assert.equal(video.paused, true);
    video.readyState = 4;
    video.dispatch("loadedmetadata");
    videos.render([placed()], paths, 1, { playing: true, rate: 1 });
    assert.equal(videos.paint({}, [placed()], paths), false);
    assert.deepEqual(videos.clips(paths), [null]);
    assert.equal(video.paused, true);
    videos.enabled = true;
    video.dispatch("loadedmetadata");
    videos.render([placed({ elapsed: 3.5 })], paths, 1, { playing: false, rate: 1 });
    assert.equal(video.currentTime, 3.5);
    assert.equal(frame.hidden, false);
    videos.clear();
    assert.equal(video.src, undefined);
});
