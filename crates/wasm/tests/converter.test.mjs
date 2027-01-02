import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { client, frameQueue } from "../examples/worker/client.mjs";
import { EXTENSIONS } from "../examples/worker/convert.mjs";
import { createMessages } from "../examples/worker/messages.mjs";
import {
    clock, conversion, cue, entryName, fileSize, issues, locationOf, safeTitle, shiftText,
} from "../examples/worker/model.mjs";
import { showCheck } from "../examples/worker/report.mjs";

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
            assert.equal(conversion({ ...settings, to, all: false }).chart, "expert");
            assert.equal(conversion({ ...settings, to, field: "", all: false }).chart, "expert");
        }
        assert.equal(result.keepSource, ["pez", "adx"].includes(to) || undefined);
        assert.equal(result.pezFormat, to === "pez" ? "pbc" : undefined);
    }
});

test("only an empty width selects automatic mapping, and only ring outputs read the field", () => {
    const options = (lane_width, to = "adx") => conversion({ ...settings, to, lane_width }).options;
    for (const value of ["", undefined]) assert.ok(!("lane_width" in options(value)));
    for (const value of ["0", "-1", "1e309", "Infinity", "NaN", "1e", " ", "0x80", "0b11", "0o72", 0]) {
        assert.throws(() => options(value), /lane_width/, String(value));
        assert.ok(!("lane_width" in options(value, "pez")));
    }
    for (const value of ["1e-4", "+.5", "150.", "100.25", "125E+1", 125]) {
        assert.equal(options(value).lane_width, Number(value));
    }
});

test("archive downloads keep format suffixes when long names are shortened", () => {
    for (const suffix of [".rpe.json", ".PGR.JSON", ".urc.json", ".ogg", ".m4a", ".MA2", ".txt", ".jpeg"]) {
        const name = entryName("Set/" + "谱𝄞".repeat(36) + suffix);
        assert.ok(name.startsWith("谱𝄞") && name.endsWith(suffix));
        assert.ok(!name.includes("�") && Buffer.byteLength(name) <= 170);
    }
    assert.equal(entryName("A/chart.pbc"), "chart.pbc");
    assert.equal(entryName("B/.hidden"), "hidden");
    assert.equal(entryName("A/..."), "chart");
    assert.equal(entryName("A/ .. song ..1.ogg . . "), "song ..1.ogg");
    assert.ok(entryName("A/x" + ". ".repeat(8192) + "y.rpe.json").endsWith(".rpe.json"));
    assert.equal(entryName("A/Aux.ogg"), "_Aux.ogg");
    assert.equal(entryName("A/x\u202ey.ogg"), "x_y.ogg");
    assert.equal(entryName("NUL." + "x".repeat(180) + ".mp3"), "_NUL." + "x".repeat(161) + ".mp3");
    assert.equal(entryName("A/noext".padEnd(230, "x")).length, 170);
    assert.equal(entryName("A/not." + "x".repeat(180)).length, 170);
});

test("untitled chart downloads replace one source extension without changing real titles", () => {
    assert.equal(safeTitle("", "close.pec"), "close");
    assert.equal(safeTitle("   ", "album/Version.2.rpe.JSON"), "Version.2");
    assert.equal(safeTitle(undefined, "folder\\NUL.pgr.json"), "_NUL");
    assert.equal(safeTitle("", "Song.urc.json"), "Song");
    assert.equal(safeTitle("", "曲名"), "曲名");
    assert.equal(safeTitle("", ".pec"), "chart");
    assert.equal(safeTitle("Song.pec", "file.pec"), "Song.pec");
    assert.equal(safeTitle("  Song  ", "title.urc"), "Song");
    assert.equal(entryName("album/Version.2.rpe.json"), "Version.2.rpe.json");
});

