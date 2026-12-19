import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { client, frameQueue } from "../examples/worker/client.mjs";
import { EXTENSIONS } from "../examples/worker/convert.mjs";
import { explanation, problem } from "../examples/worker/messages.mjs";
import { clock, conversion, fileSize, issues, locationOf, safeTitle } from "../examples/worker/model.mjs";

const settings = {
    name: "song.adx", encoding: "pbc", strategy: "presentation", chart: "expert",
    field: "lines", keep: "on", all: "on", touches: "hover", drags: "slide", lane_width: "150",
};

test("only applicable settings reach the worker", () => {
    for (const to of Object.keys(EXTENSIONS)) {
        const result = conversion({ ...settings, to });
        if (["pez", "rpe", "pec", "pbc", "pgr"].includes(to)) {
            assert.equal(result.target, "lines");
            assert.deepEqual(result.options, { strategy: "presentation", touches: "hover" });
            assert.equal(result.chart, "expert");
        } else if (["simai", "adx", "ma2"].includes(to)) {
            assert.equal(result.target, "ring");
            assert.deepEqual(result.options, { strategy: "presentation", drags: "slide", lane_width: 150 });
            assert.equal(result.chart, to === "ma2" ? "expert" : undefined);
            assert.equal(conversion({ ...settings, to, all: false }).chart, "expert");
        } else {
            assert.equal(result.target, "lines");
            assert.equal(result.chart, undefined);
            assert.deepEqual(conversion({ ...settings, to, field: "" }), { to, name: "song.adx" });
        }
        assert.equal(result.keepSource, ["pez", "adx"].includes(to) || undefined);
        assert.equal(result.pezFormat, to === "pez" ? "pbc" : undefined);
    }
    for (const lane_width of ["0", "-1", "Infinity", "not a number"]) {
        assert.throws(() => conversion({ ...settings, to: "adx", lane_width }), /lane_width/);
    }
});

test("suggested names, file sizes, times and source locations", () => {
    assert.equal(safeTitle(" ... "), "chart");
    assert.equal(safeTitle(" A/B\\C. "), "A_B_C");
    assert.equal(safeTitle("NUL"), "_NUL");
    assert.equal(safeTitle("lpt1.mp3"), "_lpt1.mp3");
    assert.equal(safeTitle("x\u202ey\u0001"), "x_y_");
    const long = safeTitle("歌♫𐐷".repeat(160));
    assert.ok(Buffer.byteLength(long) <= 170);
    assert.ok(!long.includes("�"));
    assert.equal(clock(59.999), "01:00.00");
    assert.equal(clock(3600), "60:00.00");
    assert.equal(fileSize(0), "0 B");
    assert.equal(fileSize(1536), "1.5 KiB");
    assert.equal(locationOf({}), "");
    const text = { section: "inote_4", position: { line: 2, column: 3 } };
    assert.equal(locationOf({ location: { text } }), "inote_4 · L2:3");
    assert.equal(locationOf({ location: { path: "notes[2]" } }), "notes[2]");
    assert.equal(locationOf({ location: { object: { chart: "x", object: 1 } } }), "x · #1");
    const a = { readDiagnostics: [1], validation: [2] };
    const b = { report: { entries: [{ kind: "lost", diagnostic: 3 }], diagnostics: [1, 4] }, writeDiagnostics: [4] };
    assert.deepEqual(issues(a, b).map((row) => row.diagnostic), [1, 2, 3, 4]);
});

test("form controls do not shadow native form methods and the markup includes every format", () => {
    const html = readFileSync(new URL("../examples/worker/index.html", import.meta.url), "utf8");
    const ids = Array.from(html.matchAll(/\bid="([^"]+)"/g), (match) => match[1]);
    assert.equal(ids.length, new Set(ids).size);
    for (const form of html.matchAll(/<form\b[^>]*>([\s\S]*?)<\/form>/g)) {
        assert.doesNotMatch(form[1], /\b(?:id|name)="(?:reset|submit|elements|requestSubmit)"/);
    }
    const select = html.match(/<select[^>]*\bid="to">([\s\S]*?)<\/select>/)[1];
    const formats = Array.from(select.matchAll(/<option value="([^"]+)"/g), (match) => match[1]);
    assert.deepEqual(formats.sort(), Object.keys(EXTENSIONS).sort());
});

test("localized errors retain the converter diagnostic and its source location", () => {
    const diagnostic = "strict conversion stopped: warning [convert.break_lost] chart expert, object #5";
    const event = { action: "write", message: diagnostic };
    const localized = problem(event, (zh) => zh);
    assert.match(localized, /绝赞/);
    assert.ok(localized.includes(diagnostic));
    assert.ok(problem(event, (_, en) => en).includes(diagnostic));
    assert.equal(explanation("unrecognized.code"), undefined);
    assert.equal(explanation("convert.constructor"), undefined);
    assert.match(explanation("urc.pack.missing_resource"), /资源/);
});

test("rapid seeks skip intermediate frames and an old chart cannot paint over a new one", async () => {
    const waiting = [];
    const shown = [];
    const failed = [];
    const queue = frameQueue(
        (time) => new Promise((resolve, reject) => waiting.push({ time, resolve, reject })),
        (frame) => shown.push(frame),
        (error) => failed.push(error),
    );
    const first = queue.seek(0.1);
    await queue.seek(0.2);
    await queue.seek(0.3);
    assert.equal(waiting.length, 1);
    waiting.shift().resolve("one");
    await Promise.resolve();
    assert.equal(waiting[0].time, 0.3);
    queue.reset();
    await queue.seek(0);
    waiting.shift().resolve("stale");
    await Promise.resolve();
    assert.equal(waiting[0].time, 0);
    waiting.shift().resolve("new");
    await first;
    assert.deepEqual(shown, ["one", "new"]);
    const next = queue.seek(1);
    waiting.shift().reject("scene error");
    await next;
    assert.deepEqual(failed, ["scene error"]);
});

test("worker IDs survive reordered replies, cancellation, and a subsequent new worker", async () => {
    const workers = [];
    const sent = [];
    const bridge = client(() => {
        const worker = {
            postMessage: (message) => sent.push(message),
            terminate() { this.dead = true; },
        };
        workers.push(worker);
        return worker;
    });
    const first = bridge.run("open");
    const second = bridge.run("frame");
    const reply = (index, packet) => workers[0].onmessage({ data: { id: sent[index].id, ok: true, ...packet } });
    reply(1, { value: 2 });
    reply(0, { value: 1 });
    assert.equal((await second).value, 2);
    assert.equal((await first).value, 1);
    const failure = bridge.run("write");
    reply(2, { ok: false, error: "strict" });
    await assert.rejects(failure, /strict/);
    const cancelled = bridge.run("convert");
    bridge.close();
    await assert.rejects(cancelled, { name: "AbortError" });
    assert.equal(workers[0].dead, true);
    const reopened = bridge.run("open");
    reply(3, { value: "stale" });
    workers[0].onerror({ message: "late failure" });
    workers[1].onmessage({ data: { id: sent[4].id, ok: true, value: 3 } });
    assert.equal((await reopened).value, 3);
    const stopped = bridge.run("frame");
    workers[1].onerror({ message: "worker failed" });
    await assert.rejects(stopped, /worker failed/);
    assert.equal(workers[1].dead, true);
});
