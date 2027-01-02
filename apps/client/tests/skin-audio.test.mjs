import assert from "node:assert/strict";
import test from "node:test";

import { SkinAudio } from "../web/skin-audio.mjs";

const role = (code, data = {}) => ({ code, id: "rose", gain: 0.5, ...data });

test("priority resolves each sound independently and never silences a damaged chart recording", async () => {
    const chart = {};
    const player = {};
    const cues = [[0, 0, 0, 0], [1, 1, 0, -1], [2, 2, 0, 1], [3, 3, 3, 0], [4, 4, 3, -1], [5, 5, 1, -1]];
    const config = () => ({ sounds: [role(0), role(3, { problem: "missing" }), role(2, { id: null })] });
    let decodes = 0;
    const decode = () => { decodes++; return Promise.resolve(player); };
    const first = new SkinAudio(config(), undefined, decode);
    await first.ready;
    assert.equal(decodes, 1);
    assert.deepEqual(first.resolve(0, chart), { buffer: chart, gain: 1 });
    assert.equal(first.resolve(0).gain, 0.5);
    assert.deepEqual(first.report(cues, [chart]), [
        { code: 0, chart: 1, player: 2, builtin: 0, damaged: 1 },
        { code: 3, chart: 1, player: 0, builtin: 1, damaged: 0 },
    ]);
    const second = new SkinAudio({ ...config(), soundPriority: "player" }, first, decode);
    await second.ready;
    assert.equal(decodes, 1);
    assert.equal(second.resolve(0, chart).buffer, player);
    assert.equal(second.resolve(3, chart).buffer, chart);
    assert.equal(second.resolve(2), undefined);
    assert.equal(second.resolve(3), undefined);
    assert.equal(second.resolve(1), undefined);
    assert.deepEqual(second.report(cues, [chart])[0], { code: 0, chart: 0, player: 3, builtin: 0, damaged: 1 });
});

test("a failed role can be repaired under the same pack ID without borrowing its sibling's buffer", async () => {
    const initial = [role(0, { bytes: 1 }), role(3, { bytes: 2 })];
    const first = new SkinAudio({ sounds: initial }, undefined, async (bytes) => {
        if (bytes === 2) throw new Error("damaged");
        return "tap";
    });
    await first.ready;
    assert.equal(initial[1].problem, "invalid");
    assert.equal(first.resolve(3), undefined);
    assert.equal("bytes" in initial[0], false);
    assert.equal("bytes" in initial[1], false);
    const repaired = new SkinAudio({ sounds: [role(0), role(3, { bytes: 3 })] }, first,
        async (bytes) => bytes === 3 ? "drag" : null);
    await repaired.ready;
    assert.equal(repaired.resolve(0).buffer, "tap");
    assert.equal(repaired.resolve(3).buffer, "drag");
    assert.equal(first.resolve(3), undefined);
});