test("suggested names, file sizes, times and source locations", () => {
    assert.equal(safeTitle(" ... "), "chart");
    assert.equal(safeTitle(" A/B\\C. "), "A_B_C");
    assert.equal(safeTitle("NUL"), "_NUL");
    assert.equal(safeTitle("lpt1.mp3"), "_lpt1.mp3");
    const reserved = safeTitle("con." + "x".repeat(180));
    assert.ok(reserved.startsWith("_con.") && Buffer.byteLength(reserved) <= 170);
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

test("timing cues seek before the earlier timestamp and preserve sub-microsecond changes", () => {
    assert.equal(shiftText(-0), "0 ms");
    assert.equal(shiftText(0.0005), "+0.5 ms");
    assert.equal(shiftText(-0.000001), "−0.001 ms");
    assert.equal(shiftText(0.00000008), "+0.00008 ms");
    assert.equal(shiftText(-0.00000008), "−0.00008 ms");
    assert.equal(cue(null), undefined);
    assert.equal(cue({ delta_seconds: 0 }), undefined);
    assert.equal(cue({ delta_seconds: 1, before_seconds: -2, after_seconds: -1 }), undefined);
    assert.equal(cue({ delta_seconds: 1, before_seconds: -0.5, after_seconds: 0.5 }), 0);
    assert.equal(cue({ delta_seconds: -1, before_seconds: 3, after_seconds: 2 }), 1.92);
    assert.equal(cue({ delta_seconds: 1, before_seconds: 2, after_seconds: 3 }), 1.92);
});

test("readback failures and incomparable counts cannot show a previous timing result", () => {
    const nodes = {};
    const $ = (id) => nodes[id] ??= {};
    function show(result) {
        showCheck($, (_, en) => en, result, () => assert.fail("no cue expected"));
    }
    const before = { judged: 0, fake: 0, raw: 1 };
    const after = { judged: 2, fake: 1, raw: 0 };
    show({ ok: true, timing: { before, after, starts: null, ends: null } });
    assert.equal(nodes.judged.textContent, "0 → 2");
    assert.equal(nodes.starts.textContent, "—");
    assert.match(nodes.checkInfo.textContent, /Counts differ.*Fake notes 0 → 1.*Unparsed 1 → 0/);
    show({ ok: true, timing: { before, after: before } });
    assert.match(nodes.checkInfo.textContent, /No judged notes/);
    show({ ok: false, error: "The selected difficulty was not exported" });
    assert.equal(nodes.measures.hidden, true);
    assert.equal(nodes.checkError.hidden, false);
    assert.match(nodes.checkError.textContent, /Download available.*difficulty/);
    show();
    assert.equal(nodes.check.hidden, true);
    const report = { entries: [] };
    const rows = issues({}, { report, readback: { diagnostics: [1], validation: [2] } });
    assert.deepEqual(rows, [{ kind: "readback", diagnostic: 1 }, { kind: "readback", diagnostic: 2 }]);
    assert.deepEqual(report.entries, []);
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

const catalog = new URL("../../../assets/i18n/diagnostics.zh-CN.json", import.meta.url);
const { explanation, problem } = createMessages(JSON.parse(readFileSync(catalog)));

test("localized errors retain the converter diagnostic and its source location", () => {
    const diagnostic = "strict conversion stopped: warning [convert.break_lost] chart expert, object #5";
    const event = { action: "write", message: diagnostic, strictCode: "convert.break_lost" };
    const localized = problem(event, (zh) => zh);
    assert.match(localized, /Break 或 EX/);
    assert.ok(localized.includes(diagnostic));
    assert.ok(problem(event, (_, en) => en).includes(diagnostic));
    assert.equal(explanation("unrecognized.code"), undefined);
    assert.equal(explanation("convert.constructor"), undefined);
    assert.equal(explanation("constructor"), undefined);
    assert.equal(explanation("unknown.export.tempo"), undefined);
    assert.match(explanation("urc.pack.missing_resource"), /资源/);
    assert.match(explanation("wasm.unreadable_resource"), /同名替换文件/);
    assert.match(explanation("pez.missing_resource"), /相对路径/);
    assert.match(explanation("urc.source.invalid"), /已使用成品/);
    assert.match(explanation("urc.source.outdated"), /不符/);
    const damaged = { action: "write", message: "Cannot read packaged resource: sound.ogg" };
    assert.match(problem(damaged, (zh) => zh), /同名替换文件.*sound\.ogg/);
    assert.equal(problem(damaged, (_, en) => en), damaged.message);
});

test("strict export explanations come from the writer code even if the original text changes", () => {
    const strictCode = "pec.export.phira_beat_collision";
    const message = "Beats 64 and 64.000001 would coincide.";
    const issue = { action: "write", message, strictCode };
    assert.match(problem(issue, (zh) => zh), /不同拍位.*64 and 64\.000001/);
    assert.ok(problem(issue, (_, en) => en).endsWith(message));
    const misleading = "no chart named strict conversion stopped: warning [convert.break_lost]";
    assert.equal(problem({ action: "write", message: misleading }, (zh) => zh), "转换失败。" + misleading);
    assert.match(problem({ ...issue, strictCode: "unknown.export.detail" }, (zh) => zh), /严格转换已停止.*64/);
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
        const worker = Object.assign(new EventTarget(), {
            postMessage: (message) => sent.push(message),
            terminate() { this.dead = true; },
        });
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

test("a receiver that cannot decode a request invalidates the chart until the next successful open", async () => {
    const workers = [];
    const bridge = client(() => {
        const worker = Object.assign(new EventTarget(), {
            postMessage({ id, op }) {
                if (op === "open") queueMicrotask(() => this.onmessage({ data: { id, ok: true } }));
            },
            terminate() { this.dead = true; },
        });
        workers.push(worker);
        return worker;
    });
    await bridge.run("open");
    const first = assert.rejects(bridge.run("convert"), /Worker stopped/);
    const second = assert.rejects(bridge.run("frame"), /Worker stopped/);
    const failure = { data: { deliveryFailed: true } };
    workers[0].onmessage(failure);
    assert.equal(workers[0].dead, true);
    assert.equal(bridge.hasChart, false);
    await Promise.all([first, second]);
    await bridge.run("open");
    workers[0].onmessage(failure);
    assert.equal(bridge.hasChart, true);
    assert.equal(workers.length, 2);
    bridge.close();
    assert.equal(bridge.hasChart, false);
});
