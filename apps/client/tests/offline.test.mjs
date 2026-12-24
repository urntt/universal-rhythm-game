// Run the actual service worker handlers with a private cache and a network that can be switched off.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { runInNewContext } from "node:vm";

const script = await readFile(new URL("../service-worker.js", import.meta.url), "utf8");
const scope = "https://example.invalid/games/urg/";
const url = (path) => new URL(path, scope).href;
const inventory = {
    "index.html": "shell", "app.mjs": "shell", "pkg/player.wasm": "player", "convert.mjs": "converter",
    "LICENSE.txt": "notices", "samples/Unary.pez": "samples",
};

function installWorker(files = new Map(), revision = "1") {
    const handlers = {};
    const calls = [];
    const store = {
        async match(key) { return files.get(key); },
        async put(key, response) { files.set(key, response); },
        async keys() { return [...files.keys()].map((url) => ({ url })); },
        async delete(key) { files.delete(key.url ?? key); },
    };
    const self = {
        registration: { scope },
        clients: { async claim() {} },
        addEventListener(type, fn) { handlers[type] = fn; },
    };
    const caches = {
        async open(name) {
            assert.equal(name, "urg-browser-player:" + scope);
            return store;
        },
    };
    let online = true;
    async function fetch(request, options) {
        const path = (request.url ?? request).slice(scope.length);
        calls.push(path);
        if (!online) throw Error("offline");
        const digest = path === "app.mjs" ? revision : "stable";
        if (options) assert.equal(options.integrity, digest);
        return { ok: true, path, digest, clone() { return this; } };
    }
    const entries = Object.entries(inventory).map(([path, group]) => [
        path, { group, size: 200, integrity: path === "app.mjs" ? revision : "stable" },
    ]);
    const code = script.replace("__URG_ASSETS__", JSON.stringify(Object.fromEntries(entries)));
    runInNewContext(code, { self, URL, console, caches, fetch });
    function dispatch(type, event) {
        let response;
        const accept = (value) => { response = value; };
        handlers[type]({ ...event, waitUntil: accept, respondWith: accept });
        return response;
    }
    return {
        files, calls,
        disconnect() { online = false; },
        install: () => dispatch("install"),
        activate: () => dispatch("activate"),
        request(path, other) {
            const request = { url: url(path), method: "GET", headers: new Headers(), ...other };
            return dispatch("fetch", { request });
        },
        async send(action, group, sender = scope) {
            let reply;
            await dispatch("message", {
                ports: [{ postMessage(data) { reply = data; } }],
                data: { action, group }, source: { url: sender },
            });
            return reply;
        },
    };
}

test("an installed app can reload hash routes and use the converter after disconnecting", async () => {
    const worker = installWorker();
    await worker.install();
    await worker.activate();
    assert.deepEqual(worker.calls.sort(), ["app.mjs", "index.html"]);
    const { status } = await worker.send("prepare", "converter");
    assert.equal(status.converter.saved, status.converter.size);
    assert.equal(status.samples.saved, 0);
    assert.ok(status.complete.saved < status.complete.size);
    worker.disconnect();
    for (const path of ["", "#library", "#convert", "index.html#player", "#unary-pez"]) {
        const response = await worker.request(path, { mode: "navigate" });
        assert.equal(response?.path, "index.html", path);
    }
    assert.equal((await worker.request("convert.mjs")).path, "convert.mjs");
    assert.equal((await worker.request("pkg/player.wasm")).path, "pkg/player.wasm");
    await assert.rejects(worker.request("samples/Unary.pez"), /offline/);
});

test("sample requests stay temporary until explicitly prepared, independently of the complete app", async () => {
    const worker = installWorker();
    await worker.install();
    await worker.request("samples/Unary.pez");
    const { status } = await worker.send("prepare", "complete");
    assert.equal(status.complete.saved, status.complete.size);
    assert.equal(status.samples.saved, 0);
    const prepared = await worker.send("prepare", "samples");
    assert.equal(prepared.status.samples.saved, 200);
    worker.disconnect();
    assert.ok(await worker.request("samples/Unary.pez"));
    assert.equal((await worker.send("remove", "optional")).status.samples.saved, 200);
    assert.equal((await worker.send("remove", "samples")).status.samples.saved, 0);
    assert.equal((await worker.request("")).path, "index.html");
    const failure = await worker.send("prepare", "complete");
    assert.match(failure.error, /offline/);
});

test("a new worker reuses identical files and leaves the active revision intact until activation", async () => {
    const first = installWorker();
    await first.install();
    await first.send("prepare", "converter");
    const next = installWorker(first.files, "2");
    await next.install();
    assert.deepEqual(next.calls, ["app.mjs"]);
    first.disconnect();
    assert.equal((await first.request("app.mjs")).digest, "1");
    assert.equal((await next.request("app.mjs")).digest, "2");
    await next.activate();
    const scripts = [...next.files.values()].filter((file) => file.path === "app.mjs");
    assert.deepEqual(scripts.map((file) => file.digest), ["2"]);
});

test("ignore unrelated URLs, range requests, untrusted messages and unknown cache groups", async () => {
    const worker = installWorker();
    assert.equal(worker.request("../private.json"), undefined);
    assert.equal(worker.request("app.mjs?unrelated"), undefined);
    assert.equal(worker.request("https://another.invalid/app.mjs"), undefined);
    assert.equal(worker.request("app.mjs", { method: "POST" }), undefined);
    assert.equal(worker.request("app.mjs", { headers: new Headers({ Range: "bytes=1-4" }) }), undefined);
    assert.equal(await worker.send("prepare", "complete", "https://another.invalid"), undefined);
    assert.match((await worker.send("prepare", "constructor")).error, /Unknown/);
    assert.deepEqual(worker.calls, []);
});
