import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { checkedLayout, dock, dockSide, docking, insets, place, placed, snap } from "../web/hud-layout.mjs";

const cases = JSON.parse(readFileSync(new URL("./hud-snap.json", import.meta.url), "utf8"));
const box = ([x, y, w, h]) => ({ x, y, w, h });
const near = (a, b, limit = 1e-6) => ["x", "y", "w", "h"].every((key) => Math.abs(a[key] - b[key]) < limit);

test("the page snaps the shared cases as the desktop does (D819)", () => {
    const [panel, canvas] = [box(cases.panel), box(cases.canvas)];
    for (const item of cases.snap) {
        const result = snap(box(item.area), item.others.map(box), panel, canvas);
        assert.ok(near(result.area, box(item.area_after)), `${item.name}: ${JSON.stringify(result.area)}`);
        assert.deepEqual(result.guides, item.guides, item.name);
    }
});

test("a placement keeps the part's anchor in proportion as the desktop's does", () => {
    const panel = box(cases.panel);
    for (const item of cases.place) {
        const area = box(item.area);
        const layout = placed({}, item.part, area, panel);
        assert.ok(layout[item.part].every((n, i) => Math.abs(n - item.point[i]) < 1e-12), item.name);
        assert.ok(near(place(layout, item.part, [area.w, area.h], box(item.larger)), box(item.placed)), item.name);
        assert.equal(place({}, item.part, [area.w, area.h], panel), null);
    }
});

test("a saved layout keeps only known parts placed on the stage", () => {
    assert.deepEqual(checkedLayout({ score: [0.5, 0.1], sidebar: [0.1, 0.1], combo: [1.5, 0.5], title: "x" }),
        { score: [0.5, 0.1] });
    for (const value of [null, [], "x", 3]) assert.deepEqual(checkedLayout(value), {});
    // A placement outside the stage is clamped, and a part larger than the stage goes to its top left.
    const panel = { x: 0, y: 0, w: 100, h: 100 };
    assert.deepEqual(place({ score: [1, 1] }, "score", [40, 20], panel), { x: 60, y: 80, w: 40, h: 20 });
    assert.deepEqual(place({ combo: [0.5, 0.5] }, "combo", [140, 20], panel), { x: 0, y: 40, w: 140, h: 20 });
});

test("a part pulled to an edge docks there and the strips it takes match the desktop's", () => {
    const [panel, canvas] = [box(cases.panel), box(cases.canvas)];
    for (const item of cases.dock_side) assert.equal(dockSide(item.pointer, panel), item.side, String(item.pointer));
    for (const item of cases.dock) {
        const result = dock(box(item.area), item.side, [], panel, canvas);
        assert.ok(near(result.area, box(item.area_after)), `${item.name}: ${JSON.stringify(result.area)}`);
        assert.deepEqual(result.guides, item.guides, item.name);
        const layout = docking({}, "score", item.side, result.area, panel);
        assert.ok(near(place(layout, "score", [result.area.w, result.area.h], panel), result.area), item.name);
    }
    for (const item of cases.insets) {
        const strips = insets(checkedLayout(item.layout), item.sizes, panel);
        for (const side of ["left", "top", "right", "bottom"]) {
            assert.ok(Math.abs(strips[side] - item.insets[side]) < 1e-9, `${item.name}: ${side} ${strips[side]}`);
        }
    }
    assert.deepEqual(checkedLayout({ combo: { side: "left", at: 1.5 }, score: { side: "middle", at: 0.5 } }), {});
    assert.deepEqual(checkedLayout({ combo: { side: "bottom", at: 0.5 } }), { combo: { side: "bottom", at: 0.5 } });
});
