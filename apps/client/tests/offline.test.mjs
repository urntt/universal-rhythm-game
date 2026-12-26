// Run the actual service worker handlers with a private cache and a network that can be switched off.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { runInNewContext } from "node:vm";
import { manageDownloads, storageIssue } from "../web/offline.mjs";

const script = await readFile(new URL("../service-worker.js", import.meta.url), "utf8");
const scope = "https://example.invalid/games/urg/";
const url = (path) => new URL(path, scope).href;
const inventory = {
    "index.html": "shell", "app.mjs": "shell", "pkg/player.wasm": "player", "convert.mjs": "converter",
    "LICENSE.txt": "notices", "samples/Unary.pez": "samples",
};

function installWorker(files = new Map(), revision = "1", faults = {}) {
    const handlers = {};
    const calls = [];
    const warnings = [];
    function check(operation) {
        if (faults[operation]) throw faults[operation];
    }
    const store = {
        async match(key) { check("match"); return files.get(key); },
        async put(key, response) {
            check("put");
            await faults.beforePut?.(response.path);
            files.set(key, response);
        },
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
            check("open");
            return store;
        },
    };
    let online = true;
    const version = (path) => (faults.changed ?? ["app.mjs"]).includes(path) ? revision : "stable";
    async function fetch(request, options) {
        const path = (request.url ?? request).slice(scope.length);
        calls.push(path);
        await faults.beforeFetch?.(path);
        if (!online) throw Error("offline");
        const digest = version(path);
        if (options) assert.equal(options.integrity, digest);
        return { ok: true, path, digest, clone() { return this; } };
    }
    const entries = Object.entries(inventory).map(([path, group]) => [
        path, { group, size: 200, integrity: version(path) },
    ]);
    const code = script.replace("__URG_ASSETS__", JSON.stringify(Object.fromEntries(entries)));
    const logger = { warn(...parts) { warnings.push(parts.join(" ")); } };
    runInNewContext(code, { self, URL, Response, AbortController, console: logger, caches, fetch });
    function dispatch(type, event) {
        let response;
        const accept = (value) => { response = value; };
        handlers[type]({ ...event, waitUntil: accept, respondWith: accept });
        return response;
    }
    return {
        files, calls, warnings,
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
        async postMessage({ action, group }, [port]) {
            port.postMessage(await this.send(action, group));
            port.close();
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
    const missing = await worker.request("samples/Unary.pez");
    assert.equal(missing.status, 503);
    assert.equal(missing.headers.get("cache-control"), "no-store");
    assert.equal(await missing.text(), "");
});

test("a cache failure does not block online use or pretend an offline download succeeded", async () => {
    for (const operation of ["open", "match", "put"]) {
        const name = operation === "put" ? "QuotaExceededError" : "SecurityError";
        const faults = { [operation]: new DOMException("private storage details", name) };
        const worker = installWorker(new Map(), "1", faults);
        for (const path of ["", "pkg/player.wasm", "samples/Unary.pez"]) {
            const response = await worker.request(path);
            assert.equal(response.path, path || "index.html");
        }
        assert.ok(worker.warnings.length > 0);
        assert.ok(worker.warnings.every((line) => line.includes(name) && !line.includes("private")));
        const reply = await worker.send("prepare", "player");
        assert.equal(reply.status, undefined);
        assert.equal(worker.files.size, 0);
        assert.equal(reply.error, name);
        delete faults[operation];
        const { status } = await worker.send("prepare", "player");
        assert.equal(status.player.size, status.player.saved);
        assert.equal(status.samples.saved, 0);
        assert.equal(status.converter.size - status.converter.saved, 200);
    }
});

test("losing both storage and the network reports a single failed fetch without caching samples", async () => {
    const faults = { open: new DOMException("denied", "SecurityError") };
    const worker = installWorker(new Map(), "1", faults);
    worker.disconnect();
    await assert.rejects(worker.request("app.mjs"), /offline/);
    assert.equal((await worker.request("samples/Unary.pez")).status, 503);
    assert.deepEqual(worker.calls, ["app.mjs", "samples/Unary.pez"]);
    assert.equal(worker.files.size, 0);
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
    assert.equal(failure.error, "Error");
});

