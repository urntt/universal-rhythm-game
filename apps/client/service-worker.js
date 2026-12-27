// Filled with the exact static file inventory by build_web.py. No chart selected on the device belongs here.
const assets = __URG_ASSETS__;
const scope = self.registration.scope;
const startPage = new URL("index.html", scope).href;
const cacheName = "urg-browser-player:" + scope;
const files = new Map();
const DOWNLOAD_KEY = "urg-cache";
const SHELL_KEY = "urg-shell";

function cacheKey(url, name, integrity) {
    const key = new URL(url);
    key.searchParams.set(name, integrity);
    return key.href;
}

for (const [name, entry] of Object.entries(assets)) {
    const url = new URL(name, scope).href;
    // The same bytes can move between the required shell and a removable group across revisions.
    const key = cacheKey(url, entry.group === "shell" ? SHELL_KEY : DOWNLOAD_KEY, entry.integrity);
    files.set(url, { ...entry, url, key });
}
const groups = {
    player: ["shell", "player"],
    converter: ["shell", "player", "converter"],
    complete: ["shell", "player", "converter", "notices"],
    samples: ["samples"],
};

const selected = (names) => Array.from(files.values()).filter((file) => names.includes(file.group));
const removable = (group) => selected(group === "samples" ? ["samples"] : ["player", "converter", "notices"]);

function cachedUrl(request) {
    const key = new URL(request.url);
    if (!key.searchParams.get(DOWNLOAD_KEY)?.startsWith("sha256-")) return;
    key.searchParams.delete(DOWNLOAD_KEY);
    return key.href;
}

// Serialize Cache writes and removals, never the network. Each caller still receives its own
// failure. A failed write must not prevent another tab from clearing the cache or retrying.
let pending = Promise.resolve();
const downloads = { optional: new AbortController(), samples: new AbortController() };
// Only current inventory keys can enter this set. A new preview or download reclaims its own key.
const removed = new Set();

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
    if (file.group !== "samples") removed.delete(file.key);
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

async function prepare(cache, names, { signal, previous } = {}) {
    for (const file of selected(names)) {
        signal?.throwIfAborted();
        if (signal) removed.delete(file.key);
        if (await verified(cache, file)) continue;
        // Older shells used the download key too. Copy a verified hit during installation
        // and keep the old key usable until every window switches to the new version.
        const old = file.group === "shell" && previous?.has(file.url)
            ? await verified(cache, { ...file, key: cacheKey(file.url, DOWNLOAD_KEY, file.integrity) }, true)
            : undefined;
        const response = old ?? await download(file, signal);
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
    const previous = new Set((await cache.keys()).map(cachedUrl));
    const wanted = new Set(["shell"]);
    for (const file of files.values()) {
        if (previous.has(file.url)) wanted.add(file.group);
    }
    await prepare(cache, [...wanted], { previous });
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

// A failed installation can leave another digest (or a late copy of an unchanged file)
// in this cache. The next install infers the desired groups from URLs, so removing just
// the current version can cause a group to be downloaded again.
async function removeDownloads(group, currentUrls) {
    downloads[group].abort();
    downloads[group] = new AbortController();
    const entries = removable(group);
    for (const file of entries) removed.add(file.key);
    const cache = await change(async () => {
        const store = await caches.open(cacheName);
        for (const file of entries) await store.delete(file.key);
        return store;
    });

    // Release the write queue while an installer finishes. With two live versions, only
    // sweep URLs both classify as removable. The other version may need one for its shell.
    const update = self.registration.installing;
    if (update?.state === "installing") {
        await new Promise((resolve) => update.addEventListener("statechange", resolve, { once: true }));
    }
    await change(async () => {
        const keys = await cache.keys();
        if (self.registration.installing) return;
        const urls = new Set(entries.map((file) => file.url));
        const allowed = self.registration.waiting ? new Set(Array.isArray(currentUrls) ? currentUrls : []) : urls;
        for (const request of keys) {
            const url = cachedUrl(request);
            if (!urls.has(url) || !allowed.has(url)) continue;
            const file = files.get(url);
            if (file.key !== request.url || removed.has(file.key)) await cache.delete(request);
        }
    });
    return cache;
}

async function command({ action, group, currentUrls }) {
    const signal = action === "prepare" ? (group === "samples" ? downloads.samples : downloads.optional).signal : null;
    let cache;
    if (action === "remove" && Object.hasOwn(downloads, group)) {
        cache = await removeDownloads(group, currentUrls);
    } else {
        await pending;
        cache = await caches.open(cacheName);
        if (action === "prepare" && Object.hasOwn(groups, group)) {
            await prepare(cache, groups[group], { signal });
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
    if (action === "remove") {
        const urls = removable(group).filter((file) => removed.has(file.key)).map((file) => file.url);
        return { status, urls };
    }
    return { status };
}

self.addEventListener("message", (event) => {
    const [port] = event.ports;
    if (!port || !event.source?.url?.startsWith(scope)) return;
    // Do not forward browser diagnostics that can include URLs or local storage details.
    event.waitUntil(command(event.data).then((reply) => port.postMessage(reply),
        (error) => port.postMessage({ error: error.name })));
});
