import assert from "node:assert/strict";
import test from "node:test";

import { fixedLayer } from "../web/fixed-layer.mjs";

function harness(failure) {
    const allocated = [], deleted = [], paints = [], copies = [], sizes = [], views = [], clears = [];
    let current;
    let checks = 0;
    const allocate = (type) => {
        if (type === failure) return null;
        const handle = { type };
        allocated.push(handle);
        return handle;
    };
    const gl = {
        FRAMEBUFFER: "target", READ_FRAMEBUFFER: "read", FRAMEBUFFER_COMPLETE: "ready",
        createFramebuffer: () => allocate("framebuffer"),
        createRenderbuffer: () => allocate("image"),
        deleteFramebuffer: (handle) => deleted.push(handle),
        deleteRenderbuffer: (handle) => deleted.push(handle),
        bindFramebuffer: (_, handle) => { current = handle; },
        bindRenderbuffer() {},
        renderbufferStorage: (_, __, w, h) => sizes.push([w, h]),
        framebufferRenderbuffer() {},
        checkFramebufferStatus() {
            checks++;
            return failure === "incomplete" ? "incomplete" : "ready";
        },
        viewport: (...args) => views.push(args),
        clear() {
            assert.ok(current);
            clears.push(current);
        },
        blitFramebuffer(...args) {
            assert.ok(current);
            copies.push(args.slice(0, 8));
        },
    };
    const layer = fixedLayer(gl, 12, (data) => {
        assert.ok(current);
        paints.push(data);
    });
    const draw = (data, count = 1, w = 120, h = 100) => {
        const rest = layer.draw(data, count, w, h);
        assert.ok(!current);
        return rest;
    };
    return { ...layer, draw, allocated, deleted, paints, copies, sizes, views, clears, checks: () => checks };
}

const BOX = [40, 30, 0, -1, 7, 3, 1, 0, 1, 1, 1, 1];

test("a rotated prefix is rasterized once and copied below changing notes", () => {
    const layer = harness();
    const data = new Float32Array([...BOX, ...BOX]);
    assert.deepEqual(layer.draw(data), data.subarray(12));
    assert.deepEqual(layer.sizes, [[8, 16]]);
    assert.equal(layer.bytes(), 8 * 16 * 4);
    assert.deepEqual(layer.views, [[-36, -62, 120, 100], [0, 0, 120, 100]]);
    data[12] += 3;
    assert.deepEqual(layer.draw(data.slice()), data.subarray(12));
    assert.equal(layer.paints.length, 1);
    assert.deepEqual(layer.copies, Array(2).fill([0, 0, 8, 16, 36, 62, 44, 78]));
    assert.equal(layer.bytes(), 8 * 16 * 4);
    layer.clear();
    assert.equal(layer.bytes(), 0);
    layer.clear();
    assert.deepEqual(layer.deleted, layer.allocated);
});

test("a changed color, viewport, prefix or layout never reuses stale pixels", () => {
    const layer = harness();
    const data = new Float32Array([...BOX, ...BOX]);
    layer.draw(data);
    data[10] = 0.25;
    layer.draw(data);
    assert.equal(layer.paints[0][10], 1);
    assert.equal(layer.paints[1][10], 0.25);
    layer.draw(data, 1, 121);
    layer.draw(data, 1, 121, 99);
    assert.equal(layer.draw(data, 2, 121, 99).length, 0);
    assert.equal(layer.paints.length, 5);
    assert.equal(layer.draw(data, 0), data);
    assert.deepEqual(layer.allocated, layer.deleted);
    layer.draw(data);
    assert.equal(layer.paints.length, 6);
});

