// Test the actual deployed module and worker messages. The only available fetch is its packaged Wasm.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { isMainThread, parentPort, Worker, workerData } from "node:worker_threads";

if (!isMainThread) {
    const url = pathToFileURL(resolve(workerData.site, "pkg/urg_client_bg.wasm"));
    globalThis.fetch = async (request) => {
        assert.equal(request.href, url.href);
        if (workerData.offline) throw Error("disconnected");
        return new Response(await readFile(url), { headers: { "Content-Type": "application/wasm" } });
    };
    globalThis.self = {
        postMessage: (reply, transfer) => parentPort.postMessage(reply, transfer),
    };
    await import(pathToFileURL(resolve(workerData.site, "worker.mjs")));
    parentPort.on("message", (data) => self.onmessage({ data }));
}

async function exercise(offline = false) {
    const site = resolve(process.argv[2]);
    const thread = new Worker(new URL(import.meta.url), { workerData: { site, offline } });
    const pending = new Map();
    let serial = 0;
    thread.on("message", (data) => {
        const handler = pending.get(data.serial);
        pending.delete(data.serial);
        if (data.error || data.unavailable) handler.reject(Error(data.error ?? "offline"));
        else handler.resolve(data.value);
    });
    thread.on("error", (error) => {
        for (const handler of pending.values()) handler.reject(error);
    });
    const call = (type, args = {}) => new Promise((resolve, reject) => {
        pending.set(++serial, { resolve, reject });
        thread.postMessage({ serial, type, ...args });
    });
    const source = { name: "Unary.adx", data: await readFile(resolve(site, "samples/Unary.adx")) };
    const files = [source];
    try {
        if (offline) {
            await assert.rejects(call("open", { files }), /offline/);
            return;
        }
        const { info, media } = await call("open", { files, id: "remaster" });
        assert.equal(info.sounds.length, 1111);
        const official = JSON.parse(await readFile(new URL("../official.json", import.meta.url)))[0];
        const entry = info.record;
        assert.equal(entry.selected, "remaster");
        assert.deepEqual(entry.package, official.package);
        assert.deepEqual(entry.ids, official.ids);
        assert.equal(entry.card.id, official.card.id);
        assert.deepEqual(entry.card.levels, official.card.levels);
        await backup(call, entry, source.data);
        assert.ok(media.music.byteLength > 1_000_000);
        const draw = () => call("draw", { now: 5.2, size: [900, 540] });
        await call("control", { command: "play", now: 0 });
        const before = await draw();
        assert.equal(before.hud.at, 5.2);
        assert.ok(before.data.length > 0);
        await assert.rejects(call("open", { files: [{ data: new Uint8Array(2) }] }));
        await assert.rejects(call("open", { files: [...files, { name: "../bad", data: new Uint8Array() }] }));
        assert.deepEqual(await draw(), before);
        const consecutive = await Promise.all(Array.from({ length: 12 }, draw));
        for (const frame of consecutive) assert.deepEqual(frame, before);

        const sample = (args) => call("draw", { now: 5.25, size: [900, 540], laps: 0, ...args });
        const shifted = await sample({ audible: 5.2, offset: 0.2 });
        assert.equal(shifted.hud.at, 5.2);
        assert.equal(shifted.hud.position, 5.25);
        assert.equal(shifted.hud.visual, 5.4);
        assert.deepEqual(shifted.data, (await sample({ now: 5.4 })).data);
        await call("control", { command: "loop", a: 5, b: 5.5, now: 5.25 });
        const looped = await sample({ now: 5.51, audible: 5.49 });
        assert.equal(looped.hud.laps, 1);
        assert.equal(looped.hud.at, 5.01);
        assert.equal(looped.hud.resync, true);
        const same = await sample({ now: 5.51, audible: 5.02, laps: 1, offset: -0.1 });
        assert.equal(same.hud.at, 5.02);
        assert.equal(same.hud.visual, 5);
        assert.equal(same.hud.resync, false);
        const converted = await call("layout", { field: "lines", settings: { strategy: "presentation" } });
        assert.equal(converted.info.sounds.length, 1770);
        const input = await call("inspect", { files });
        assert.equal(input.info.charts.length, 5);
        const settings = { chart: "remaster", to: "pez", options: { strategy: "strict" } };
        await assert.rejects(call("write", { settings }), /strict/);
        settings.options.strategy = "presentation";
        const output = await call("write", { settings });
        assert.equal(output.check.charts[0].timing.after.fake, 234);
        const unpacked = await call("unpack", output);
        assert.ok(unpacked.some(({ name }) => name === "chart.json"));
        const actual = await call("open", { files: [{ name: "test.pez", data: output.data }] });
        assert.equal(actual.info.sounds.length, converted.info.sounds.length);
        assert.equal(actual.info.mapping, null);
        assert.equal(pending.size, 0);
    } finally {
        await thread.terminate();
    }
}

