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

async function transaction(names, mode, start) {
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
        // Requests in a transaction complete in order. Issue each batch from
        // the final callback of the preceding batch to keep the transaction alive.
        const after = (requests, next) => {
            requests.at(-1).onsuccess = () => {
                try {
                    next(...requests.map((r) => r.result));
                } catch (error) {
                    abort(error);
                }
            };
        };
        try {
            start(stores, after, value => { result = value; });
        } catch (error) {
            abort(error);
        }
    });
}

function atomic(names, mode, read, finish) {
    return transaction(names, mode, (stores, after, done) => {
        after(read(stores), (...values) => done(finish(stores, ...values)));
    });
}

function get(name, key) {
    return atomic([name], "readonly", (s) => [s[name].get(key)], (_, value) => value);
}

export const legacyFiles = (key) => get("files", key);
export const object = (hash) => get("objects", hash);
export const settings = () => get("meta", "settings");

// Play skins stay out of the chart object store. Deleting a chart or clearing its history must
// not remove shared media. A stale tab cannot overwrite another tab's presets or installations.
export const skinState = () => get("meta", "skin-state");
export async function skinFile(id) {
    const value = await get("meta", "skin:" + id);
    return value instanceof ArrayBuffer ? new Blob([value]) : value;
}

const rejectsBlob = error => ["UnknownError", "DataCloneError"].includes(error.name);

// Ephemeral WebKit can accept Blobs in memory but abort the transaction while storing
// them. Convert only after that abort, outside IndexedDB, then repeat all version checks.
async function writeSkinFiles(files, commit) {
    let writing = false;
    try {
        return await commit((store, id, file) => {
            writing = true;
            store.put(file, "skin:" + id);
        });
    } catch (error) {
        if (!writing || !rejectsBlob(error)) throw error;
        const copies = new Map();
        for (const [id, file] of files) {
            if (!(file instanceof Blob)) throw error;
            copies.set(id, await file.arrayBuffer());
        }
        return commit((store, id) => store.put(copies.get(id), "skin:" + id));
    }
}

export function saveSkins(revision, book, add, remove) {
    const commit = write => atomic(["meta"], "readwrite", (s) => [s.meta.get("skin-state")], (s, previous) => {
        if ((previous?.revision ?? 0) !== revision) {
            throw Error(t("皮肤设置已在其他页面更改，请重新打开谱面",
                "Skin settings changed in another tab. Reopen the chart."));
        }
        const ids = new Set(previous?.ids);
        if (add) {
            write(s.meta, add.id, add.file);
            ids.add(add.id);
        }
        if (remove) {
            s.meta.delete("skin:" + remove);
            ids.delete(remove);
        }
        const value = { revision: revision + 1, ids: [...ids], book };
        s.meta.put(value, "skin-state");
        return value.revision;
    });
    return writeSkinFiles(add ? [[add.id, add.file]] : [], commit);
}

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
        if (!writing || !(value.blob instanceof Blob) || !rejectsBlob(error)) {
            throw error;
        }
        return commit({ buffer: await value.blob.arrayBuffer(), token: value.token });
    }
}

// Split the previous combined switch before merging new values. An unrelated write must not
// turn screen effects back on for a returning player or overwrite a choice made in another tab.
export function splitEffects(saved) {
    if (typeof saved?.effects !== "boolean" || typeof saved.screenEffects === "boolean") return saved;
    return { ...saved, screenEffects: saved.effects };
}

export function saveSettings(defaults, changed) {
    return atomic(["meta"], "readwrite", (s) => [s.meta.get("settings")], (s, old) => {
        const data = { ...defaults, ...splitEffects(old?.data), ...changed };
        const value = { data, revision: (old?.revision ?? 0) + 1 };
        s.meta.put(value, "settings");
        return value;
    });
}

export function snapshot() {
    return readCatalog(false);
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
        // A delayed checkpoint can lose its visit to a clear in another tab. Never insert the fallback row.
        if (next === undefined) return;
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
        Object.keys(entry.visual_offsets_ms ?? {}).length > 0 || Object.keys(entry.view_overrides ?? {}).length > 0;
}

// Bound structured cloning per task, even for a catalog of entirely saved packages.
const BATCH = 128;
const currentVisit = {
    key: row => row?.card?.id, keep: keepEntry, field: "last_opened", empty: null,
};
const oldVisit = {
    key: row => row?.key, keep: row => row.favorite || Object.keys(row.marks ?? {}).length > 0,
    field: "last", empty: 0,
};

