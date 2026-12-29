import assert from "node:assert/strict";
import test from "node:test";

import { ringInsets } from "../web/ring-layout.mjs";

function box(left, top, width, height) {
    return { left, top, width, height, right: left + width, bottom: top + height };
}

function fit(view, controls) {
    const [top, bottom] = ringInsets(view, controls);
    assert.ok(top >= -1e-6 && bottom >= -1e-6);
    const height = view.height - top - bottom;
    const x = view.left + view.width / 2;
    const y = view.top + top + height / 2;
    const side = Math.min(view.width, height);
    assert.ok(side >= 100);
    for (const r of controls) {
        const distance = Math.hypot(Math.max(0, r.left - x, x - r.right), Math.max(0, r.top - y, y - r.bottom));
        assert.ok(distance > 0.402 * 1.095 * side);
    }
    return { top, bottom, side };
}

test("a clear ring keeps the full viewport even beside a hidden control", () => {
    const view = box(11, 40, 1000, 540);
    const controls = [box(11, 100, 190, 30), box(500, 280, 0, 0)];
    assert.deepEqual(ringInsets(view, controls), [0, 0]);
});

test("use free vertical space before reducing the ring diameter", () => {
    const view = box(10, 50, 300, 500);
    const fitted = fit(view, [box(125, 50, 70, 150)]);
    assert.equal(fitted.side, 300);
    assert.ok(fitted.top > fitted.bottom);
});

test("the difficulty and layout controls stay outside the rim in a narrow pane", () => {
    const view = box(6, 45, 308, 240);
    const fitted = fit(view, [box(12, 47, 108, 40), box(12, 87, 93, 30), box(12, 244, 78, 38)]);
    assert.ok(fitted.side > 196 && fitted.side < 201);
    assert.ok(fitted.top > fitted.bottom);
});

test("moving the same controls below the middle moves the center up", () => {
    const view = box(15, 20, 490, 400);
    const a = fit(view, [box(50, 100, 100, 40)]);
    const b = fit(view, [box(50, 300, 100, 40)]);
    assert.ok(a.top > b.top);
    assert.equal(a.side, b.side);
    assert.ok(Math.abs(a.top - b.bottom) < 1e-6);
});

test("an impossibly small viewport leaves the original preview intact", () => {
    const control = box(10, 10, 200, 80);
    assert.deepEqual(ringInsets(box(10, 10, 220, 95), [control]), [0, 0]);
    assert.deepEqual(ringInsets(box(10, 10, 220, 120), [control]), [0, 0]);
});
