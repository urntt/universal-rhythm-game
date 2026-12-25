import assert from "node:assert/strict";
import test from "node:test";
import { Journal } from "../web/journal.mjs";
import { capture, encodeFault } from "../web/faults.mjs";

const defaults = { level: "info", days: 14, capacity: 100, crashDays: 90 };
const rules = {
    levels: [null, "error", "warn", "info", "debug", "trace"],
    events: [{ name: "started", level: "info" }, { name: "actionFailed", level: "error" }],
    recordBytes: 128,
    latest: 253402300799999,
    sources: ["app.mjs", "player.mjs"],
    version: "0.1.0",
    crashPage: 20,
    crashBytes: 8192,
    maxFrames: 32,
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

test("capture projects local V8 and WebKit locations before crossing the storage boundary", () => {
    const root = "https://test.invalid/urg/";
    const from = root + "player.mjs?key=private#account";
    const error = {
        message: "private",
        stack: [
            "Error: private account",
            "    at private (" + from + ":2:4)",
            "    at chrome-extension://private/app.mjs:3:4",
            "    at https://foreign.invalid/urg/app.mjs:4:6",
            "    at " + root + "other.mjs:8:9",
            "update@" + root + "app.mjs:11:22",
        ].join("\n"),
    };
    const fault = capture("script", { filename: from, lineno: 2, colno: 4, error }, "WebGL 2", 55, root);
    const saved = encodeFault(fault, rules);
    assert.equal(saved.at, 55);
    assert.doesNotMatch(saved.text, /private|account|https|foreign|other|update|extension/);
    const parsed = JSON.parse(saved.text);
    assert.equal(parsed.renderer, "WebGl2");
    assert.deepEqual(parsed.frames, [
        { source: "player.mjs", line: 2, column: 4 }, { source: "app.mjs", line: 11, column: 22 },
    ]);
    const rejection = capture("rejection", { reason: error }, "private", 56, root);
    const decoded = JSON.parse(encodeFault(rejection, { ...rules, maxFrames: 1 }).text);
    assert.equal(decoded.renderer, "Unknown");
    assert.deepEqual(decoded.frames, parsed.frames.slice(0, 1));
});

test("unrelated errors, unreadable getters and arbitrary rejections do not create reports", () => {
    const root = "https://test.invalid/urg/";
    for (const filename of ["https://third.invalid/urg/app.mjs", root + "../app.mjs", root + "folder/app.mjs"]) {
        const error = { stack: "at " + root + "app.mjs:1:1" };
        assert.equal(capture("script", { filename, lineno: 1, error }, "WebGL 2", 10, root), undefined);
    }
    for (const event of [{ reason: "private" }, { get reason() { throw Error("private"); } }, {}]) {
        assert.equal(capture("rejection", event, "", 1, root), undefined);
    }
    assert.equal(capture("worker", {}, "", 1, root), undefined);
    assert.equal(capture("script", { trap: true }, "", 1, root), undefined);
    assert.equal(capture("private", { trap: true }, "", 1, root), undefined);
    assert.equal(encodeFault(capture("worker", { trap: true }, "", -1, root), rules), undefined);
});

test("worker traps are bounded, independent of logs and recover after a burst", async () => {
    let now = 1234;
    const log = new Journal(() => { throw Error("blocked"); }, () => now);
    log.renderer = "Canvas 2D";
    const fail = () => log.fault("worker", { trap: true, message: "private" });
    for (let i = 0; i < 100; i++) fail();
    log.configure(rules);
    const initial = await log.read();
    assert.equal(initial.policy.level, null);
    assert.equal(initial.crashCount, 8);
    assert.equal((await log.clear()).crashCount, 8);
    assert.throws(() => log.history(-1));
    assert.throws(() => log.history(1));
    const page = await log.history();
    for (const row of page.crashes) {
        assert.equal(row.at, now);
        assert.match(row.text, /Canvas2d/);
        assert.doesNotMatch(row.text, /private/);
    }
    now += 60000;
    fail();
    assert.equal((await log.read()).crashCount, 9);
    await log.clearCrashes();
    assert.equal((await log.history()).crashes.length, 0);
});
