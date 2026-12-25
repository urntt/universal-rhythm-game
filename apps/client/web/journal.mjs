import { capture, encodeFault } from "./faults.mjs";

// Keep diagnostic history independent of the library, portable backups and service worker caches.
// An auto-increment within the same transaction distinguishes two tabs writing in the same millisecond.
const database = "urg-local-diagnostics";
const temporaryLimit = 2048;
const backlog = 128;
// A failing animation callback may throw once per frame. Bound a burst independently of retention.
const burst = 8;
const minute = 60000;

export function openJournal(name = database) {
    return new Promise((resolve, reject) => {
        let blocked = false;
        const request = indexedDB.open(name, 1);
        request.onblocked = () => {
            blocked = true;
            reject(Error("diagnostics blocked"));
        };
        request.onupgradeneeded = () => {
            for (const name of ["meta", "log", "crash"]) request.result.createObjectStore(name);
        };
        request.onsuccess = () => {
            const db = request.result;
            if (blocked) db.close();
            else resolve(db);
        };
        request.onerror = () => reject(request.error);
    });
}

function prune(store, since, limit, done) {
    // Compound keys sort first by time, then by a transactionally assigned sequence.
    // [since] sorts before every [since, sequence], keeping the entire boundary millisecond.
    store.delete(IDBKeyRange.upperBound([since]));
    const count = store.count();
    count.onsuccess = () => {
        const excess = count.result - limit;
        if (excess <= 0) return done();
        const request = store.openKeyCursor();
        let skipped = false;
        request.onsuccess = () => {
            const cursor = request.result;
            if (!skipped && excess > 1) {
                skipped = true;
                cursor.advance(excess - 1);
            } else {
                store.delete(IDBKeyRange.upperBound(cursor.key));
                done();
            }
        };
    };
}

function valid(options, policy) {
    return policy && Object.keys(policy).length === 4 &&
        options.levels.includes(policy.level) && options.days.includes(policy.days) &&
        options.capacities.includes(policy.capacity) && options.days.includes(policy.crashDays);
}

function allowed(options, policy, record) {
    if (!Number.isSafeInteger(record?.at) || record.at < 0 || record.at > options.latest) return false;
    const type = options.events.find((item) => item.name === record.event);
    return type && (!policy || options.levels.indexOf(type.level) <= options.levels.indexOf(policy.level));
}

const limit = (options, policy) => Math.floor(policy.capacity * 1000000 / options.recordBytes);

// Never trust arbitrary fields from a caller or from the origin's database. Reconstruct the
// two allowed fields. A corrupt row is counted and omitted, not copied into the report.
function readRows(rows, options) {
    const records = [];
    for (const entry of rows) {
        if (allowed(options, null, entry)) records.push({ at: entry.at, event: entry.event });
    }
    return { records, skipped: rows.length - records.length };
}

// Read only one newest-first page. Decode each record against the Rust schema before displaying it.
function readCrashes(crashes, options, offset, out) {
    const count = crashes.count();
    count.onsuccess = () => {
        out.crashCount = count.result;
        if (offset === undefined) return;
        const size = options.crashPage;
        out.offset = Math.min(offset, Math.floor(Math.max(0, count.result - 1) / size) * size);
        out.crashes = [];
        out.skipped = 0;
        let advance = out.offset;
        const request = crashes.openCursor(null, "prev");
        request.onsuccess = () => {
            const cursor = request.result;
            if (!cursor) return;
            if (advance) {
                cursor.advance(advance);
                advance = 0;
                return;
            }
            const at = cursor.key?.[0];
            const text = cursor.value;
            if (Number.isSafeInteger(at) && typeof text === "string" && text.length <= options.crashBytes) {
                out.crashes.push({ at, text });
            } else {
                out.skipped++;
            }
            if (out.crashes.length + out.skipped < size) cursor.continue();
        };
    };
}

function checkNotice(meta, crashes, out) {
    const key = meta.get("notice");
    key.onsuccess = () => {
        const id = key.result;
        if (!id) return;
        meta.delete("notice");
        if (Array.isArray(id) && id.length === 2 && id.every(Number.isSafeInteger)) {
            const present = crashes.getKey(id);
            present.onsuccess = () => { out.notice = !!present.result; };
        }
    };
}

function update(db, options, now, operation) {
    return new Promise((resolve, reject) => {
        const tx = db.transaction(["meta", "log", "crash"], "readwrite");
        const meta = tx.objectStore("meta");
        const log = tx.objectStore("log");
        const crashes = tx.objectStore("crash");
        const previous = meta.get("policy");
        const sequence = meta.get("sequence");
        const output = {};
        tx.oncomplete = () => resolve(output);
        tx.onabort = () => reject(tx.error ?? Error("diagnostic storage unavailable"));
        sequence.onsuccess = () => {
            const saved = previous.result ?? options.defaults;
            // An unrecognized policy must never turn recording on or shorten the retention period.
            if (!valid(options, saved)) return tx.abort();
            const conflict = operation.expected && Object.keys(operation.expected)
                .some((key) => operation.expected[key] !== saved[key]);
            if (conflict) output.conflict = true;
            const policy = output.policy = conflict ? saved : operation.policy ?? saved;
            if (operation.policy && !conflict) meta.put(policy, "policy");
            let serial = sequence.result ?? 0;
            if (!Number.isSafeInteger(serial) || serial < 0) return tx.abort();
            if (operation.clear) log.clear();
            if (operation.clearCrashes) {
                crashes.clear();
                meta.delete("notice");
            }
            for (const { at, text } of operation.crashes ?? []) {
                const key = [at, ++serial];
                crashes.add(text, key);
                meta.put(key, "notice");
            }
            for (const entry of operation.entries ?? []) {
                if (allowed(options, policy, entry)) {
                    log.add({ at: entry.at, event: entry.event }, [entry.at, ++serial]);
                }
            }
            if (!Number.isSafeInteger(serial)) return tx.abort();
            if (serial !== (sequence.result ?? 0)) meta.put(serial, "sequence");
            else if (!operation.read && !operation.startup && operation.history === undefined) return;
            crashes.delete(IDBKeyRange.upperBound([now - policy.crashDays * options.dayMs]));
            if (operation.startup) checkNotice(meta, crashes, output);
            if (operation.read || operation.history !== undefined) {
                readCrashes(crashes, options, operation.history, output);
            }
            const since = now - policy.days * options.dayMs;
            prune(log, since, limit(options, policy), () => {
                if (!operation.read) return;
                const request = log.getAll(undefined, options.maxRecords);
                request.onsuccess = () => Object.assign(output, readRows(request.result, options));
            });
        };
    });
}