function delayedPlayer() {
    const started = Promise.withResolvers();
    const ready = Promise.withResolvers();
    const worker = installWorker(new Map(), "1", {
        async beforeFetch(path) {
            if (path !== "pkg/player.wasm") return;
            started.resolve();
            await ready.promise;
        },
    });
    return { worker, started: started.promise, finish: ready.resolve };
}

test("a second tab can remove a download while the first is still preparing it", async () => {
    const { worker, started, finish } = delayedPlayer();
    await worker.install();
    const pending = worker.send("prepare", "converter");
    await started;
    const removal = worker.send("remove", "optional");
    await new Promise(setImmediate);
    finish();
    assert.equal((await pending).error, "AbortError");
    await removal;
    const { status } = await worker.send("status");
    assert.equal(status.player.size - status.player.saved, 200);
    assert.equal(status.converter.size - status.converter.saved, 400);
    const next = await worker.send("prepare", "player");
    assert.equal(next.status.player.saved, status.player.size);
});

test("an in-flight preview can finish without putting a removed module back", async () => {
    const { worker, started, finish } = delayedPlayer();
    await worker.install();
    const pending = worker.request("pkg/player.wasm");
    await started;
    await worker.send("remove", "optional");
    finish();
    assert.equal((await pending).path, "pkg/player.wasm");
    assert.equal(worker.files.size, 2);
    const { status } = await worker.send("status");
    assert.equal(status.player.size - status.player.saved, 200);
});

test("removal waits for a write already accepted by Cache Storage and does not delete samples", async () => {
    const started = Promise.withResolvers();
    const finish = Promise.withResolvers();
    const worker = installWorker(new Map(), "1", {
        async beforePut(path) {
            if (path !== "pkg/player.wasm") return;
            started.resolve();
            await finish.promise;
        },
    });
    await worker.install();
    await worker.send("prepare", "samples");
    const write = worker.request("pkg/player.wasm");
    await started.promise;
    const remove = worker.send("remove", "optional");
    await new Promise(setImmediate);
    finish.resolve();
    await write;
    await remove;
    const { status } = await worker.send("status");
    assert.equal(status.samples.saved, status.samples.size);
    assert.equal(status.player.size - status.player.saved, 200);
});

