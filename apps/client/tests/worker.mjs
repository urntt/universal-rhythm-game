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

if (isMainThread) {
    await exercise(true);
    await exercise();
    console.log("Worker failure, transfer and readback checks passed");
}