function readEntries(store, after, clear, done) {
    const entries = [];
    let first, last;
    // Only adjacent disposable records can share a delete. A run may cross
    // batch boundaries. Both reads see the same keys in primary key order.
    function removeRun() {
        if (first === undefined) return;
        store.delete(IDBKeyRange.bound(first, last));
        first = undefined;
    }
    function visit(key, row) {
        if (typeof key !== "string" || key !== clear.key(row)) {
            throw Error(t("曲库记录与索引不符，已保留最近记录。",
                "A library record does not match its key. Visits were kept."));
        }
        if (!clear.keep(row)) {
            first ??= key;
            last = key;
            return;
        }
        removeRun();
        if (row[clear.field] !== clear.empty) {
            row[clear.field] = clear.empty;
            if (clear === currentVisit) delete row.resume_seconds;
            store.put(row, key);
        }
        entries.push(row);
    }
    function read(range) {
        after([store.getAllKeys(range, BATCH), store.getAll(range, BATCH)], (keys, rows) => {
            if (clear) rows.forEach((row, i) => visit(keys[i], row));
            else entries.push(...rows);
            if (keys.length === BATCH) return read(IDBKeyRange.lowerBound(keys.at(-1), true));
            removeRun();
            done(entries);
        });
    }
    read();
}

function readMeta(s) {
    return [s.meta.get("revision"), s.meta.get("settings")];
}

function readCatalog(clear) {
    return transaction(catalog, clear ? "readwrite" : "readonly", (s, after, done) => {
        readEntries(s.records, after, clear && currentVisit, entries => {
            readEntries(s.entries, after, clear && oldVisit, legacy => {
                after(readMeta(s), (revision = 0, prefs) => {
                    if (clear) s.meta.put(++revision, "revision");
                    done({ entries, legacy, revision, prefs });
                });
            });
        });
    });
}

export function clearRecent() {
    return readCatalog(true);
}

export class Conflict extends Error {
    constructor() {
        super(t("数据已变动，请重新打开备份页", "Data changed. Reopen Backups."));
    }
}

function backupMeta(s, skins) {
    const reads = readMeta(s);
    if (skins) reads.push(s.meta.get("skin-state"));
    return reads;
}

function checkVersions(expected, library, preferences, revision, settings, skins, previous) {
    if ((library && revision !== expected.revision) ||
        (preferences && settings?.revision !== expected.prefs?.revision) ||
        (skins && (previous?.revision ?? 0) !== (expected.skins?.revision ?? 0))) {
        throw new Conflict();
    }
}

// The reviewed inventory is already in memory. Check only the selected versions in one transaction.
export function checkExport(expected, selected) {
    const skins = selected.presets || selected.packs;
    return atomic(["meta"], "readonly", s => backupMeta(s, skins), (_, revision = 0, settings, previous) => {
        checkVersions(expected, selected.library || selected.originals, selected.settings, revision, settings,
            skins, previous);
    });
}

export function restore(expected, entries, preferences, skins) {
    const commit = putSkin => transaction(["records", "meta"], "readwrite", (s, after) => {
        after(backupMeta(s, skins), (revision = 0, settings, previous) => {
            checkVersions(expected, entries, preferences, revision, settings, skins, previous);
            if (skins) {
                const ids = new Set(previous?.ids);
                for (const [id, file] of skins.files) {
                    putSkin(s.meta, id, file);
                    ids.add(id);
                }
                s.meta.put({
                    book: skins.book ?? previous?.book ?? {}, ids: [...ids], revision: (previous?.revision ?? 0) + 1,
                }, "skin-state");
            }
            if (preferences) {
                s.meta.put({ data: preferences, revision: (settings?.revision ?? 0) + 1 }, "settings");
            }
            if (!entries) return;
            const rows = entries[Symbol.iterator]();
            function write() {
                let request;
                for (let i = 0; i < BATCH; ++i) {
                    const { value: entry, done } = rows.next();
                    if (done) {
                        s.meta.put(revision + 1, "revision");
                        return;
                    }
                    request = s.records.put(entry, entry.card.id);
                }
                after([request], write);
            }
            write();
        });
    });
    return writeSkinFiles(skins?.files ?? [], commit);
}