test("removing just the samples leaves a separate converter request running", async () => {
    const { worker, started, finish } = delayedPlayer();
    await worker.install();
    await worker.send("prepare", "samples");
    const pending = worker.send("prepare", "converter");
    await started;
    await worker.send("remove", "samples");
    finish();
    const { status } = await pending;
    assert.equal(status.samples.saved, 0);
    assert.equal(status.converter.saved, status.converter.size);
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

async function revisions(withConverter) {
    const changed = ["app.mjs", "pkg/player.wasm", "convert.mjs"];
    const active = installWorker(new Map(), "1", { changed });
    await active.install();
    await active.activate();
    if (withConverter) await active.send("prepare", "converter");
    const waiting = installWorker(active.files, "2", { changed });
    await waiting.install();
    // No old-version download can succeed after the site has changed.
    active.disconnect();
    return { active, waiting };
}

test("a late download uses the waiting worker's inventory without breaking the active tab", async () => {
    const service = await revisions(false);
    const { active, waiting } = service;
    const result = await manageDownloads(service, "prepare", "converter");
    assert.equal(result.updating, true);
    assert.equal(result.status.converter.saved, result.status.converter.size);
    assert.equal((await active.request("app.mjs")).digest, "1");
    await waiting.activate();
    waiting.disconnect();
    for (const name of ["app.mjs", "pkg/player.wasm", "convert.mjs"]) {
        assert.equal((await waiting.request(name)).digest, "2");
    }
});

test("a worker arriving during a download receives the choice before the page reports success", async () => {
    const started = Promise.withResolvers();
    const finish = Promise.withResolvers();
    const changed = ["app.mjs", "pkg/player.wasm", "convert.mjs"];
    const active = installWorker(new Map(), "1", {
        changed,
        async beforeFetch(path) {
            if (path !== "pkg/player.wasm") return;
            started.resolve();
            await finish.promise;
        },
    });
    await active.install();
    const service = { active };
    const download = manageDownloads(service, "prepare", "converter");
    await started.promise;
    const waiting = installWorker(active.files, "2", { changed });
    await waiting.install();
    service.waiting = waiting;
    finish.resolve();
    const result = await download;
    assert.equal(result.updating, true);
    assert.equal(result.status.converter.saved, result.status.converter.size);
    await waiting.activate();
    waiting.disconnect();
    assert.equal((await waiting.request("pkg/player.wasm")).digest, "2");
    assert.equal((await waiting.request("convert.mjs")).digest, "2");
});

test("removal reaches the active and waiting workers, including a pending installation", async () => {
    for (const duringInstall of [true, false]) {
        const { active, waiting } = await revisions(true);
        const worker = Object.assign(new EventTarget(), { state: "installing" });
        const service = duringInstall ? { active, installing: worker } : { active, waiting };
        const removal = manageDownloads(service, "remove", "optional");
        if (duringInstall) {
            await new Promise(setImmediate);
            service.waiting = waiting;
            service.installing = undefined;
            worker.state = "installed";
            worker.dispatchEvent(new Event("statechange"));
        }
        const { status, updating } = await removal;
        assert.equal(updating, true);
        assert.equal(status.player.saved, 400);
        assert.equal(status.converter.saved, 400);
        await assert.rejects(active.request("convert.mjs"), /offline/);
        await waiting.activate();
        assert.equal(waiting.files.size, 2);
        waiting.disconnect();
        await assert.rejects(waiting.request("convert.mjs"), /offline/);
    }
});

test("a failed install leaves the old offline controls available", async () => {
    const active = installWorker();
    await active.install();
    const worker = Object.assign(new EventTarget(), { state: "installing" });
    const service = { active, installing: worker };
    const pending = manageDownloads(service, "prepare", "samples");
    service.installing = undefined;
    worker.state = "redundant";
    worker.dispatchEvent(new Event("statechange"));
    const { status, updating } = await pending;
    assert.equal(updating, false);
    assert.equal(status.samples.saved, 200);
});

test("ignore unrelated URLs, range requests, untrusted messages and unknown cache groups", async () => {
    const worker = installWorker();
    assert.equal(worker.request("../private.json"), undefined);
    assert.equal(worker.request("app.mjs?unrelated"), undefined);
    assert.equal(worker.request("https://another.invalid/app.mjs"), undefined);
    assert.equal(worker.request("app.mjs", { method: "POST" }), undefined);
    assert.equal(worker.request("app.mjs", { headers: new Headers({ Range: "bytes=1-4" }) }), undefined);
    assert.equal(await worker.send("prepare", "complete", "https://another.invalid"), undefined);
    assert.equal((await worker.send("prepare", "constructor")).error, "TypeError");
    assert.deepEqual(worker.calls, []);
});

test("storage errors offer localized recovery without echoing browser diagnostics", () => {
    const doc = { documentElement: { lang: "zh-CN" } };
    globalThis.document = doc;
    for (const [code, zh, en] of [
        ["SecurityError", "权限", "permissions"],
        ["NotAllowedError", "权限", "permissions"],
        ["QuotaExceededError", "空间不足", "Out of offline storage"],
        ["AbortError", "已取消", "cancelled"],
        ["private", "连接", "connection"],
    ]) {
        doc.documentElement.lang = "zh-CN";
        assert.ok(storageIssue(code).includes(zh));
        doc.documentElement.lang = "en";
        assert.ok(storageIssue(code).includes(en));
        assert.ok(!storageIssue(code).includes("private"));
    }
    delete globalThis.document;
});
