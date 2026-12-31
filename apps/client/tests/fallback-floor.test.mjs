import assert from "node:assert/strict";
import test from "node:test";

import { createPainter } from "../web/draw.mjs";

const STRIDE = 12;

// A page whose canvases have no WebGL, so the painter falls back to a recorded 2D context.
function fallbackPainter() {
    const calls = [];
    const context = new Proxy({ canvas: { width: 200, height: 100 } }, {
        get(target, key) {
            if (key in target) return target[key];
            return (...args) => {
                calls.push(key);
                return key === "createRadialGradient" ? { addColorStop() {} } : undefined;
            };
        },
        set(target, key, value) {
            target[key] = value;
            return true;
        },
    });
    const canvas = {
        width: 200, height: 100, addEventListener() {},
        getContext: (kind) => (kind === "2d" ? context : null),
    };
    globalThis.document = { createElement: () => canvas };
    const container = { clientWidth: 200, clientHeight: 100, replaceChildren() {} };
    return { painter: createPainter(container, false, () => {}), calls };
}

function box(x) {
    return [x, 10, 1, 0, 5, 5, 0, 0, 1, 1, 1, 1];
}

test("the 2D fallback draws the ring's combo after the fixed shapes and before the notes", () => {
    const { painter, calls } = fallbackPainter();
    assert.equal(painter.name, "Canvas 2D");
    const data = new Float32Array([...box(10), ...box(20), ...box(30)]);
    assert.equal(data.length, 3 * STRIDE);
    const words = { under: { canvas: {}, rect: { x: 4, y: 6, w: 20, h: 10 } } };
    let asked;
    painter.draw(data, 200, 100, 0, false, null, undefined, (effects) => {
        asked = effects;
        return words;
    }, 2);
    assert.equal(asked, false);
    const fills = calls.map((call, index) => [call, index]).filter(([call]) => call === "fill").map(([, i]) => i);
    const image = calls.indexOf("drawImage");
    assert.equal(fills.length, 3);
    assert.ok(fills[1] < image && image < fills[2], calls.join(" "));
});

test("the 2D fallback draws no combo picture for a stage without a floor", () => {
    const { painter, calls } = fallbackPainter();
    let asked = false;
    painter.draw(new Float32Array(box(10)), 200, 100, 0, false, null, undefined, () => {
        asked = true;
        return {};
    }, 0);
    assert.equal(asked, false);
    assert.ok(!calls.includes("drawImage"));
});

test("the 2D fallback still draws the ring's combo when only the fixed shapes are on screen", () => {
    const { painter, calls } = fallbackPainter();
    const data = new Float32Array([...box(10), ...box(20)]);
    const words = { under: { canvas: {}, rect: { x: 4, y: 6, w: 20, h: 10 } } };
    painter.draw(data, 200, 100, 0, false, null, undefined, () => words, 2);
    const fills = calls.map((call, index) => [call, index]).filter(([call]) => call === "fill").map(([, i]) => i);
    const image = calls.indexOf("drawImage");
    assert.equal(fills.length, 2);
    assert.ok(fills[1] < image, calls.join(" "));
});
