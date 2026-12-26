import assert from "node:assert/strict";
import test from "node:test";
import { estimate, persistence } from "../web/site-storage.mjs";
import { formatSize } from "../web/ui.mjs";

test("download sizes and browser quotas share binary units", () => {
    assert.equal(formatSize(0), "0 B");
    assert.equal(formatSize(1023), "1023 B");
    assert.equal(formatSize(1536), "1.5 KiB");
    assert.equal(formatSize(2 ** 20), "1.00 MiB");
    assert.equal(formatSize(3 * 2 ** 29), "1.50 GiB");
});

test("origin estimates can be partial, exceed quota, or have no meaningful limit", async () => {
    for (const [reply, usage, quota] of [
        [{ usage: 0, quota: 100 }, 0, 100],
        [{ usage: 400, quota: 200 }, 400, 200],
        [{ usage: 100, quota: 0 }, 100, 0],
        [{ usage: 123 }, 123, undefined],
        [{ quota: 400 }, undefined, 400],
        [{ usage: -1, quota: Infinity }, undefined, undefined],
        [{ usage: "0", quota: NaN }, undefined, undefined],
        [null, undefined, undefined],
    ]) {
        assert.deepEqual(await estimate({ estimate: async () => reply }), { usage, quota });
    }
});

test("checking storage never prompts or assumes success on a blocked or absent API", async () => {
    let prompts = 0;
    for (const manager of [
        undefined, {},
        { estimate() { throw Error("private"); }, persisted() { throw Error("private"); } },
        { estimate: () => Promise.reject(), persisted: () => Promise.reject() },
        { estimate: async () => { throw Error("private"); }, persisted: async () => "true" },
    ]) {
        if (manager) manager.persist = () => ++prompts;
        assert.deepEqual(await estimate(manager), { usage: undefined, quota: undefined });
        assert.equal(await persistence(manager), undefined);
    }
    assert.equal(prompts, 0);
});

test("an explicit request is made during the gesture and shared with a re-opened page", async () => {
    let calls = 0;
    const answer = Promise.withResolvers();
    const storage = {
        persist() { ++calls; return answer.promise; },
        async persisted() { return false; },
    };
    assert.equal(await persistence(storage), false);
    const first = persistence(storage, true);
    const observed = persistence(storage);
    const repeated = persistence(storage, true);
    assert.equal(calls, 1);
    answer.resolve(true);
    assert.deepEqual(await Promise.all([first, observed, repeated]), [true, true, true]);
    assert.equal(await persistence(storage), false);
    assert.equal(await persistence({ async persist() { return false; } }, true), false);
    assert.equal(await persistence({ persist() { throw Error("private"); } }, true), undefined);
});
