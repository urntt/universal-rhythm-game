// IndexedDB transactions run their writes directly from the final read callback. Do not await any
// filesystem or Worker operations here: the transaction may auto-commit while control is elsewhere.
import { t } from "./ui.mjs";

const database = "urg-local-player";
const tables = ["entries", "files", "records", "objects", "meta"];
const catalog = ["records", "entries", "meta"];
let opening;

function connect() {
    opening ??= new Promise((resolve, reject) => {
        const request = indexedDB.open(database, 2);
        let blocked = false;
        request.onblocked = () => {
            blocked = true;
            reject(Error(t("请关闭旧版 URG 标签页后刷新", "Close older URG tabs and reload.")));
        };
        request.onupgradeneeded = () => {
            // Keep v1 metadata and files intact until their portable replacements can be verified.
            for (const name of tables) {
                if (!request.result.objectStoreNames.contains(name)) request.result.createObjectStore(name);
            }
        };
        request.onsuccess = () => {
            const db = request.result;
            if (blocked) return db.close();
            db.onversionchange = () => {
                db.close();
                opening = undefined;
            };
            db.onclose = () => { opening = undefined; };
            resolve(db);
        };
        request.onerror = () => reject(request.error);
    }).catch((error) => {
        opening = undefined;
        throw error;
    });
    return opening;
}

async function atomic(names, mode, read, finish) {
    const db = await connect();
    return new Promise((resolve, reject) => {
        const tx = db.transaction(names, mode);
        const stores = Object.fromEntries(names.map((name) => [name, tx.objectStore(name)]));
        let result;
        let failure;
        tx.oncomplete = () => resolve(result);
        tx.onabort = () => reject(failure ?? tx.error ?? Error("IndexedDB"));
        const abort = (error) => {
            failure = error;
            tx.abort();
        };
        try {
            const requests = read(stores);
            // Requests in a transaction complete in the order in which they were issued.
            requests.at(-1).onsuccess = () => {
                try {
                    result = finish(stores, ...requests.map((r) => r.result));
                } catch (error) {
                    abort(error);
                }
            };
        } catch (error) {
            abort(error);
        }
    });
}

function get(name, key) {
    return atomic([name], "readonly", (s) => [s[name].get(key)], (_, value) => value);
}

export const legacyFiles = (key) => get("files", key);
export const object = (hash) => get("objects", hash);
export const settings = () => get("meta", "settings");

// Replace a damaged mapping only if it is still the one we verified. Early v2 blobs did not
// have a token. Their first replacement always carries a fresh token or an OPFS name.
export async function publish(hash, value, previous) {
    let writing = false;
    function commit(next) {
        return atomic(["objects"], "readwrite", (s) => [s.objects.get(hash)], (s, current) => {
            if (current === undefined ? previous !== undefined :
                previous === undefined || current?.name !== previous?.name || current?.token !== previous?.token) {
                return false;
            }
            writing = true;
            s.objects.put(next, hash);
            return true;
        });
    }
    try {
        return await commit(value);
    } catch (error) {
        // Ephemeral WebKit can reject Blob writes even when IndexedDB accepts ArrayBuffers.
        // Retry once in a new transaction, checking the old mapping again after the copy.
        if (!writing || !(value.blob instanceof Blob) || !["UnknownError", "DataCloneError"].includes(error.name)) {
            throw error;
        }
        return commit({ buffer: await value.blob.arrayBuffer(), token: value.token });
    }
}

export function saveSettings(defaults, changed) {
    return atomic(["meta"], "readwrite", (s) => [s.meta.get("settings")], (s, old) => {
        const data = { ...defaults, ...old?.data, ...changed };
        const value = { data, revision: (old?.revision ?? 0) + 1 };
        s.meta.put(value, "settings");
        return value;
    });
}

export function snapshot() {
    return atomic(catalog, "readonly", (s) => [
        s.records.getAll(), s.entries.getAll(), s.meta.get("revision"), s.meta.get("settings"),
    ], (_, entries, legacy, revision = 0, prefs) => ({ entries, legacy, revision, prefs }));
}

// A preview with no user data can be removed by another tab. Never reconstruct it from cached visits,
// ownership, favorites, bookmarks or offsets. A new visit or a v1 migration adds its own data below.
export function freshEntry(seed) {
    return structuredClone({
        card: { ...seed.card, favorite: false, added_at: 0 },
        package: seed.package, selected: seed.selected, ids: seed.ids,
        last_opened: null, managed: false, marks: {},
    });
}

// The caller supplies a synchronous mutation of the latest record, not a stale version from another tab.
// Retire a v1 favorite only after the content-addressed copy of all its originals has been published.
export function update(seed, change, legacyKey) {
    return atomic([...catalog, "files"], "readwrite", (s) => [
        s.records.get(seed.card.id), s.meta.get("revision"), ...(legacyKey ? [s.entries.get(legacyKey)] : []),
    ], (s, current, revision = 0, legacy) => {
        const next = change(current ?? freshEntry(seed), legacy, !current);
        if (next.card.id !== seed.card.id) throw Error("Invalid library key");
        s.records.put(next, next.card.id);
        if (legacy) {
            if (legacy.favorite && !next.managed) throw Error("Originals missing");
            s.entries.delete(legacyKey);
            s.files.delete(legacyKey);
        }
        s.meta.put(revision + 1, "revision");
        return next;
    });
}

export function keepEntry(entry) {
    return entry.card.favorite || entry.managed || Object.keys(entry.marks).length > 0 ||
        Object.keys(entry.visual_offsets_ms ?? {}).length > 0;
}

export function clearRecent() {
    return atomic(catalog, "readwrite", (s) => [
        s.records.getAll(), s.entries.getAll(), s.meta.get("revision"),
    ], (s, records, legacy, revision = 0) => {
        for (const entry of records) {
            const id = entry.card.id;
            if (keepEntry(entry)) {
                s.records.put({ ...entry, last_opened: null }, id);
            } else {
                s.records.delete(id);
            }
        }
        for (const old of legacy) {
            if (old.favorite || Object.keys(old.marks ?? {}).length) s.entries.put({ ...old, last: 0 }, old.key);
            else s.entries.delete(old.key);
        }
        s.meta.put(revision + 1, "revision");
    });
}

export class Conflict extends Error {
    constructor() {
        super(t("数据已变动，请重新打开备份页", "Data changed. Reopen Backups."));
    }
}

export function restore(expected, entries, preferences) {
    return atomic(["records", "meta"], "readwrite", (s) => [
        s.meta.get("revision"), s.meta.get("settings"),
    ], (s, revision = 0, settings) => {
        if ((entries && revision !== expected.revision) ||
            (preferences && settings?.revision !== expected.prefs?.revision)) {
            throw new Conflict();
        }
        if (entries) {
            for (const entry of entries) s.records.put(entry, entry.card.id);
            s.meta.put(revision + 1, "revision");
        }
        if (preferences) {
            s.meta.put({ data: preferences, revision: (settings?.revision ?? 0) + 1 }, "settings");
        }
    });
}
