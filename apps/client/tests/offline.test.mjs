// Run the actual service worker handlers with a private cache and a network that can be switched off.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { runInNewContext } from "node:vm";
import { manageDownloads, storageIssue } from "../web/offline.mjs";

globalThis.document = { documentElement: { lang: "en" } };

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
        async match(key) {
            check("match");
            if (faults.miss?.(key)) return;
            return files.get(key);
        },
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
        navigator: { language: faults.language ?? "en" },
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
    const body = (path) => new TextEncoder().encode((path + " " + version(path)).padEnd(200));
    const integrity = (path) => "sha256-" + createHash("sha256").update(body(path)).digest("base64");
    async function fetch(request, options) {
        const path = (request.url ?? request).slice(scope.length);
        calls.push(path);
        await faults.beforeFetch?.(path);
        if (!online) throw Error("offline");
        const digest = version(path);
        if (options) assert.equal(options.integrity, integrity(path));
        return {
            ok: true, path, digest, clone() { return this; },
            async arrayBuffer() {
                await faults.beforeRead?.(path);
                return body(path).buffer;
            },
        };
    }
    const entries = Object.entries(faults.inventory ?? inventory).map(([path, group]) => [
        path, { group, size: 200, integrity: integrity(path) },
    ]);
    const code = script.replace("__URG_ASSETS__", JSON.stringify(Object.fromEntries(entries)));
    const logger = { warn(...parts) { warnings.push(parts.join(" ")); } };
    runInNewContext(code, {
        self, URL, Response, AbortController, DOMException, console: logger, caches, fetch, crypto, btoa,
    });
    function dispatch(type, event) {
        let response;
        const accept = (value) => { response = value; };
        handlers[type]({ ...event, waitUntil: accept, respondWith: accept });
        return response;
    }
    return {
        files, calls, warnings, registration: self.registration,
        disconnect() { online = false; },
        install: () => dispatch("install"),
        activate: () => dispatch("activate"),
        request(path, other) {
            const request = { url: url(path), method: "GET", headers: new Headers(), ...other };
            return dispatch("fetch", { request });
        },
        async send(action, group, sender = scope, currentUrls) {
            let reply;
            await dispatch("message", {
                ports: [{ postMessage(data) { reply = data; } }],
                data: { action, group, currentUrls }, source: { url: sender },
            });
            return reply;
        },
        async postMessage({ action, group, currentUrls }, [port]) {
            port.postMessage(await this.send(action, group, scope, currentUrls));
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

test("a transient shell read failure at cold start does not require a connection", async () => {
    const faults = {};
    const worker = installWorker(new Map(), "1", faults);
    await worker.install();
    worker.disconnect();
    worker.calls.length = 0;
    for (const path of ["#unary-adx", "app.mjs"]) {
        let first = true;
        faults.miss = () => {
            if (!first) return false;
            first = false;
            if (path === "app.mjs") throw new DOMException("private details", "UnknownError");
            return true;
        };
        const response = await worker.request(path, { mode: path.startsWith("#") ? "navigate" : "same-origin" });
        assert.equal(response.path, path.startsWith("#") ? "index.html" : path);
    }
    assert.equal(worker.calls.length, 0);
    assert.ok(worker.warnings.every((line) => !line.includes("private")));
});

test("ready means readable bytes of this revision, and downloading again repairs only damaged files", async () => {
    const worker = installWorker();
    await worker.install();
    await worker.send("prepare", "complete");
    await worker.send("prepare", "samples");
    const find = (path) => [...worker.files.values()].find((file) => file.path === path);
    find("index.html").arrayBuffer = () => Promise.reject(Error("private storage details"));
    find("pkg/player.wasm").arrayBuffer = async () => new ArrayBuffer(200);
    find("samples/Unary.pez").arrayBuffer = async () => new ArrayBuffer(199);
    const { status } = await worker.send("status");
    assert.equal(status.player.size - status.player.saved, 400);
    assert.equal(status.complete.size - status.complete.saved, 400);
    assert.equal(status.samples.saved, 0);
    worker.calls.length = 0;
    const fixed = await worker.send("prepare", "complete");
    assert.equal(fixed.status.complete.size, fixed.status.complete.saved);
    assert.equal(fixed.status.samples.saved, 0);
    assert.deepEqual(worker.calls, ["index.html", "pkg/player.wasm"]);
    assert.ok(worker.warnings.every((line) => !line.includes("private")));
    const samples = await worker.send("prepare", "samples");
    assert.equal(samples.status.samples.saved, 200);
    worker.disconnect();
    assert.equal((await worker.request("pkg/player.wasm")).path, "pkg/player.wasm");
});

test("a lost offline start page explains recovery without returning stale HTML or caching the error", async () => {
    const worker = installWorker();
    await worker.install();
    const index = [...worker.files.values()].find((file) => file.path === "index.html");
    index.arrayBuffer = async () => new ArrayBuffer(200);
    worker.disconnect();
    const result = await worker.request("#unary-adx", { mode: "navigate" });
    assert.equal(result.status, 503);
    assert.equal(result.headers.get("cache-control"), "no-store");
    assert.match(result.headers.get("content-type"), /^text\/plain/);
    const text = await result.text();
    assert.match(text, /reconnect/i);
    assert.doesNotMatch(text, /#unary|https:|private/i);
    assert.equal(worker.files.size, 2);
    assert.deepEqual([...worker.files.values()].map((file) => file.path), ["index.html", "app.mjs"]);
    const empty = installWorker(new Map(), "1", { language: "zh-CN" });
    empty.disconnect();
    const chinese = await empty.request("index.html", { mode: "navigate" });
    assert.match(await chinese.text(), /联网.*离线使用/);
});

test("a download that cannot be read back offers a retry without losing the other files", async () => {
    const faults = { beforeRead(path) { if (path === "pkg/player.wasm") throw Error("private path"); } };
    const worker = installWorker(new Map(), "1", faults);
    await worker.install();
    const result = await worker.send("prepare", "player");
    assert.equal(result.error, "NotReadableError");
    assert.equal(result.status, undefined);
    assert.equal((await worker.send("status")).status.player.saved, 400);
    delete faults.beforeRead;
    worker.calls.length = 0;
    assert.equal((await worker.send("prepare", "player")).status.player.saved, 600);
    assert.equal(worker.calls.length, 0);
});

test("a removal during readback cannot let an earlier download report ready", async () => {
    const start = Promise.withResolvers();
    const finish = Promise.withResolvers();
    const worker = installWorker(new Map(), "1", {
        async beforeRead(path) {
            if (path !== "pkg/player.wasm") return;
            start.resolve();
            await finish.promise;
        },
    });
    await worker.install();
    const download = worker.send("prepare", "player");
    await start.promise;
    assert.equal((await worker.send("remove", "optional")).status.player.saved, 400);
    finish.resolve();
    assert.equal((await download).error, "AbortError");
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
    const unavailable = await worker.request("app.mjs");
    assert.equal(unavailable.status, 503);
    assert.equal(unavailable.headers.get("cache-control"), "no-store");
    assert.equal(await unavailable.text(), "");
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

test("a legacy shell is verified and reused until activation without promoting stale bytes", async () => {
    const old = installWorker();
    await old.install();
    const files = new Map();
    for (const [key, value] of old.files) {
        const legacy = key.replace("?urg-shell=", "?urg-cache=");
        files.set(legacy, value.path === "index.html" ? value : {
            ...value, async arrayBuffer() { return new ArrayBuffer(200); },
        });
    }
    const next = installWorker(files);
    await next.install();
    assert.deepEqual(next.calls, ["app.mjs"]);
    assert.equal(files.size, 4);
    next.disconnect();
    assert.equal((await next.request("index.html")).digest, "stable");
    await next.activate();
    assert.equal(files.size, 2);
    assert.ok([...files.keys()].every((key) => new URL(key).searchParams.has("urg-shell")));
});

test("unrelated queries in the scoped cache never select or lose a group", async () => {
    const keys = ["?language=zh", "?urg-cache=sha256-x&other=yes", "?urg-cache=unknown", ""];
    const files = new Map(keys.map((query) => [url("pkg/player.wasm" + query), {}]));
    const worker = installWorker(files);
    await worker.install();
    await worker.send("remove", "optional");
    assert.deepEqual(worker.calls.sort(), ["app.mjs", "index.html"]);
    for (const query of keys) assert.ok(files.has(url("pkg/player.wasm" + query)));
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

test("retrying a failed module download checks a changed deployment without replacing the active app", async () => {
    for (const reason of ["TypeError", "NetworkError", "Error"]) {
        const changed = ["app.mjs", "convert.mjs"];
        const active = installWorker(new Map(), "1", {
            changed,
            beforeFetch(path) {
                if (path === "convert.mjs") throw new DOMException("unavailable", reason);
            },
        });
        await active.install();
        await active.send("prepare", "player");
        await active.send("prepare", "samples");
        let checks = 0;
        const waiting = installWorker(active.files, "2", { changed });
        const service = {
            active,
            async update() {
                ++checks;
                await waiting.install();
                this.waiting = waiting;
            },
        };
        const failure = await manageDownloads(service, "prepare", "converter").then(assert.fail, (error) => error);
        assert.equal(checks, 0);
        const { status, updating } = await manageDownloads(service, "prepare", "converter", failure);
        assert.equal(checks, 1);
        assert.equal(updating, true);
        assert.equal(status.converter.saved, status.converter.size);
        assert.equal(status.samples.saved, status.samples.size);
        assert.equal((await active.request("app.mjs")).digest, "1");
        await waiting.activate();
        waiting.disconnect();
        assert.equal((await waiting.request("convert.mjs")).digest, "2");
        assert.equal((await waiting.request("app.mjs")).digest, "2");
    }
});

test("cache management and retries of local failures do not request an update", async () => {
    for (const reason of ["AbortError", "QuotaExceededError", "NotReadableError", "SecurityError"]) {
        let fail = true;
        const active = installWorker(new Map(), "1", {
            beforePut(path) {
                if (fail && path === "convert.mjs") throw new DOMException("unavailable", reason);
            },
        });
        await active.install();
        let checks = 0;
        const service = { active, async update() { ++checks; } };
        const failure = await manageDownloads(service, "prepare", "converter").then(assert.fail, (error) => error);
        fail = false;
        const { status } = await manageDownloads(service, "prepare", "converter", failure);
        assert.equal(status.converter.saved, status.converter.size);
        await manageDownloads(service, "status");
        await manageDownloads(service, "remove", "optional");
        assert.equal(checks, 0);
    }
});

test("a failed update check on retry can still download a matching module", async () => {
    let offline = true;
    const active = installWorker(new Map(), "1", {
        beforeFetch(path) {
            if (offline && path === "convert.mjs") throw new TypeError("offline");
        },
    });
    await active.install();
    let checks = 0;
    const service = { active, async update() { ++checks; throw new TypeError("blocked"); } };
    const failure = await manageDownloads(service, "prepare", "converter").then(assert.fail, (error) => error);
    offline = false;
    await manageDownloads(service, "status", undefined, failure);
    await manageDownloads(service, "remove", "samples", failure);
    assert.equal(checks, 0);
    const { status, updating } = await manageDownloads(service, "prepare", "converter", failure);
    assert.equal(checks, 1);
    assert.equal(updating, false);
    assert.equal(status.converter.saved, status.converter.size);
});

test("a removal in another window can cancel a retry waiting for the deployment check", async () => {
    for (const [removed, originScope] of [["optional", scope], ["samples", scope], ["optional", url("other/")]]) {
        let stale = true;
        const checking = Promise.withResolvers();
        const release = Promise.withResolvers();
        const active = installWorker(new Map(), "1", {
            beforeFetch(path) {
                if (stale && path === "convert.mjs") throw new TypeError("changed file");
            },
        });
        await active.install();
        const retrying = { scope, active, update: () => { checking.resolve(); return release.promise; } };
        const failure = await manageDownloads(retrying, "prepare", "converter").then(assert.fail, (error) => error);
        stale = false;
        const retry = manageDownloads(retrying, "prepare", "converter", failure);
        await checking.promise;
        const other = originScope === scope ? active : installWorker();
        if (other !== active) await other.install();
        await manageDownloads({ scope: originScope, active: other }, "remove", removed);
        release.resolve();
        if (originScope === scope && removed === "optional") {
            await assert.rejects(retry, /cancelled/);
            const { status } = await active.send("status");
            assert.equal(status.converter.saved, 400);
        } else {
            const { status } = await retry;
            assert.equal(status.converter.saved, status.converter.size);
        }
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

function withLocks(test, request) {
    Object.defineProperty(navigator, "locks", { configurable: true, value: { request } });
    test.after(() => { delete navigator.locks; });
}

test("a new download survives an older removal reaching the waiting worker", async (test) => {
    const locks = new Map();
    withLocks(test, (name, task) => {
        const work = (locks.get(name) ?? Promise.resolve()).then(task);
        locks.set(name, work.catch(() => {}));
        return work;
    });
    const { active, waiting } = await revisions(true);
    active.registration.waiting = waiting;
    waiting.registration.waiting = waiting;
    const service = { active, waiting, scope };
    const held = Promise.withResolvers();
    const release = Promise.withResolvers();
    const post = waiting.postMessage;
    waiting.postMessage = async function(message, ports) {
        if (message.action === "remove") {
            held.resolve();
            await release.promise;
        }
        return post.call(this, message, ports);
    };
    const removal = manageDownloads(service, "remove", "optional");
    await held.promise;
    const download = manageDownloads(service, "prepare", "player");
    try {
        // An unrelated group remains available while the second half of the removal is pending.
        const { status } = await manageDownloads(service, "prepare", "samples");
        assert.equal(status.samples.saved, status.samples.size);
    } finally {
        release.resolve();
    }
    const [, { status }] = await Promise.all([removal, download]);
    assert.equal(status.player.saved, status.player.size);
    await waiting.activate();
    waiting.disconnect();
    assert.equal((await waiting.request("pkg/player.wasm")).digest, "2");
    assert.equal((await waiting.request("samples/Unary.pez")).digest, "stable");
    await assert.rejects(waiting.request("convert.mjs"), /offline/);
});

test("blocked locks keep downloads usable but a failed removal is never replayed", async (test) => {
    let allowed = false;
    withLocks(test, async (_, task) => {
        if (!allowed) throw new DOMException("private origin", "SecurityError");
        return task();
    });
    const warnings = test.mock.method(console, "warn", () => {});
    const active = installWorker();
    await active.install();
    const service = { active, scope };
    const saved = await manageDownloads(service, "prepare", "samples");
    assert.equal(saved.status.samples.saved, 200);
    const removed = await manageDownloads(service, "remove", "samples");
    assert.equal(removed.status.samples.saved, 0);
    assert.equal(warnings.mock.callCount(), 2);
    for (const call of warnings.mock.calls) assert.doesNotMatch(call.arguments.join(" "), /private/);
    allowed = true;
    const remove = test.mock.method(active, "postMessage", () => { throw Error("worker closed"); });
    await assert.rejects(manageDownloads(service, "remove", "samples"), /worker closed/);
    assert.equal(remove.mock.callCount(), 1);
});

test("a failed update cannot bring back an explicitly removed player or sample", async () => {
    for (const group of ["optional", "samples"]) {
        const optional = group === "optional";
        const changed = [optional ? "pkg/player.wasm" : "samples/Unary.pez", "convert.mjs"];
        const active = installWorker(new Map(), "1", { changed });
        await active.install();
        await active.activate();
        await active.send("prepare", "converter");
        await active.send("prepare", "samples");

        // Fail after the new digest for a previously downloaded file has entered the shared cache.
        const failed = installWorker(active.files, "2", {
            changed,
            beforeFetch(path) {
                if (path === "convert.mjs") throw Error("interrupted");
            },
            inventory: { [changed[0]]: inventory[changed[0]], ...inventory },
        });
        await assert.rejects(failed.install(), /interrupted/);
        const removed = await active.send("remove", group);
        assert.equal(removed.status.player.saved, optional ? 400 : 600);
        assert.equal(removed.status.samples.saved, optional ? 200 : 0);

        const next = installWorker(active.files, "3", { changed });
        await next.install();
        const { status } = await next.send("status");
        assert.equal(status.player.saved, removed.status.player.saved);
        assert.equal(status.samples.saved, removed.status.samples.saved);
        assert.equal(next.calls.includes(changed[0]), false);
        assert.equal([...active.files.values()].some((file) => file.path === changed[0]), false);
        await next.activate();
        await next.send("prepare", optional ? "player" : "samples");
        next.disconnect();
        assert.equal((await next.request(changed[0])).digest, "3");
    }
});

test("a late failed install cannot restore unchanged bytes or erase a newer request", async () => {
    for (const retry of [false, true]) {
        const active = installWorker();
        await active.install();
        await active.send("prepare", "converter");
        await active.send("prepare", "samples");
        const started = Promise.withResolvers();
        const finish = Promise.withResolvers();
        const changed = ["app.mjs", "convert.mjs", "samples/Unary.pez"];
        const pending = installWorker(active.files, "2", {
            changed,
            async beforeFetch(path) {
                if (path === "app.mjs") {
                    started.resolve();
                    await finish.promise;
                }
                if (path === "samples/Unary.pez") throw Error("interrupted");
            },
        });
        const update = Object.assign(new EventTarget(), { state: "installing" });
        active.registration.installing = update;
        const installation = pending.install();
        await started.promise;
        const removal = active.send("remove", "optional");
        await new Promise(setImmediate);
        assert.equal((await active.send("status")).status.player.saved, 400);
        if (retry) await active.send("prepare", "player");
        finish.resolve();
        await assert.rejects(installation, /interrupted/);
        active.registration.installing = undefined;
        update.state = "redundant";
        update.dispatchEvent(new Event("statechange"));
        await removal;
        const { status } = await active.send("status");
        assert.equal(status.player.saved, retry ? 600 : 400);
        assert.equal(status.converter.saved, status.player.saved);
        assert.equal(status.samples.saved, 200);
        assert.equal([...active.files.values()].some((item) => item.path === "convert.mjs"), false);
    }
});

test("an optional module and a required startup file can share a URL or even the same bytes", async () => {
    const path = "pkg/player.wasm";
    for (const changed of [[path], []]) {
        for (const first of ["player", "shell"]) {
            const last = first === "player" ? "shell" : "player";
            const active = installWorker(new Map(), "1", { changed, inventory: { ...inventory, [path]: first } });
            await active.install();
            await active.send("prepare", "player");
            const waiting = installWorker(active.files, "2", { changed, inventory: { ...inventory, [path]: last } });
            await waiting.install();
            active.registration.waiting = waiting;
            waiting.registration.waiting = waiting;
            await manageDownloads({ active, waiting }, "remove", "optional");
            const [shell, optional] = first === "shell" ? [active, waiting] : [waiting, active];
            shell.disconnect();
            optional.disconnect();
            const expected = changed.length ? (first === "shell" ? "1" : "2") : "stable";
            assert.equal((await shell.request(path)).digest, expected);
            await assert.rejects(optional.request(path), /offline/);
        }
    }
});

test("a second waiting update cannot recover a removed group from an earlier failed one", async () => {
    const changed = ["pkg/player.wasm", "convert.mjs"];
    const active = installWorker(new Map(), "1", { changed });
    await active.install();
    await active.send("prepare", "converter");
    const failed = installWorker(active.files, "2", {
        changed,
        beforeFetch(path) {
            if (path === "convert.mjs") throw Error("interrupted");
        },
    });
    await assert.rejects(failed.install(), /interrupted/);
    const waiting = installWorker(active.files, "3", { changed });
    await waiting.install();
    active.registration.waiting = waiting;
    waiting.registration.waiting = waiting;
    const { status } = await manageDownloads({ active, waiting }, "remove", "optional");
    assert.equal(status.player.saved, 400);
    const latest = installWorker(active.files, "4", { changed });
    await latest.install();
    assert.equal((await latest.send("status")).status.player.saved, 400);
    assert.deepEqual(latest.calls, []);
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
    for (const [code, zh, en] of [
        ["SecurityError", "权限", "permissions"],
        ["NotAllowedError", "权限", "permissions"],
        ["QuotaExceededError", "空间不足", "Out of offline storage"],
        ["AbortError", "已取消", "cancelled"],
        ["NotReadableError", "重新下载", "download again"],
        ["private", "连接", "connection"],
    ]) {
        document.documentElement.lang = "zh-CN";
        assert.ok(storageIssue(code).includes(zh));
        document.documentElement.lang = "en";
        assert.ok(storageIssue(code).includes(en));
        assert.ok(!storageIssue(code).includes("private"));
    }
});
