import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { Worker } from "node:worker_threads";

import { mark, setup } from "./player-fixture.mjs";
import { client } from "../examples/worker/client.mjs";
import { EXTENSIONS } from "../examples/worker/convert.mjs";
import { bytesFromBase64, checkFor, conversion } from "../examples/worker/model.mjs";

const samples = JSON.parse(readFileSync(new URL("../examples/worker/pkg/samples.json", import.meta.url)));

function start() {
    const thread = new Worker(new URL("./web-thread.mjs", import.meta.url));
    const worker = Object.assign(new EventTarget(), {
        postMessage: (request, transfer) => thread.postMessage(request, transfer),
        terminate: () => thread.terminate(),
    });
    thread.on("message", (data) => worker.onmessage({ data }));
    thread.on("error", (error) => worker.onerror(error));
    return worker;
}

function input(name) {
    const [chart, ...files] = samples[name].map(([name, encoded]) => ({ name, bytes: bytesFromBase64(encoded) }));
    return { bytes: chart.bytes, files };
}

for (const [kind, name, at, to] of [["simai", "maidata.txt", 6.33, "pez"], ["rpe", "chart.json", 3.3, "adx"]]) {
    test(kind + " converts to every target in the web worker", { timeout: 30000 }, async (context) => {
        const worker = client(start);
        context.after(() => worker.close());
        const source = input(kind);
        const transfer = [source.bytes.buffer, ...source.files.map(({ bytes }) => bytes.buffer)];
        const opened = await worker.run("open", source, transfer);
        assert.ok(transfer.every((buffer) => buffer.byteLength === 0));
        assert.equal(opened.info.source_format, kind);
        assert.equal(opened.files.length, 2);
        assert.match(opened.version, /^\d+\.\d+\.\d+/);
        const chart = opened.info.charts[0].id;
        const music = await worker.run("music", { chart });
        assert.deepEqual(music.bytes, input(kind).files[0].bytes);
        const base = { chart, name, strategy: "presentation", encoding: "rpe" };
        const results = [];
        for (const format of Object.keys(EXTENSIONS)) {
            const settings = conversion({ ...base, to: format });
            const result = await worker.run("convert", { ...settings, readback: { chart } });
            assert.ok(result.bytes.length > 0);
            const readback = result.readback;
            assert.equal(readback.ok, true, format + " · " + readback.error);
            assert.equal(readback.chart, chart);
            assert.ok(readback.writtenChart);
            assert.ok(readback.timing.before.judged > 0);
            assert.ok(readback.timing.after.judged > 0);
            assert.ok(Array.isArray(readback.diagnostics));
            assert.ok(Array.isArray(readback.validation));
            assert.equal(Boolean(result.reportHtml), Boolean(settings.target));
            const frame = await worker.run("frame", { at, chart });
            assert.match(frame.left.svg, /^<svg/);
            assert.match(frame.right.svg, /^<svg/);
            assert.equal(frame.right.field, settings.target ?? frame.left.field);
            const exported = await worker.run("frame", { at, chart, view: "export" });
            const encoded = await worker.run("frame", { at, chart, view: "encoding" });
            assert.deepEqual(exported.left, frame.left);
            assert.deepEqual(encoded.left, frame.right);
            assert.deepEqual(encoded.right, exported.right);
            assert.match(exported.right.svg, /^<svg/);
            assert.equal(exported.right.field, readback.field);
            results.push([format, result.bytes, exported.right]);
        }
        const plan = conversion({ ...base, to, keep: true, encoding: "pbc" });
        const kept = await worker.run("convert", { ...plan, readback: { chart } });
        assert.ok(kept.readback.ok, kept.readback.error);
        assert.equal(kept.readback.field, plan.target);
        assert.ok(!kept.readback.diagnostics.some((entry) => entry.code === "urc.source.restored"));
        const target = await worker.run("frame", { at, chart, view: "export" });
        await assert.rejects(worker.run("convert", { ...plan, options: { strategy: "strict" } }), /strict/);
        assert.equal((await worker.run("frame", { at, chart })).right, undefined);

        await assert.rejects(worker.run("frame", { chart, at, view: "encoding" }), /No exported preview/);
        for (const [format, bytes, frame] of results) {
            const restored = await worker.run("open", { bytes }, [bytes.buffer]);
            const expected = format === "urc-archive" ? "urc" : format;
            assert.equal(restored.info.source_format, expected);
            const actual = await worker.run("frame", { at, from: frame.field });
            assert.deepEqual(actual.left, frame);
            if (["pez", "adx", "urc-archive"].includes(format)) {
                assert.equal(restored.files.length, 2);
                assert.deepEqual((await worker.run("music")).bytes, music.bytes);
            }
        }
        const player = await worker.run("open", { bytes: kept.bytes, asWritten: true });
        assert.ok(!player.readDiagnostics.some((entry) => entry.code === "urc.source.restored"));
        assert.deepEqual((await worker.run("frame", { at })).left, target.right);
        assert.deepEqual((await worker.run("music")).bytes, music.bytes);
        const original = await worker.run("open", { bytes: kept.bytes }, [kept.bytes.buffer]);
        assert.ok(original.readDiagnostics.some((entry) => entry.code === "urc.source.restored"));
        assert.deepEqual((await worker.run("music")).bytes, music.bytes);
        await worker.run("close");
        await assert.rejects(worker.run("inspect", { chart }), /Open a chart/);
    });
}

