// Browser-only integration tests. The loopback server mounts this file beside the static distribution.
import { $, el } from "./ui.mjs";
import { Library } from "./library.mjs";
import { Client } from "./client.mjs";
import { digest, original, reopen } from "./originals.mjs";
import * as db from "./database.mjs";
import { loadPreferences, save, flushSettings } from "./settings.mjs";

function check(condition, description) {
    if (!condition) throw Error(description);
    $("results").append(el("li", description));
}

async function rejects(fn, description) {
    try {
        await fn();
    } catch {
        check(true, description);
        return;
    }
    throw Error(description);
}

function seed(records) {
    return new Promise((resolve, reject) => {
        const request = indexedDB.open("urg-local-player", 1);
        let fresh = false;
        request.onupgradeneeded = () => {
            fresh = true;
            const entries = request.result.createObjectStore("entries");
            const contents = request.result.createObjectStore("files");
            for (const { item, files } of records) {
                entries.add(item, item.key);
                if (files) contents.add(files, item.key);
            }
        };
        request.onerror = () => reject(request.error);
        request.onsuccess = () => {
            request.result.close();
            if (fresh) resolve();
            else reject(Error("Existing library. Restart the test server for a fresh origin."));
        };
    });
}

async function run() {
    if (location.hostname !== "127.0.0.1") throw Error("Loopback only");
    if (localStorage.getItem("urg.preferences.1") !== null) throw Error("Existing settings. Restart the test server.");
    const array = (text) => new TextEncoder().encode(text);
    const files = [
        { name: "maidata.txt", data: array("&title=Storage test\n&artist=Local\n&inote_5=(120){4}1,2,E\n") },
        { name: "track.mp3", data: new Uint8Array([3, 1]) },
        { name: "bg.png", data: new Uint8Array([4, 2]) },
    ];
    const pairs = await Promise.all(files.map(async ({ name, data }) => [name, await digest(data)]));
    const key = await digest(array(JSON.stringify(pairs)));
    const client = new Client();
    const { record, tolerance } = await client.call("catalog", { files });
    const id = record.selected;
    const item = {
        key, title: "Storage test", artist: "Local", name: files[0].name, format: "simai", sample: false,
        id, last: 200, favorite: true, levels: [[id, "Master"]], designers: [], marks: { [id]: [0.5, 1] },
    };
    await seed([
        { item, files },
        { item: { ...item, key: "sample-adx", id: "remaster", format: "adx", sample: true,
            favorite: false, marks: { remaster: [68.25] } } },
        { item: { ...item, key: "0".repeat(64), favorite: false, title: "Needs original" } },
    ]);
    localStorage.setItem("urg.preferences.1", JSON.stringify({ theme: "light", rate: 0.75, offset: -23, lang: "en" }));
    const prefs = await loadPreferences();
    check(prefs.theme === "light" && prefs.rate === 0.75 && prefs.offset === -23, "v1 preferences migrated");
    prefs.rate = 1.5;
    save(prefs);
    await flushSettings();
    check((await loadPreferences()).rate === 1.5, "IndexedDB settings win on reload");
    await db.saveSettings(prefs, { music: 21 });
    for (let i = 0; i <= 100; ++i) {
        prefs.hits = i;
        save(prefs);
    }
    await flushSettings();
    const concurrent = (await db.settings()).data;
    check(concurrent.music === 21 && concurrent.hits === 100, "Slider changes preserve other tabs' settings");
    const library = new Library();
    await library.load();
    await library.prepareBackup();
    const data = await db.snapshot();
    check(data.entries.length === 2 && data.legacy.length === 1, "Unrecoverable temporary record preserved");
    const saved = data.entries.find((entry) => entry.card.id === record.card.id);
    check(saved.managed && saved.card.favorite && saved.last_opened === 200, "Favorite migrated with original visit");
    check(saved.marks[id].length === 2 && saved.selected === id, "Bookmarks and difficulty migrated");
    const adx = data.entries.find((entry) => entry.card.format === "adx");
    check(adx.marks.remaster[0].position === 68.25, "Bundled sample migrated without downloading media");
    const copies = await reopen(saved);
    check(copies[1].name === "bg.png" && copies[2].data[1] === 1, "Reopen resolves sidecars by digest");
    const object = await db.object(saved.package.files[0].hash);
    check(object.name || object.blob, object.name ? "OPFS originals verified" : "IndexedDB originals verified");
    const player = {
        source: { files }, info: { record, id, bookmarkTolerance: tolerance },
        timeline: {}, invalidate() {},
    };
    await library.opened(player);
    await library.favorite(player);
    await library.mark(player, 0.25);
    await db.update(saved, (entry) => {
        entry.marks[id].push({ position: 2, label: "Outro" });
        return entry;
    });
    await library.mark(player, 0.5);
    const updated = (await db.snapshot()).entries.find((entry) => entry.card.id === saved.card.id);
    check(updated.managed && !updated.card.favorite, "Unstar preserves retained originals");
    check(updated.marks[id].length === 3 && updated.marks[id][2].label === "Outro", "Concurrent mark preserved");
    await rejects(() => db.restore(data, data.entries, null), "Stale restore refused before publishing");
    const op = (action, params) => client.call("backup", { ...params, action });
    const selected = { settings: true, library: true, originals: true };
    let result = await op("save", { selected, entries: [updated], preferences: prefs });
    while (result.next) result = await op("append", { bytes: await original(result.next) });
    const file = new File([result.blob], "test.zip");
    const info = await op("inspect", { files: [file] });
    check(info.depth === 1 && info.candidates.length === 3, "ZIP reads through the browser worker");
    const summary = await op("preview", { local: [], retained: [], selected });
    check(summary.added === 1 && summary.missing === 0, "Preview verifies complete original set");
    const restored = await op("restore", { selected });
    const before = await db.snapshot();
    await db.restore(before, restored.entries, restored.preferences);
    const after = await db.snapshot();
    check(after.prefs.data.offset === -23 && after.entries.length === 2, "Atomic index and settings write");
    const stale = await db.snapshot();
    await db.saveSettings(prefs, { rate: 1 });
    await rejects(() => db.restore(stale, restored.entries, restored.preferences), "Settings conflict is atomic");
    check((await db.snapshot()).revision === stale.revision, "No partial index on settings conflict");
    await db.clearRecent();
    const cleared = await db.snapshot();
    check(cleared.entries.length === 2 && cleared.entries.every((e) => !e.last_opened), "Clear preserves marks");
    client.dispose();
}

$("run").onclick = async () => {
    $("run").disabled = true;
    $("result").textContent = "Running…";
    try {
        await run();
        $("result").textContent = "All browser storage tests passed.";
    } catch (error) {
        $("result").textContent = "Failed: " + error.message;
    }
};
