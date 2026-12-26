// Filled with the exact static file inventory by build_web.py. No chart selected on the device belongs here.
const assets = __URG_ASSETS__;
const scope = self.registration.scope;
const startPage = new URL("index.html", scope).href;
const cacheName = "urg-browser-player:" + scope;
const files = new Map();
for (const [name, entry] of Object.entries(assets)) {
    const url = new URL(name, scope).href;
    const key = new URL(url);
    key.searchParams.set("urg-cache", entry.integrity);
    files.set(url, { ...entry, url, key: key.href });
}
const groups = {
    player: ["shell", "player"],
    converter: ["shell", "player", "converter"],
    complete: ["shell", "player", "converter", "notices"],
    samples: ["samples"],
};

const selected = (names) => Array.from(files.values()).filter((file) => names.includes(file.group));

// Serialize Cache writes and removals, never the network. Each caller still receives its own
// failure. A failed write must not prevent another tab from clearing the cache or retrying.
let pending = Promise.resolve();
const downloads = { optional: new AbortController(), samples: new AbortController() };

function change(action) {
    const result = pending.then(action);
    pending = result.then(() => undefined, () => undefined);
    return result;
}

async function download(file, signal) {
    const response = await fetch(file.url, {
        integrity: file.integrity, cache: "no-cache", mode: "same-origin", redirect: "error", signal,
    });
    if (!response.ok) throw Error("HTTP " + response.status);
    return response;
}

// Cache keys identify a revision, but a listed response can be unreadable or incomplete.
// For a fetch, leave the original stream and its response metadata intact for the browser.
async function verified(cache, file, serving = false) {
    const response = await cache.match(file.key);
    if (!response?.ok) return;
    let bytes;
    try {
        bytes = await (serving ? response.clone() : response).arrayBuffer();
    } catch (error) {
        console.warn("Could not read an offline file", error.name);
        return;
    }
    if (bytes.byteLength === file.size) {
        const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
        if ("sha256-" + btoa(String.fromCharCode(...hash)) === file.integrity) return response;
    }
    console.warn("An offline file did not match this version");
}

function unavailable(navigation = false) {
    if (!navigation) return new Response(null, { status: 503, headers: { "Cache-Control": "no-store" } });
    const message = self.navigator?.language?.startsWith("zh")
        ? "无法读取离线播放器。请联网后刷新此页，再到“设置 → 离线使用”检查下载。"
        : "Offline player unavailable. Reconnect and reload this page, then check Settings → Offline use.";
    return new Response(message, {
        status: 503, headers: { "Content-Type": "text/plain; charset=utf-8", "Cache-Control": "no-store" },
    });
}

async function serve(request, file) {
    // Removing downloads prevents late cache writes, but a preview already in flight can finish.
    const guard = file.group === "shell" ? undefined : downloads.optional.signal;
    let cache;
    // An installed worker always prepared its shell. If the first read after a cold
    // start fails, reopen the same store once before trying the network.
    const attempts = file.group === "shell" ? 2 : 1;
    for (let attempt = 0; attempt < attempts; ++attempt) {
        try {
            cache = await caches.open(cacheName);
            const cached = await verified(cache, file, true);
            if (cached) return cached;
        } catch (error) {
            console.warn("Could not read offline storage", error.name);
            cache = undefined;
        }
    }
    // Only explicit offline downloads belong in Cache Storage. Favorites have their own IndexedDB copy.
    if (file.group === "samples") {
        try {
            return await fetch(request);
        } catch {
            // An uncached sample can be missing offline. WebKit also reports a rejected
            // respondWith promise as a page error, even when the library handles the fetch.
            return unavailable();
        }
    }
    let response;
    try {
        response = await download(file);
    } catch (error) {
        if (file.group === "shell") return unavailable(request.mode === "navigate" && file.url === startPage);
        throw error;
    }
    if (cache) {
        try {
            await change(() => guard?.aborted ? undefined : cache.put(file.key, response.clone()));
        } catch (error) {
            console.warn("Could not cache this module", error.name);
        }
    }
    return response;
}

async function prepare(cache, names, signal) {
    for (const file of selected(names)) {
        signal?.throwIfAborted();
        if (await verified(cache, file)) continue;
        const response = await download(file, signal);
        await change(() => {
            signal?.throwIfAborted();
            return cache.put(file.key, response);
        });
    }
    signal?.throwIfAborted();
}

async function install() {
    const cache = await caches.open(cacheName);
    // Reuse unchanged objects and update only groups previously cached on this device. Never promote a
    // temporary sample preview to a persistent copy. A failed update leaves the old revision usable.
    const previous = new Set((await cache.keys()).map((request) => request.url.split("?")[0]));
    const wanted = new Set(["shell"]);
    for (const file of files.values()) {
        if (previous.has(file.url)) wanted.add(file.group);
    }
    await prepare(cache, [...wanted]);
}

async function activate() {
    // No skipWaiting. Existing tabs keep their own Wasm/JS pair until the last one is closed.
    const cache = await caches.open(cacheName);
    const valid = new Set(Array.from(files.values(), (file) => file.key));
    for (const request of await cache.keys()) {
        if (!valid.has(request.url)) await cache.delete(request);
    }
    await self.clients.claim();
}

self.addEventListener("install", (event) => event.waitUntil(install()));
self.addEventListener("activate", (event) => event.waitUntil(activate()));
self.addEventListener("fetch", (event) => {
    const request = event.request;
    if (request.method !== "GET" || request.headers.has("range")) return;
    // Navigation requests can include the fragment. All of our hash routes use the same HTML shell.
    const url = new URL(request.url);
    url.hash = "";
    const file = files.get(url.href === scope ? startPage : url.href);
    if (!file) return;
    event.respondWith(serve(request, file));
});

async function command({ action, group }) {
    const signal = action === "prepare" ? (group === "samples" ? downloads.samples : downloads.optional).signal : null;
    let cache;
    if (action === "remove" && Object.hasOwn(downloads, group)) {
        downloads[group].abort();
        downloads[group] = new AbortController();
        const names = group === "samples" ? ["samples"] : ["player", "converter", "notices"];
        cache = await change(async () => {
            const store = await caches.open(cacheName);
            for (const file of selected(names)) await store.delete(file.key);
            return store;
        });
    } else {
        await pending;
        cache = await caches.open(cacheName);
        if (action === "prepare" && Object.hasOwn(groups, group)) {
            await prepare(cache, groups[group], signal);
        } else if (action !== "status") {
            throw new TypeError("Unknown offline operation");
        }
    }
    // Check each body once, serially. The player and converter share most of their files.
    const saved = new Set();
    for (const file of files.values()) {
        signal?.throwIfAborted();
        if (await verified(cache, file)) saved.add(file.key);
    }
    const status = {};
    for (const [name, names] of Object.entries(groups)) {
        const list = selected(names);
        const size = (files) => files.reduce((sum, file) => sum + file.size, 0);
        status[name] = { size: size(list), saved: size(list.filter((file) => saved.has(file.key))) };
    }
    signal?.throwIfAborted();
    if (signal && status[group].saved !== status[group].size) {
        throw new DOMException("Incomplete offline download", "NotReadableError");
    }
    return status;
}

self.addEventListener("message", (event) => {
    const [port] = event.ports;
    if (!port || !event.source?.url?.startsWith(scope)) return;
    // Do not forward browser diagnostics that can include URLs or local storage details.
    event.waitUntil(command(event.data).then((status) => port.postMessage({ status }),
        (error) => port.postMessage({ error: error.name })));
});