test("strict mode checks the final encoding and accepts the preserved PEZ remainder", async (context) => {
    const worker = client(start);
    context.after(() => worker.close());
    const bytes = new TextEncoder().encode("&first=0.1235\n&inote_2=(120){4}1,2,E\n");
    await worker.run("open", { bytes });
    const plan = { target: "lines", chart: "basic", options: { strategy: "strict" } };
    await assert.rejects(worker.run("convert", { ...plan, to: "rpe" }), {
        message: /strict conversion stopped: .*rpe\.export\.offset_rounded/,
        strictCode: "rpe.export.offset_rounded",
    });
    const result = await worker.run("convert", { ...plan, to: "pez", readback: true });
    assert.ok(result.readback.ok);
    const { before, after, starts, ends } = result.readback.timing;
    assert.equal(before.offset_seconds, 0.1235);
    assert.equal(after.offset_seconds, -0.0005);
    assert.equal(after.judged, 2);
    assert.equal(after.first_start_seconds, 0.1235);
    assert.equal(after.last_end_seconds, 0.6235);
    assert.equal(starts.delta_seconds, 0);
    assert.equal(ends.delta_seconds, 0);
});

test("strict PEC diagnostics reach the client with and without an embedded source", async (context) => {
    const worker = client(start);
    context.after(() => worker.close());
    const bytes = new TextEncoder().encode("150\nbp 0 120\nn2 0 64 64.000001 0 1 0\n");
    await worker.run("open", { bytes, format: "pec" });
    const options = { strategy: "strict" };
    const target = "lines";
    const code = "pec.export.phira_beat_collision";
    const plan = { target, to: "pez", pezFormat: "pec" };
    const expected = { message: /strict conversion stopped: .*pec\.export\.phira_beat_collision/, strictCode: code };
    // A request without an operation runs the standalone conversion instead of using the open session.
    await assert.rejects(worker.run(undefined, { bytes, format: "pec", target, to: "pec", options }), expected);
    for (const keepSource of [false, true]) {
        await assert.rejects(worker.run("convert", { ...plan, keepSource, options }), expected);
    }
    const written = await worker.run("convert", plan);
    assert.ok(written.writeDiagnostics.some((item) => item.code === code));
    assert.ok(!Object.hasOwn(written, "strictCode"));

    // A diagnostic-looking chart ID must not turn an ordinary error into a strict failure.
    const chart = "[pec.export.phira_beat_collision]";
    await assert.rejects(worker.run("convert", { ...plan, chart }), (error) => {
        assert.equal(error.message, "no chart has the ID `" + chart + "`");
        assert.ok(!Object.hasOwn(error, "strictCode"));
        return true;
    });
});

test("strict mode and reports follow the exported difficulties, not the readback choice", async (context) => {
    const worker = client(start);
    context.after(() => worker.close());
    const bytes = new TextEncoder().encode("&inote_2=(120){4}1b,E\n&inote_6=(120){4}3,4,E\n");
    await worker.run("open", { bytes });
    const chart = "remaster";
    const readback = { chart };
    for (const to of ["pez", "urc", "urc-archive"]) {
        const settings = { to, chart, field: "lines", strategy: "strict" };
        const selected = conversion(settings);
        const result = await worker.run("convert", { ...selected, readback });
        assert.equal(result.report.summary.source_objects, 2);
        assert.equal(result.readback.timing.after.judged, 2);
        assert.ok((await worker.run("frame", { chart, at: 0, view: "export" })).right.svg);
        if (to === "pez") continue;
        const all = conversion({ ...settings, all: "on" });
        await assert.rejects(worker.run("convert", { ...all, readback }), {
            message: /strict conversion stopped: .*convert\.break_lost/,
            strictCode: "convert.break_lost",
        });
    }
});

