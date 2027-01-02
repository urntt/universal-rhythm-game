import assert from "node:assert/strict";
import test from "node:test";

import { CoverBackdrop } from "../web/cover.mjs";
import options from "../web/options.mjs";

function preview() {
    const queued = [], mounted = new Set();
    let changes = 0, failures = 0;
    const createElement = () => ({
        setAttribute() {},
        remove() { mounted.delete(this); },
        getContext() {
            return {
                drawImage() {},
                getImageData: (x, y, w, h) => ({ data: new Uint8ClampedArray(w * h * 4) }),
                createImageData: (w, h) => ({ data: new Uint8ClampedArray(w * h * 4) }),
                putImageData() {},
            };
        },
    });
    const image = {
        src: "a", naturalWidth: 1024, naturalHeight: 512, complete: true, ownerDocument: { createElement },
        addEventListener(name, fn) { this[name] = fn; },
        getAttribute(name) { return this[name]; },
        after(canvas) { mounted.add(canvas); },
    };
    const filter = job => new Promise((resolve, reject) => queued.push({
        ...job, finish: () => resolve(job.pixels), reject,
    }));
    const backdrop = new CoverBackdrop(image, filter, () => ++changes, () => ++failures);
    return { image, backdrop, queued, mounted, stats: () => [changes, failures] };
}

const settle = () => new Promise(resolve => setImmediate(resolve));

test("soft artwork ignores late replies from a prior strength, a prior song and a disabled setting", async () => {
    const { image, backdrop, queued, mounted, stats } = preview();
    image.complete = false;
    backdrop.set("soft");
    assert.equal(queued.length, 0);
    image.complete = true;
    image.load();
    backdrop.set("soft");
    assert.equal(queued.length, 1);
    assert.deepEqual([queued[0].width, queued[0].height], [options.coverEdge, options.coverEdge / 2]);
    backdrop.set("strong");
    image.src = "b";
    image.load();
    assert.equal(queued.length, 3);
    queued[2].finish();
    await settle();
    const replacement = backdrop.source;
    assert.ok(mounted.has(replacement));
    queued[0].finish();
    queued[1].reject(Error("late failure"));
    await settle();
    assert.equal(backdrop.source, replacement);
    assert.equal(mounted.size, 1);
    assert.deepEqual(stats(), [1, 0]);
    backdrop.set("light");
    assert.deepEqual([replacement.width, replacement.height], [0, 0]);
    backdrop.set("off");
    queued[3].finish();
    await settle();
    assert.equal(backdrop.source, image);
    assert.equal(mounted.size, 0);
    assert.deepEqual(stats(), [2, 0]);
});

test("bad artwork leaves the original visible and changing strength retries once", async () => {
    const { image, backdrop, queued, stats } = preview();
    backdrop.set("light");
    queued[0].reject(Error("no worker"));
    await settle();
    assert.deepEqual(stats(), [0, 1]);
    assert.equal(backdrop.source, image);
    backdrop.set("light");
    assert.equal(queued.length, 1);
    backdrop.set("strong");
    queued[1].finish();
    await settle();
    assert.deepEqual(stats(), [1, 1]);
    assert.notEqual(backdrop.source, image);
    image.src = "";
    backdrop.set("strong");
    assert.equal(backdrop.source, image);
});