async function backup(call, entry, original) {
    const op = (action, params) => call("backup", { ...params, action });
    const selected = { settings: false, library: true, originals: true };
    const current = structuredClone(entry);
    current.card.favorite = true;
    current.managed = true;
    const hash = current.package.files[0].hash;
    const request = { entries: [current], selected };
    const start = await op("save", request);
    assert.deepEqual(start.next, { hash, bytes: original.byteLength });
    await assert.rejects(op("append", { bytes: original.subarray(1) }));
    const { blob } = await op("append", { bytes: original });
    assert.ok(blob.size > original.byteLength);
    const info = await op("inspect", { files: [blob] });
    assert.equal(info.depth, 1);
    assert.deepEqual(info.available, selected);
    assert.deepEqual(info.candidates, [start.next]);
    current.marks[current.selected] = [{ position: 1.25, label: "Bridge" }];
    const change = await op("save", { ...request, incremental: true });
    assert.ok(change.blob.size < 32768);
    await assert.rejects(op("inspect", { files: [change.blob] }));
    const review = await op("inspect", { files: [change.blob, blob] });
    assert.equal(review.depth, 2);
    const partial = await op("preview", {
        local: [], retained: [], selected: { ...selected, originals: false },
    });
    assert.equal(partial.missing, 1);
    assert.equal(partial.added, 1);
    assert.equal(partial.bookmarks, 1);
    await assert.rejects(op("preview", { selected: { ...selected, settings: true } }));
    await assert.rejects(op("restore", { selected: { settings: false, library: false, originals: false } }));
    const indexOnly = await op("restore", { selected: { ...selected, originals: false } });
    assert.equal(indexOnly.entries[0].managed, false);
    await assert.rejects(op("original", { hash }));
    const complete = await op("restore", { selected });
    assert.deepEqual(complete.entries, [current]);
    assert.equal(complete.summary.missing, 0);
    const bytes = await op("original", { hash });
    assert.deepEqual(bytes, new Uint8Array(original));
    await assert.rejects(op("original", { hash: "../not-a-digest" }));
    const duplicate = await op("preview", { local: [current], selected });
    assert.equal(duplicate.added, 0);
    assert.equal(duplicate.matched, 1);
    assert.equal(duplicate.bookmarks, 0);
    const loose = [
        { name: "maidata.txt", data: new TextEncoder().encode("&title=Test\n&inote_5=(120){4}1,2,E\n") },
        { name: "track.mp3", data: new Uint8Array([3, 1]) },
        { name: "bg.png", data: new Uint8Array([4, 2]) },
    ];
    const { record: index, tolerance } = await call("catalog", { files: loose });
    assert.equal(tolerance, 0.001);
    assert.deepEqual(index.package.files.map((file) => file.name), ["maidata.txt", "bg.png", "track.mp3"]);
}

if (isMainThread) {
    await exercise(true);
    await exercise();
    console.log("Worker failure, transfer and readback checks passed");
}
