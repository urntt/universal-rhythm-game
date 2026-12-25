import assert from "node:assert/strict";
import test from "node:test";
import { Journal } from "../web/journal.mjs";

const defaults = { level: "info", days: 14, capacity: 100, crashDays: 90 };
const rules = {
    levels: [null, "error", "warn", "info", "debug", "trace"],
    events: [{ name: "started", level: "info" }, { name: "actionFailed", level: "error" }],
    recordBytes: 128,
    dayMs: 86400000,
    days: [1, 14, 90],
    capacities: [1, 100],
    defaults,
};

test("blocked local storage requires an explicit choice before keeping temporary logs", async () => {
    let now = 1000;
    let attempts = 0;
    const journal = new Journal(() => {
        attempts++;
        throw Error("denied");
    }, () => now);
    journal.record("started");
    assert.equal(attempts, 0);
    journal.configure(rules);
    const closed = await journal.read();
    assert.equal(journal.temporary, true);
    assert.deepEqual(closed.records, []);
    assert.equal(closed.policy.level, null);
    journal.record("actionFailed");
    await journal.save({ ...defaults, level: "warn", days: 1 });
    journal.record("started");
    journal.record("untrusted");
    journal.record("actionFailed");
    assert.deepEqual((await journal.read()).records, [{ at: now, event: "actionFailed" }]);
    now += rules.dayMs + 1;
    assert.deepEqual((await journal.read()).records, []);
    assert.throws(() => journal.save({ ...defaults, capacity: -1 }), /invalid/);
    journal.record("actionFailed");
    assert.deepEqual((await journal.clear()).records, []);
    assert.equal(attempts, 1);
});
