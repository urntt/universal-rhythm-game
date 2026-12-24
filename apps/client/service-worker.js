// Filled with the exact static file inventory by build_web.py. No chart selected on the device belongs here.
const assets = __URG_ASSETS__;
const scope = self.registration.scope;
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

async function load(cache, file, required) {
    const cached = await cache.match(file.key);
    if (cached) return cached;
    const response = await fetch(file.url, {
        integrity: file.integrity, cache: "no-cache", mode: "same-origin", redirect: "error",
    });
    if (!response.ok) throw Error("HTTP " + response.status);
    try {
        await cache.put(file.key, response.clone());
    } catch (error) {
        // A temporary online preview should still work when the browser's storage is full.
        if (required) throw error;
        console.warn("Could not cache this module", error.name);
    }
    return response;
}

async function prepare(cache, names) {
    for (const file of selected(names)) await load(cache, file, true);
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
    const file = files.get(url.href === scope ? new URL("index.html", scope).href : url.href);
    if (!file) return;
    event.respondWith((async () => {
        const cache = await caches.open(cacheName);
        if (file.group === "samples") {
            // Only explicit offline downloads belong in Cache Storage. Favorites have their own IndexedDB copy.
            return await cache.match(file.key) ?? fetch(request);
        }
        return load(cache, file, false);
    })());
});

async function command({ action, group }) {
    const cache = await caches.open(cacheName);
    if (action === "prepare" && Object.hasOwn(groups, group)) {
        await prepare(cache, groups[group]);
    } else if (action === "remove" && ["samples", "optional"].includes(group)) {
        const names = group === "samples" ? ["samples"] : ["player", "converter", "notices"];
        for (const file of selected(names)) await cache.delete(file.key);
    } else if (action !== "status") {
        throw Error("Unknown offline operation");
    }
    const saved = new Set((await cache.keys()).map((item) => item.url));
    const status = {};
    for (const [name, names] of Object.entries(groups)) {
        const list = selected(names);
        const size = (files) => files.reduce((sum, file) => sum + file.size, 0);
        status[name] = { size: size(list), saved: size(list.filter((file) => saved.has(file.key))) };
    }
    return status;
}

self.addEventListener("message", (event) => {
    const [port] = event.ports;
    if (!port || !event.source?.url?.startsWith(scope)) return;
    event.waitUntil(command(event.data).then((status) => port.postMessage({ status }),
        (error) => port.postMessage({ error: error.name + " " + error.message })));
});