test("shrinking and restoring the stage repaints the existing allocation and copies only the new bounds", () => {
    const layer = harness();
    const data = new Float32Array(BOX);
    layer.draw(data);
    layer.draw(data, 1, 42, 35);
    layer.draw(data, 1, 42, 35);
    assert.equal(layer.bytes(), 8 * 16 * 4);
    assert.deepEqual(layer.copies.at(-1), [0, 0, 6, 13, 36, 0, 42, 13]);
    assert.deepEqual(layer.views.slice(-2), [[-36, -0, 42, 35], [0, 0, 42, 35]]);
    layer.draw(data);
    data[11] = 0.4;
    layer.draw(data);
    assert.deepEqual(layer.copies.at(-1), [0, 0, 8, 16, 36, 62, 44, 78]);
    assert.deepEqual(layer.sizes, [[8, 16]]);
    assert.equal(layer.checks(), 1);
    assert.equal(layer.paints.length, 4);
    assert.deepEqual(layer.clears, Array(4).fill(layer.allocated[0]));
    assert.equal(layer.deleted.length, 0);
    layer.clear();
    assert.deepEqual(layer.deleted, layer.allocated);
});

test("growth beyond either dimension replaces the image and reports its actual capacity", () => {
    const layer = harness();
    const data = new Float32Array(BOX);
    layer.draw(data);
    data[5] = 6;
    layer.draw(data);
    assert.deepEqual(layer.deleted, layer.allocated.slice(0, 2));
    assert.equal(layer.bytes(), 14 * 16 * 4);
    data[4] = 8;
    data[5] = 1;
    layer.draw(data);
    assert.deepEqual(layer.sizes, [[8, 16], [14, 16], [4, 18]]);
    assert.deepEqual(layer.deleted, layer.allocated.slice(0, 4));
    assert.equal(layer.bytes(), 4 * 18 * 4);
    assert.equal(layer.checks(), 3);
    layer.draw(data, 0);
    assert.equal(layer.bytes(), 0);
    assert.deepEqual(layer.deleted, layer.allocated);
});

test("the cache clips at the screen edges and leaves oversized and invisible layers alone", () => {
    const layer = harness();
    const data = new Float32Array(BOX);
    data[0] = 1.5;
    data[1] = 98.5;
    layer.draw(data);
    assert.deepEqual(layer.sizes, [[6, 10]]);
    assert.equal(layer.bytes(), 6 * 10 * 4);
    assert.deepEqual(layer.copies, [[0, 0, 6, 10, 0, 0, 6, 10]]);
    data[0] = -10;
    assert.equal(layer.draw(data), data);
    assert.deepEqual(layer.allocated, layer.deleted);
    assert.equal(layer.bytes(), 0);
    data[0] = data[1] = 2048;
    data[4] = data[5] = 1600;
    assert.equal(layer.draw(data, 1, 4096, 4096), data);
    assert.equal(layer.paints.length, 1);
    assert.equal(layer.allocated.length, 2);
});

test("allocation failure falls back to the complete list without retrying every frame", (test) => {
    const warning = test.mock.method(console, "warn", () => {});
    for (const failure of ["framebuffer", "image", "incomplete"]) {
        const layer = harness(failure);
        const data = new Float32Array([...BOX, ...BOX]);
        for (let i = 0; i < 3; i++) {
            data[12] = i;
            assert.equal(layer.draw(data), data);
            assert.equal(layer.bytes(), 0);
        }
        assert.equal(layer.paints.length, 0);
        assert.equal(layer.copies.length, 0);
        assert.deepEqual(layer.views, [[0, 0, 120, 100]]);
        layer.clear();
        assert.deepEqual(layer.allocated, layer.deleted);
    }
    assert.equal(warning.mock.callCount(), 3);
});

test("triangle bounds include negative edge vectors and never assume a rotated box", () => {
    const layer = harness();
    const data = new Float32Array([50, 40, -38, 3, 20, -27, -1, 0, 0, 1, 0, 0.5]);
    assert.equal(layer.draw(data).length, 0);
    assert.deepEqual(layer.sizes, [[58, 30]]);
    assert.deepEqual(layer.views, [[-12, -57, 120, 100], [0, 0, 120, 100]]);
});
