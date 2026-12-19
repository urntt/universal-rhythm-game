import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { Worker } from "node:worker_threads";

import { client } from "../examples/worker/client.mjs";
import { EXTENSIONS } from "../examples/worker/convert.mjs";
import { bytesFromBase64, conversion } from "../examples/worker/model.mjs";

const samples = JSON.parse(readFileSync(new URL("../examples/worker/pkg/samples.json", import.meta.url)));

function start() {
    const thread = new Worker(new URL("./web-thread.mjs", import.meta.url));
    const worker = {
        postMessage: (request, transfer) => thread.postMessage(request, transfer),
        terminate: () => thread.terminate(),
    };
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
            const result = await worker.run("convert", settings);
            assert.ok(result.bytes.length > 0);
            assert.equal(Boolean(result.reportHtml), Boolean(settings.target));
            const frame = await worker.run("frame", { at, chart });
            assert.match(frame.left.svg, /^<svg/);
            assert.match(frame.right.svg, /^<svg/);
            assert.equal(frame.right.field, settings.target ?? frame.left.field);
            results.push([format, result.bytes]);
        }
        const plan = conversion({ ...base, to, keep: true, encoding: "pbc" });
        const kept = await worker.run("convert", plan);
        await assert.rejects(worker.run("convert", { ...plan, options: { strategy: "strict" } }), /strict/);
        assert.equal((await worker.run("frame", { at, chart })).right, undefined);

        for (const [format, bytes] of results) {
            const restored = await worker.run("open", { bytes }, [bytes.buffer]);
            const expected = format === "urc-archive" ? "urc" : format;
            assert.equal(restored.info.source_format, expected);
            if (["pez", "adx", "urc-archive"].includes(format)) {
                assert.equal(restored.files.length, 2);
                assert.deepEqual((await worker.run("music")).bytes, music.bytes);
            }
        }
        const original = await worker.run("open", { bytes: kept.bytes }, [kept.bytes.buffer]);
        assert.ok(original.readDiagnostics.some((entry) => entry.code === "urc.source.restored"));
        assert.deepEqual((await worker.run("music")).bytes, music.bytes);
        await worker.run("close");
        await assert.rejects(worker.run("inspect", { chart }), /Open a chart/);
    });
}