test("readback follows the writer's difficulty slots and never reuses stale output", async (context) => {
    const worker = client(start);
    context.after(() => worker.close());
    const encode = (text) => new TextEncoder().encode(text);
    const bytes = encode("&inote_4=(120){4}1,2,3,E\n&inote_5=(120){4}1,2,E");
    await worker.run("open", { bytes });
    const urc = await worker.run("convert", { to: "urc" });
    const doc = JSON.parse(new TextDecoder().decode(urc.bytes));
    // The first chart keeps its slot 4. Slot 5 belongs to the chart named easy, despite the misleading ID.
    doc.charts[1].id = "easy";
    const extra = structuredClone(doc.charts[0]);
    extra.id = "story";
    doc.charts.push(extra);
    await worker.run("open", { bytes: encode(JSON.stringify(doc)) });
    for (const to of ["simai", "adx"]) {
        for (const [chart, expected, count] of [["easy", "master", 2], ["story", "easy", 3]]) {
            const request = { readback: { chart }, to, target: "ring" };
            const result = await worker.run("convert", request);
            assert.ok(result.readback.ok, result.readback.error);
            assert.equal(result.readback.writtenChart, expected);
            assert.equal(result.readback.timing.after.judged, count);
            const frame = { chart, at: 0.25, view: "encoding" };
            assert.ok((await worker.run("frame", frame)).right.svg);
            await assert.rejects(worker.run("frame", { ...frame, chart: "expert" }), /No exported preview/);
        }
    }
    const single = await worker.run("convert", { chart: "story", to: "adx", readback: true });
    assert.equal(single.readback.writtenChart, "expert");
    const wrong = await worker.run("convert", { chart: "story", to: "adx", readback: { chart: "easy" } });
    assert.deepEqual(wrong.bytes, single.bytes);
    assert.equal(wrong.readback.ok, false);
    assert.match(wrong.readback.error, /not exported/);
    const frame = { at: 0.25, chart: "story" };
    await assert.rejects(worker.run("frame", { ...frame, view: "export" }), /No exported preview/);
    assert.ok((await worker.run("frame", frame)).right.svg);
    await assert.rejects(worker.run("frame", { ...frame, view: "unknown" }), /Unknown comparison/);
    const uncertain = await worker.run("convert", { to: "rpe", target: "lines", readback: true });
    assert.equal(uncertain.readback.ok, false);
    assert.match(uncertain.readback.error, /Select one/);
    await worker.run("convert", { chart: "story", to: "adx", readback: true });
    await worker.run("discard");
    await assert.rejects(worker.run("frame", { ...frame, view: "export" }), /No exported preview/);
    assert.ok((await worker.run("frame", frame)).left.svg);
});

test("an unassigned eighth chart is reported while the other seven remain downloadable", async (context) => {
    const worker = client(start);
    context.after(() => worker.close());
    const bytes = new TextEncoder().encode("&inote_1=(120){4}1,E");
    await worker.run("open", { bytes });
    const urc = await worker.run("convert", { to: "urc" });
    const doc = JSON.parse(new TextDecoder().decode(urc.bytes));
    const base = doc.charts[0];
    delete base.extensions;
    doc.charts = Array.from({ length: 8 }, (_, i) => ({ ...base, id: "custom-" + i }));
    await worker.run("open", { bytes: new TextEncoder().encode(JSON.stringify(doc)) });
    const { readback, bytes: written } = await worker.run("convert", { to: "adx", readback: { chart: "custom-7" } });
    assert.equal(readback.ok, false);
    assert.match(readback.error, /not exported/);
    const restored = await worker.run("open", { bytes: written });
    assert.equal(restored.info.charts.length, 7);
});