export class Journal {
    #pending = [];
    #faults = [];
    #recent = [];
    #temporaryCrashes = [];
    renderer = "";
    onNotice;
    #tail = Promise.resolve();
    #temporary = [];
    #scheduled = false;
    #connect;
    #clock;
    #storage;
    #policy;
    #options;

    constructor(open = openJournal, now = Date.now) {
        this.#connect = open;
        this.#clock = now;
    }

    get options() { return this.#options; }
    get temporary() { return this.#storage === false; }

    // No engine download for the app shell. The first existing worker passes the Rust event
    // table and defaults. Before then the bounded pending queue never touches durable storage.
    configure(options) {
        if (this.#options) return;
        this.#options = options;
        this.#policy = options.defaults;
        void this.#enqueue({ startup: true }).then(({ notice }) => {
            if (notice) this.onNotice?.();
        });
        this.#flush();
    }

    record(event) {
        if (typeof event !== "string" || event.length > 64) return;
        if (this.#pending.length === backlog) this.#pending.shift();
        this.#pending.push({ at: this.#clock(), event });
        this.#schedule();
    }

    fault(cause, event) {
        const now = this.#clock();
        this.#recent = this.#recent.filter((at) => at <= now && at > now - minute);
        if (this.#recent.length >= burst || this.#faults.length >= burst) return;
        const fault = capture(cause, event, this.renderer, now);
        if (!fault) return;
        this.#recent.push(now);
        this.#faults.push(fault);
        this.#schedule();
    }

    #schedule() {
        if (this.#options && !this.#scheduled) {
            this.#scheduled = true;
            queueMicrotask(() => this.#flush());
        }
    }

    #flush() {
        this.#scheduled = false;
        const crashes = this.#faults.splice(0).map((f) => encodeFault(f, this.#options)).filter(Boolean);
        if (this.#pending.length || crashes.length) this.#enqueue({ entries: this.#pending.splice(0), crashes });
    }

    #enqueue(operation) {
        this.#tail = this.#tail.then(() => this.#perform(operation));
        return this.#tail;
    }

    async #perform(operation) {
        const now = this.#clock();
        const options = this.#options;
        if (!this.temporary) {
            try {
                this.#storage ??= await this.#connect();
                const storage = this.#storage;
                storage.onversionchange = () => storage.close();
                const output = await update(this.#storage, options, now, operation);
                this.#policy = output.policy;
                return output;
            } catch {
                this.#storage?.close();
                this.#storage = false;
                // A read error may be hiding an explicit opt-out. Require a new choice before
                // keeping any events, even in this tab's temporary log.
                this.#policy = { ...this.#policy, level: null };
            }
        }
        const policy = this.#policy = operation.policy ?? this.#policy;
        if (operation.clearCrashes) this.#temporaryCrashes = [];
        this.#temporaryCrashes.push(...(operation.crashes ?? []));
        this.#temporaryCrashes = this.#temporaryCrashes
            .filter((row) => row.at >= now - policy.crashDays * options.dayMs).slice(-options.crashPage);
        if (operation.clear) this.#temporary = [];
        for (const entry of operation.entries ?? []) {
            if (allowed(options, policy, entry)) this.#temporary.push(entry);
        }
        this.#temporary = this.#temporary
            .filter((entry) => entry.at >= now - policy.days * options.dayMs)
            .slice(-Math.min(temporaryLimit, limit(options, policy)));
        return {
            policy, records: [...this.#temporary], skipped: 0, crashCount: this.#temporaryCrashes.length,
            offset: 0, crashes: [...this.#temporaryCrashes].reverse(),
        };
    }

    read() {
        this.#flush();
        return this.#enqueue({ read: true });
    }

    save(policy, expected) {
        if (!valid(this.#options, policy)) throw Error("invalid recording options");
        this.#flush();
        const { level, days, capacity, crashDays } = policy;
        return this.#enqueue({ read: true, policy: { level, days, capacity, crashDays }, expected });
    }

    clear() {
        this.#flush();
        return this.#enqueue({ read: true, clear: true });
    }

    history(offset = 0) {
        if (!Number.isSafeInteger(offset) || offset < 0 || offset > 0xffffffff ||
            offset % this.#options.crashPage) throw Error("invalid history offset");
        this.#flush();
        return this.#enqueue({ history: offset });
    }

    clearCrashes() {
        this.#flush();
        return this.#enqueue({ read: true, clearCrashes: true });
    }
}

export const journal = new Journal();
export const logEvent = (name) => journal.record(name);