test("native readback and source density switch playfields without rewriting the file", async (context) => {
    const worker = client(start);
    context.after(() => worker.close());
    const bytes = new TextEncoder().encode("&inote_4=(120){4}1,2,3,,,,,4,E");
    await worker.run("open", { bytes });
    const { bytes: dual } = await worker.run("convert", { to: "urc", target: "lines" });
    const doc = JSON.parse(new TextDecoder().decode(dual));
    // Give the two playfields different lengths and counts on the same difficulty.
    doc.charts[0].ring.notes.pop();
    const source = new TextEncoder().encode(JSON.stringify(doc));
    const { info } = await worker.run("open", { bytes: source });
    const chart = info.charts[0].id;
    const countOf = (stats) => stats.density.reduce((total, value) => total + value, 0);
    const aggregate = await worker.run("inspect", { chart });
    const ring = await worker.run("inspect", { chart, field: "ring" });
    const lines = await worker.run("inspect", { chart, field: "lines" });
    assert.deepEqual([aggregate.count, ring.count, lines.count], [7, 3, 4]);
    assert.deepEqual([aggregate, ring, lines].map(countOf), [7, 3, 4]);
    assert.ok(ring.duration < lines.duration);
    assert.equal(aggregate.duration, lines.duration);
    await assert.rejects(worker.run("inspect", { chart, field: "unknown" }));
    for (const to of ["urc", "urc-archive"]) {
        const { readback } = await worker.run("convert", { to, readback: { chart, from: "lines" } });
        assert.ok(readback.ok, readback.error);
        assert.equal(readback.field, "lines");
        assert.equal(readback.timing.after.judged, 4);
        assert.equal(readback.timings.ring.after.judged, 3);
        assert.deepEqual(readback.timings.lines, readback.timing);
        assert.equal(checkFor(readback, "ring").timing.after.judged, 3);
        assert.equal(checkFor(readback, "ring").field, "ring");
        assert.equal(checkFor(readback, "lines").timing.before.judged, 4);
        assert.equal(readback.field, "lines");
        for (const view of ["encoding", "export"]) {
            const frame = { chart, at: 0.25, view };
            assert.equal((await worker.run("frame", frame)).right.field, "lines");
            for (const from of ["ring", "lines", "ring"]) {
                const { left, right } = await worker.run("frame", { ...frame, from });
                assert.equal(left.field, from);
                assert.match(left.svg, /^<svg/);
                assert.deepEqual(right, left);
            }
        }
    }
    for (const to of ["urc", "rpe"]) {
        const { readback } = await worker.run("convert", { to, target: "lines", readback: { chart, from: "ring" } });
        assert.ok(readback.ok, readback.error);
        assert.equal(readback.timings, undefined);
        assert.equal(checkFor(readback, "ring"), readback);
        assert.equal(readback.timing.after.judged, 4);
        const frame = { at: 0.25, from: "ring", chart };
        assert.equal((await worker.run("frame", { ...frame, view: "export" })).right.field, "lines");
        assert.equal((await worker.run("frame", { ...frame, view: "encoding" })).left.field, "lines");
    }
});

test("silent preview matches the Rust transport for every frame, including late wraps", async () => {
    const urg = await import("../examples/worker/pkg/urg_wasm.js");
    const wasm = new URL("../examples/worker/pkg/urg_wasm_bg.wasm", import.meta.url);
    await urg.default({ module_or_path: readFileSync(wasm) });
    const ranges = [[0, 1.125], [0.3, 0.9], [0.625, 6.5], [6.33, 7.67], [2.5, 12], [0.075, 0.155]];
    for (const [a, b] of ranges) {
        for (const speed of [0.25, 0.5, 0.75, 1, 1.5, 2]) {
            const page = setup();
            mark(page, a, b);
            page.$("speed").value = String(speed);
            page.$("speed").onchange();
            page.$("play").onclick();
            const transport = new urg.Transport();
            try {
                transport.setLoop(0, a, b);
                transport.setRate(0, speed);
                transport.seek(0, a);
                transport.play(0);
                let elapsed = 0;
                for (let i = 0; i < 2000; i++) {
                    // Vary the frame rate and occasionally skip several full loops.
                    const ms = 11 + (i * 31991) % 21 + (i % 211 === 0 ? 4233 : 0);
                    elapsed += ms;
                    const at = page.step(ms / 1000);
                    assert.ok(at >= a && at < b);
                    assert.equal(at, transport.position(elapsed / 1000));
                }
            } finally {
                transport.free();
            }
        }
    }
});
