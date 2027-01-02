// Browser-only integration tests. The loopback server mounts this file beside the static distribution.
import { $, el } from "./ui.mjs";
import { Library } from "./library.mjs";
import { official } from "./official.mjs";
import { Journal, journal, openJournal } from "./journal.mjs";
import { Client } from "./client.mjs";
import { available, digest, original, reopen, retain } from "./originals.mjs";
import { Transfer } from "./transfer.mjs";
import * as db from "./database.mjs";
import { loadPreferences, save, flushSettings, portablePreferences } from "./settings.mjs";

function check(condition, description) {
    if (!condition) throw Error(description);
    $("results").append(el("li", description));
}

async function rejects(fn, description, expectedName) {
    try {
        await fn();
    } catch (error) {
        if (expectedName && error.name !== expectedName) throw error;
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

async function retrySettings(prefs, library) {
    const put = IDBObjectStore.prototype.put;
    let attempts = 0;
    const flow = new Transfer();
    try {
        IDBObjectStore.prototype.put = function(value, key) {
            if (this.name === "meta" && key === "settings" && ++attempts <= 2) {
                throw new DOMException("Synthetic full disk", "QuotaExceededError");
            }
            return put.apply(this, arguments);
        };
        for (const n of [24, 53, 42]) {
            prefs.hits = n;
            save(prefs);
        }
        await rejects(flushSettings, "A failed settings write stays pending", "QuotaExceededError");
        const load = () => flow.load(library);
        await rejects(load, "Backup waits for preferences while storage is full", "QuotaExceededError");
        check(attempts === 2, "Opening backups retries unsaved preferences once");
        // This write belongs to a different tab. Retrying only the failed keys must preserve it.
        await db.saveSettings({}, { music: 37 });
        await load();
        const saved = (await db.settings()).data;
        check(saved.hits === 42 && saved.music === 37, "Retry preserves the latest edit and other tabs' values");
        check($("notice").hidden, "Successful retry dismisses the failed settings warning");
        await load();
        check(attempts === 4, "Reading again without edits does not rewrite settings");
    } finally {
        IDBObjectStore.prototype.put = put;
        flow.close();
    }
}

async function backupReads(library, saved) {
    const flow = new Transfer();
    const index = { library: true, originals: false, settings: false };
    const prefs = { ...index, library: false, settings: true };
    const files = { ...index, library: false, originals: true };
    const save = selected => flow.save(selected, false, () => {}).catch(error => {
        if (error instanceof db.Conflict) return null;
        throw error;
    });
    const getAll = IDBObjectStore.prototype.getAll;
    let reads = 0;
    try {
        IDBObjectStore.prototype.getAll = function() {
            if (this.name === "records") ++reads;
            return getAll.apply(this, arguments);
        };
        // The two packages fit in one batch. The old temporary row has no original to migrate.
        const inventory = await flow.load(library);
        check(reads === 1 && inventory.packages === 2 && inventory.legacy === 1,
            "Opening Backups reads each package once when no v1 migration is needed");
        await db.saveSettings({}, {});
        check(await save(prefs) === null && (await save(index))?.size,
            "A preference edit blocks preference export but leaves the reviewed library usable");
        check(reads === 1, "Export checks versions without scanning the catalog again");

        await flow.load(library);
        await db.update(saved, entry => entry);
        check(await save(index) === null && await save(files) === null && (await save(prefs))?.size,
            "A library edit blocks both originals and index export, but not preferences");
        check(reads === 2, "Only reopening Backups scans the library again");
    } finally {
        IDBObjectStore.prototype.getAll = getAll;
        flow.close();
    }
}

async function backupChecks(library, saved, id, player) {
    const flow = new Transfer();
    const all = { library: true, settings: true, originals: true };
    const index = { library: true, settings: false, originals: false };
    const progress = [];
    const report = (done) => progress.push(done);
    try {
        const inventory = await flow.load(library);
        check(inventory.packages === 2 && inventory.files === 3 && !inventory.failed, "Backup inventory");
        const full = new File([await flow.save(all, false, report)], "full.zip");
        check(progress.join(",") === "1,2,3", "Each original written once");
        await db.update(saved, (entry) => {
            entry.marks[id].push({ position: 4, label: "After full backup" });
            return entry;
        });
        await rejects(() => flow.save(all, false, report), "Outdated export refused");
        await flow.load(library);
        const base = await flow.inspect([full]);
        check(base.depth === 1 && base.categories.settings, "Full backup is selectable");
        progress.length = 0;
        const increment = new File([await flow.save(index, true, report)], "delta.zip");
        check(!progress.length, "Index-only increment does not request original bytes");
        await rejects(() => flow.inspect([increment]), "Detached increment refused");
        await db.update(saved, (entry) => {
            entry.marks[id].pop();
            return entry;
        });
        await flow.load(library);
        const chain = await flow.inspect([increment, full]);
        check(chain.depth === 2 && chain.categories.originals, "Out-of-order selection resolves to the complete chain");
        const preview = await flow.preview(all);
        check(preview.matched === 2 && preview.bookmarks === 1 && preview.originals === 3, "Preview finds delta");
        await rejects(() => flow.restore(index, report), "Unreviewed selection refused");
        await db.saveSettings({}, {
            rate: 2, video: false, brightness: 0, calibrationTarget: "wired", wiredOffset: 0, bluetoothOffset: -75,
        });
        await rejects(() => flow.restore(all, report), "Concurrent preference change blocks combined restore");
        const local = await db.snapshot();
        check(local.entries.find((e) => e.card.id === saved.card.id).marks[id].length === 3,
            "Refused restore leaves marks unchanged");
        await flow.preview(index);
        const merged = await flow.restore(index, report);
        const result = await db.snapshot();
        const marks = result.entries.find((e) => e.card.id === saved.card.id).marks[id];
        check(!merged.prefs && result.prefs.data.rate === 2 && marks.at(-1).label === "After full backup",
            "Selective restore preserves current preferences");
        const refreshed = await flow.load(library, player);
        check(refreshed.packages === 2 && player.timeline.marks.includes(4) &&
            library.label(id, 4) === marks.at(-1).label,
            "Restoring the library updates the player and the next inventory together");
        await flow.inspect([increment, full]);
        await flow.preview(all);
        const applied = await flow.restore(all, report);
        check(applied.prefs.rate === 1 && applied.missing === 0, "Increments inherit unselected categories");
        check(applied.prefs.video === false && applied.prefs.brightness > 0,
            "Restore keeps the local video switch and imports brightness");
        const stored = (await db.settings()).data;
        check(applied.prefs.calibrationTarget === "wired" && stored.wiredOffset === 0 && stored.bluetoothOffset === -75,
            "Preference restore keeps the local output selection and explicit zero");
        const file = saved.package.files[0];
        const previous = await db.object(file.hash);
        const expected = await original(file);
        const corrupt = { blob: new Blob([new Uint8Array(file.bytes)]) };
        check(await db.publish(file.hash, corrupt, previous), "Simulate damage under an existing managed entry");
        await flow.load(library);
        const incomplete = await flow.inspect([full, increment]);
        check(incomplete.damaged === 1, "Inspect identifies a damaged local copy");
        check((await flow.preview(index)).missing === 1, "An existing record alone does not supply its original");
        await retain(file, expected);
        await rejects(() => flow.restore(index, report), "A repaired original invalidates a missing-file preview");
        const repaired = await db.object(file.hash);
        check(await db.publish(file.hash, corrupt, repaired), "Simulate renewed damage on the same card");
        await flow.load(library);
        await flow.inspect([increment, full]);
        check((await flow.preview(index)).missing === 1, "Fresh preview checks the repaired file again");
        check((await flow.restore(index, report)).missing === 1, "Index-only restore still needs originals");
        const find = async () => (await db.snapshot()).entries.find((e) => e.card.id === saved.card.id);
        check(!(await find()).managed, "The damaged package can be reselected after index-only restore");
        await flow.load(library);
        await flow.inspect([full, increment]);
        check((await flow.preview(all)).missing === 0, "Verified backup files can complete the same package");
        await flow.restore(all, report);
        check((await find()).managed, "A complete restore makes the package available again");
        check((await original(file)).every((v, i) => v === expected[i]), "Restoring originals repairs the local copy");
        await db.saveSettings({}, { calibrationTarget: "global" });
    } finally {
        flow.close();
    }
}

async function reconnectMedia(library, saved, client, chart) {
    const onlyFiles = { library: false, settings: false, originals: true };
    const { record } = await client.call("catalog", { files: [chart] });
    const op = (action, params) => client.call("backup", { ...params, action });
    const start = await op("save", { selected: onlyFiles, entries: [{ ...record, managed: true }] });
    const { blob } = await op("append", { bytes: await original(start.next) });
    const archive = new File([blob], "chart-only.zip");
    const file = saved.package.files[0];
    const broken = { buffer: new ArrayBuffer(file.bytes), token: "damaged-chart" };
    check(await db.publish(file.hash, broken, await db.object(file.hash)), "Damage just the loose chart");
    await db.update(saved, entry => ({ ...entry, managed: false }));
    const flow = new Transfer();
    try {
        await flow.load(library);
        await flow.inspect([archive]);
        const summary = await flow.preview(onlyFiles);
        check(summary.originals === 1 && !summary.added, "The second ZIP has no index, cover or music");
        const media = saved.package.files[1];
        const intact = await original(media);
        const previous = await db.object(media.hash);
        const damage = { buffer: new ArrayBuffer(media.bytes), token: "damaged-cover" };
        check(await db.publish(media.hash, damage, previous), "Damage a companion after preview");
        await rejects(() => flow.restore(onlyFiles, () => {}), "Changed local media stops a partial restore");
        check((await db.object(file.hash)).token === broken.token, "No chart published after a stale preview");
        await retain(media, intact);
        check((await original(media)).length === media.bytes, "Put back the local companion");
        await flow.inspect([archive]);
        await flow.preview(onlyFiles);
        await flow.restore(onlyFiles, () => {});
        const { entries } = await db.snapshot();
        const result = entries.find(e => e.card.id === saved.card.id);
        check((await reopen(result)).length === 3, "All three original files are intact");
        check(result.managed, "Restoring just the chart reconnects the existing music and cover");
        check(!entries.some(e => e.card.id === record.card.id), "The chart alone is not a new library entry");
    } finally {
        flow.close();
    }
}

async function offsetChecks(record, bookmarkTolerance) {
    const make = (id) => ({
        source: {}, info: { record, id, bookmarkTolerance }, chartSession: {}, timeline: {}, invalidate() {},
    });
    const view = new Library();
    const other = new Library();
    await view.load();
    await other.load();
    const a = make(record.ids[0]);
    const b = make(record.ids[1]);
    await view.opened(a);
    await other.opened(b);
    check(a.chartOffsetMs === 0 && b.chartOffsetMs === 0, "No correction by default");
    await Promise.all([view.setChartOffset(a, 18), other.setChartOffset(b, -22)]);
    const lookup = async () => (await db.snapshot()).entries.find((e) => e.card.id === record.card.id);
    await Promise.all([view.setOverride(a, "scroll", 1.5), other.setOverride(b, "touchLine", false)]);
    await view.setOverride(a, "touchSpeed", 7.25);
    const views = (await lookup()).view_overrides;
    check(views[a.info.id].scroll === 1.5 && views[a.info.id].touch_speed === 7.25 &&
        views[b.info.id].touch_line === false, "Simultaneous overrides preserve independent fields and levels");
    await view.setOverride(a, "scroll", undefined);
    check(a.viewOverrides.scroll === undefined && a.viewOverrides.touchSpeed === 7.25,
        "Restoring the scroll multiplier does not remove the ring touch speed");
    await view.setOverride(a, "touchSpeed", undefined);
    await other.setOverride(b, "touchLine", undefined);
    check(!(await lookup()).view_overrides, "The last reset drops the sparse table");
    await view.setOverride(a, "lineFeedback.line_size", 201);
    const half = (await lookup()).view_overrides;
    check(half[a.info.id].line_feedback.line_size === 201 && !half[b.info.id],
        "A half-percent note size stays on its own difficulty");
    await view.setOverride(a, "lineFeedback.line_size", undefined);
    check(!(await lookup()).view_overrides, "Dropping the size restores the shared preference");
    const scope = view.setOverride(a, "lineMirror", "off");
    check(a.viewOverrides.lineMirror === "off", "A quick selection after pinning must target this chart");
    const first = view.setOverride(a, "lineMirror", "horizontal");
    const last = view.setOverride(a, "lineMirror", "vertical");
    await scope;
    check(a.viewOverrides.lineMirror === "vertical", "Committing an earlier scope cannot undo a newer choice");
    await Promise.all([first, last]);
    check((await lookup()).view_overrides[a.info.id].line_mirror === "vertical", "Queued choices persist in order");
    await blockRecord("put", "QuotaExceededError", async reason => {
        const reset = view.setOverride(a, "lineMirror", undefined);
        check(!Object.hasOwn(a.viewOverrides, "lineMirror"), "Resetting exposes the global choice immediately");
        await rejects(() => reset, "A failed override reset reports the write error", reason);
        check(a.viewOverrides.lineMirror === "vertical", "A failed reset restores the saved value");
    });
    await view.setOverride(a, "lineMirror", undefined);
    check(!(await lookup()).view_overrides, "Retry after a failed scope change clears the table");
    const saved = await lookup();
    check(saved.visual_offsets_ms[a.info.id] === 18 && saved.visual_offsets_ms[b.info.id] === -22,
        "Concurrent corrections stay separate by difficulty");
    check(saved.selected === b.info.id, "Editing an offset preserves the last selected difficulty");
    const addA = view.mark(a, 8);
    const original = a.info;
    a.info = b.info;
    const addB = view.mark(a, 8);
    await Promise.all([addA, addB]);
    const marks = (await lookup()).marks;
    check([original, b.info].every(({ id }) => marks[id].some(({ position }) => position === 8)),
        "Queued bookmark keys keep both difficulties, even when the current chart changes");
    await view.mark(a, 8);
    a.info = original;
    await view.mark(a, 8);
    const session = a.chartSession;
    a.info = { ...a.info, field: "lines" };
    await view.setChartOffset(a, 23, session);
    check(a.chartOffsetMs === 23, "The same difficulty accepts a chart offset after switching views");
    a.chartSession = {};
    await rejects(() => view.setChartOffset(a, 0, session), "An obsolete panel cannot edit a reopened chart");
    await rejects(() => view.setOverride(a, "scroll", 2, session), "A stale speed editor cannot edit another visit");
    const before = await db.snapshot();
    await rejects(() => view.setChartOffset(a, 1.2), "Invalid offset rejected inside transaction");
    check((await db.snapshot()).revision === before.revision, "A rejected offset does not change the library");
    await view.setChartOffset(a, 0);
    await other.setChartOffset(b, 0);
    check(!(await lookup()).visual_offsets_ms, "Clearing both offsets restores the original representation");

    const single = official.find((entry) => entry.card.format === "pez");
    const sample = make(single.selected);
    sample.info.record = single;
    Object.assign(sample.info, { start: 0, end: 80 });
    await view.opened(sample);
    await view.setChartOffset(sample, -50);
    await view.checkpoint(sample, 42);
    check(view.resume(sample) === 42, "An unfinished listen saves the active package and difficulty");
    await view.checkpoint(sample, 80);
    check(view.resume(sample) === undefined, "Reaching the end removes progress");
    await view.checkpoint(sample, 42);
    await db.clearRecent();
    await view.checkpoint(sample, 55);
    const kept = (await db.snapshot()).entries.find((e) => e.card.id === single.card.id);
    check(!kept.resume_seconds, "A late checkpoint cannot recreate progress in a retained record");
    check(kept.visual_offsets_ms[single.selected] === -50 && !kept.last_opened,
        "Clearing history retains an offset-only record");
    await other.opened(sample);
    check(sample.chartOffsetMs === -50, "Reopening restores the offset even after clearing history");
    await other.setChartOffset(sample, 0);
    await other.setOverride(sample, "touchLine", true);
    await db.clearRecent();
    await other.opened(sample);
    check(sample.viewOverrides.touchLine, "A chart with only an override survives clearing visits");
    await other.setOverride(sample, "touchLine", undefined);
    await db.clearRecent();
    await other.checkpoint(sample, 30);
    check(!(await db.snapshot()).entries.some((e) => e.card.id === single.card.id),
        "Clearing history drops an unreferenced preview after reset");
    await view.mark(sample, 0.25);
    const edited = (await db.snapshot()).entries.find((e) => e.card.id === single.card.id);
    check(edited.last_opened === null && !edited.visual_offsets_ms && sample.chartOffsetMs === 0,
        "A stale tab cannot recreate cleared visits or offsets when adding a bookmark");
    await view.mark(sample, 0.25);
    await db.clearRecent();
}

async function blockRecord(method, reason, test, skip = 0) {
    const original = IDBObjectStore.prototype[method];
    try {
        IDBObjectStore.prototype[method] = function() {
            if (this.name === "records" && skip-- <= 0) throw new DOMException("Synthetic storage failure", reason);
            return original.apply(this, arguments);
        };
        await test(reason);
    } finally {
        IDBObjectStore.prototype[method] = original;
    }
}

async function failedSwitch(record, bookmarkTolerance) {
    const [from, to] = record.ids;
    const library = new Library();
    const player = { source: {}, invalidate() {} };
    const open = id => {
        player.info = { record, id, bookmarkTolerance };
        player.chartSession = {};
        player.timeline = { marks: [] };
        return library.opened(player);
    };
    await library.load();
    await open(from);
    await db.update(record, entry => {
        entry.marks[to] = [{ position: 0, label: "Other tab" }];
        return entry;
    });
    for (const edit of [() => library.mark(player, 1), () => library.setChartOffset(player, -22)]) {
        // Allow the old difficulty's queued edit to commit, then fail the next difficulty's visit.
        await blockRecord("get", "NotAllowedError", async reason => {
            const pending = edit();
            await rejects(() => open(to), "A difficulty change reports a failed library read", reason);
            await pending;
        }, 1);
        await rejects(() => library.mark(player, 0), "A previous save cannot enable edits on an unreadable chart");
        check(!player.timeline.marks.length && player.chartOffsetMs === undefined,
            "The old save does not publish bookmarks or offsets in the new preview");
        await open(from);
    }
    check(player.timeline.marks.includes(1) && player.chartOffsetMs === -22,
        "Both edits remain saved on the original difficulty");
    await library.mark(player, 1);
    await library.setChartOffset(player, 0);
    await open(to);
    check(library.label(to, 0) === "Other tab", "Reopening preserves the other difficulty's named bookmark");
    await library.mark(player, 0);
    await db.clearRecent();
}

async function failedMigration(library, bookmarkTolerance) {
    const record = official.find(entry => entry.card.format === "adx");
    const info = { record, id: "remaster", bookmarkTolerance };
    const player = { source: {}, info, timeline: { marks: [] }, invalidate() {} };
    const before = await db.snapshot();
    await blockRecord("put", "QuotaExceededError", reason =>
        rejects(() => library.opened(player), "A failed v1 migration reaches the player", reason));
    await rejects(() => library.mark(player, 1), "An unfinished migration cannot report a successful bookmark");
    check(!player.timeline.marks.length && JSON.stringify(await db.snapshot()) === JSON.stringify(before),
        "A failed migration preserves the v1 records without showing uncommitted changes");
}

async function failedVisit(bookmarkTolerance) {
    const record = official.find(entry => entry.card.format === "pez");
    const id = record.selected;
    const library = new Library();
    await library.load();
    const player = { source: {}, info: { record, id, bookmarkTolerance }, timeline: { marks: [] }, invalidate() {} };
    await blockRecord("put", "QuotaExceededError", async reason => {
        await rejects(() => library.opened(player), "A failed visit reaches the player", reason);
        await rejects(() => library.mark(player, 1), "A failed visit cannot hide a bookmark write failure", reason);
        check(!library.temporary && !player.timeline.marks.length, "Failed bookmarks stay off the timeline");
    });

    await db.update(record, entry => {
        entry.marks[id] = [{ position: 2, label: "Other tab" }];
        return entry;
    });
    await library.mark(player, 1);
    const { snapshot } = await library.prepareBackup();
    const row = snapshot.entries.find(entry => entry.card.id === record.card.id);
    check(row.marks[id].map(mark => mark.position).join() === "1,2" && row.marks[id][1].label === "Other tab" &&
        !row.last_opened && player.timeline.marks.join() === "1,2",
        "Retrying a bookmark after a failed visit preserves another tab's label and exports both marks");
    await db.update(record, entry => {
        entry.marks[id][1].label = "Updated";
        entry.visual_offsets_ms = { [id]: -25 };
        return entry;
    });
    await blockRecord("put", "QuotaExceededError", async reason => {
        player.timeline.marks = [];
        await rejects(() => library.opened(player), "A repeat visit can fail after reading an existing row", reason);
        check(player.timeline.marks.join() === "1,2" && library.label(id, 2) === "Updated" &&
            player.chartOffsetMs === -25,
            "The latest bookmarks and chart offset remain visible when only saving the visit fails");
    });
    await library.setChartOffset(player, 0);
    await blockRecord("get", "NotAllowedError", async reason => {
        player.timeline.marks = [];
        await rejects(() => library.opened(player), "An unreadable entry reaches the player", reason);
        await rejects(() => library.mark(player, 3), "Unverified entries cannot report a successful bookmark");
        check(!player.timeline.marks.length, "Unverified entries do not collect unsaved bookmarks");
    });
    await library.opened(player);
    check(player.timeline.marks.join() === "1,2", "Reopening recovers both saved bookmarks after a read failure");
    await library.mark(player, 1);
    await library.mark(player, 2);
    await db.clearRecent();
}

async function temporaryBackup() {
    const library = new Library();
    const empty = new Library();
    const before = await db.snapshot();
    const read = IDBObjectStore.prototype.getAll;
    try {
        IDBObjectStore.prototype.getAll = function() {
            if (this.name === "records") throw new DOMException("No access", "NotAllowedError");
            return read.apply(this, arguments);
        };
        await library.load();
        await empty.load();
    } finally {
        IDBObjectStore.prototype.getAll = read;
    }
    const record = official.find(entry => entry.card.format === "adx");
    const id = record.selected;
    const player = { source: {}, info: { id, record, bookmarkTolerance: 0.001 }, timeline: {}, invalidate() {} };
    const flow = new Transfer();
    const client = new Client();
    const index = { library: true, originals: false, settings: false };
    const save = (selected = index, incremental = false) => flow.save(selected, incremental, () => {});
    const page = el("section");
    page.id = "library";
    document.body.append(page);
    const confirm = window.confirm;
    try {
        empty.render(() => {});
        check(page.querySelector("h1").textContent === "Temporary library",
            "A failed first read labels the temporary library");
        const restored = await flow.load(empty);
        check(!empty.temporary && !restored.temporary && page.querySelector("h1").textContent === "Library" &&
            $("notice").hidden, "Regaining access with no temporary edits refreshes the current page");
        empty.rememberPosition();
        check(library.temporary, "Initial read failure starts a temporary library");
        await library.opened(player);
        await rejects(() => library.favorite(player), "A temporary library cannot promise a saved copy", "Error");
        await library.mark(player, 1.75);
        const editing = library.setChartOffset(player, 23);
        const inventory = await flow.load(library);
        await editing;
        check(library.temporary && inventory.temporary && inventory.packages === 1 && inventory.files === 0,
            "Opening Backups after access returns preserves the temporary library");
        await rejects(() => save({ ...index, settings: true }), "Session backup excludes site preferences");
        await rejects(() => save({ ...index, originals: true }), "Session backup excludes site originals");
        await rejects(() => save(index, true), "Session backup is a standalone archive");
        const file = new File([await save()], "session.zip");
        await rejects(() => flow.inspect([file]), "A temporary session cannot start a restore");
        const run = (action, data) => client.call("backup", { action, ...data });
        const info = await run("inspect", { files: [file] });
        check(info.depth === 1 && info.available.library && !info.available.settings && !info.available.originals,
            "The archive declares only the temporary library");
        await run("preview", { selected: index, local: [], retained: [] });
        const { entries } = await run("restore", { selected: index });
        const [entry] = entries;
        check(entries.length === 1 && entry.card.id === record.card.id && entry.marks[id][0].position === 1.75 &&
            entry.visual_offsets_ms[id] === 23, "A temporary export includes queued bookmarks and chart offsets");
        await library.opened(player);
        check(player.timeline.marks.join() === "1.75" && player.chartOffsetMs === 23,
            "Reopening after export retains temporary edits");
        await rejects(() => save(), "Changing a temporary library invalidates its reviewed inventory");
        library.render(() => {});
        let prompt;
        window.confirm = message => { prompt = message; return true; };
        await page.querySelector(".library-options button").onclick();
        const cleared = await library.prepareBackup();
        const [kept] = cleared.snapshot.entries;
        check(prompt.includes("this tab only") && !kept.last_opened && kept.marks[id].length === 1 &&
            kept.visual_offsets_ms[id] === 23, "A temporary clear preserves marks and offsets in this tab");
        check(JSON.stringify(await db.snapshot()) === JSON.stringify(before),
            "Exporting and clearing a temporary library never changes the stored library");
    } finally {
        window.confirm = confirm;
        empty.rememberPosition();
        library.rememberPosition();
        page.remove();
        flow.close();
        client.dispose();
    }
}

async function clearActions() {
    const base = db.freshEntry(official[0]);
    const visit = { ...base, card: { ...base.card, id: "pending-visit" }, last_opened: 1 };
    await db.restore(await db.snapshot(), [visit]);
    const before = await db.snapshot();
    const library = new Library();
    await library.load();
    const page = el("section");
    page.id = "library";
    document.body.append(page);
    const clear = () => page.querySelector(".library-options button");
    const pending = () => clear().getAttribute("aria-disabled") === "true" && clear().textContent === "Clearing…";
    const present = () => Boolean(page.querySelector('[data-key="pending-visit"]'));
    const confirm = window.confirm;
    const put = IDBObjectStore.prototype.put;
    let confirmations = 0;
    let fail = true;
    try {
        library.render(() => {});
        const show = page.querySelector("select");
        show.value = "recent";
        show.dispatchEvent(new Event("change"));
        const button = clear();
        button.focus();
        window.confirm = () => false;
        await button.onclick();
        check(present() && button.textContent === "Clear recent", "Cancelled clear leaves the list intact");

        window.confirm = () => { ++confirmations; return true; };
        IDBObjectStore.prototype.put = function(value, name) {
            if (fail && name === "revision") throw new DOMException("Test quota", "QuotaExceededError");
            return put.apply(this, arguments);
        };
        const failed = button.onclick();
        const busy = pending() && getComputedStyle(button).cursor === "progress";
        await Promise.all([failed, button.onclick()]);
        check(confirmations === 1 && busy, "A pending clear cannot prompt or queue a second clear");
        check(document.activeElement === button && !pending() && present() &&
            $("notice").textContent.includes("Test quota"), "Failed clear keeps focus and reports the error");
        check(JSON.stringify(await db.snapshot()) === JSON.stringify(before), "Failed clear keeps local history");

        fail = false;
        const saving = button.onclick();
        // Leave and return while this library's write is waiting for the database.
        library.rememberPosition();
        library.render(() => {});
        const returned = clear();
        check(returned !== button && pending(), "The reopened library still shows the pending clear");
        await Promise.all([saving, returned.onclick()]);
        check(confirmations === 2 && (await db.snapshot()).revision === before.revision + 1,
            "Only the explicit retry commits");
        check(!present() && !pending() && returned.textContent === "Clear recent" &&
            page.querySelector('[role="status"]').textContent === "0 packages",
            "The completed clear refreshes the visible library after returning");
    } finally {
        window.confirm = confirm;
        IDBObjectStore.prototype.put = put;
        library.rememberPosition();
        page.remove();
    }
}

async function historyChecks() {
    // Interleave throwaway visits with different reasons to retain a row in each schema.
    const base = db.freshEntry(official[0]);
    const id = base.selected;
    const key = i => "visit-" + String(i).padStart(4, "0");
    const last = 512;
    await new Promise((resolve, reject) => {
        const request = indexedDB.open("urg-local-player");
        request.onerror = () => reject(request.error);
        request.onsuccess = () => {
            const tx = request.result.transaction(["records", "entries", "files"], "readwrite");
            tx.oncomplete = resolve;
            tx.onabort = () => reject(tx.error);
            for (let i = 0; i <= last; ++i) {
                const card = { ...base.card, id: key(i), favorite: i === 0 };
                const row = { ...base, card, managed: i === 256, last_opened: i + 1 };
                if (i === 255) row.marks = { [id]: [{ position: 1 }] };
                if (i === last) row.visual_offsets_ms = { [id]: -23 };
                tx.objectStore("records").add(row, card.id);
                const old = { key: key(i), last: i + 1, favorite: i === 256 };
                if (i === 1) old.marks = { [id]: [0.5] };
                tx.objectStore("entries").add(old, old.key);
            }
            tx.objectStore("files").add(["original"], key(256));
            request.result.close();
        };
    });
    const before = await db.snapshot();
    const restore = before.entries.map(row => ({ ...row, last_opened: 77 }));
    restore.push({ ...base, bad: () => {} });
    await rejects(() => db.restore(before, restore, { theme: "dark" }),
        "An invalid final batch rejects the whole import", "DataCloneError");
    check(JSON.stringify(await db.snapshot()) === JSON.stringify(before),
        "A late import failure rolls back earlier batches and settings");
    const put = IDBObjectStore.prototype.put;
    const remove = IDBObjectStore.prototype.delete;
    let edits = 0;
    let fail = true;
    try {
        IDBObjectStore.prototype.put = function(value, name) {
            if (name === "revision" && fail) throw new DOMException("Synthetic full disk", "QuotaExceededError");
            if (this.name === "records" && name === key(last + 1)) return put.call(this, value, key(last + 2));
            if (this.name !== "meta") ++edits;
            return put.apply(this, arguments);
        };
        IDBObjectStore.prototype.delete = function() {
            ++edits;
            return remove.apply(this, arguments);
        };
        await rejects(db.clearRecent, "Failed revision write cancels the clear", "QuotaExceededError");
        check(JSON.stringify(await db.snapshot()) === JSON.stringify(before), "Both visit stores rolled back");
        fail = false;
        edits = 0;
        const committed = await db.clearRecent();
        const cleared = await db.snapshot();
        check(JSON.stringify(committed) === JSON.stringify(cleared), "The clear returns the committed snapshot");
        const rows = cleared.entries.filter(e => e.card.id.startsWith("visit-"));
        const old = cleared.legacy.filter(e => e.key.startsWith("visit-"));
        check(rows.length === 4 && rows.every(e => e.last_opened === null) && rows[0].card.favorite &&
            rows[1].marks[id][0].position === 1 && rows[2].managed && rows[3].visual_offsets_ms[id] === -23,
            "Clearing runs of visits preserves favorites, bookmarks, saved packages and chart offsets");
        check(old.length === 2 && old.every(e => e.last === 0) && old[0].marks[id][0] === 0.5 && old[1].favorite &&
            (await db.legacyFiles(key(256)))[0] === "original", "Old bookmarks, favorites and files survive");
        check(cleared.revision === before.revision + 1, "A bulk clear commits a single revision");
        // Each retained row splits a run and can require one update, plus one trailing run per store.
        const retained = cleared.entries.length + cleared.legacy.length;
        check(edits <= 2 * retained + 2, "Consecutive temporary records share deletion requests");
        edits = 0;
        await db.clearRecent();
        check(edits === 0, "Repeating the clear does not rewrite retained entries");

        // The put hook models a record stored under the wrong primary key.
        const invalid = { ...base, card: { ...base.card, id: key(last + 1) }, last_opened: 1 };
        await db.restore(await db.snapshot(), [invalid]);
        const damaged = await db.snapshot();
        await rejects(db.clearRecent, "A key mismatch prevents deleting unrecognized data");
        check(JSON.stringify(await db.snapshot()) === JSON.stringify(damaged), "An invalid key preserves visits");
    } finally {
        IDBObjectStore.prototype.put = put;
        IDBObjectStore.prototype.delete = remove;
    }
}

async function opfsChecks(library, client) {
    const data = new TextEncoder().encode("&title=OPFS check\n&inote_5=(120){4}1,2,E\n");
    const files = [{ name: "maidata.txt", data }];
    const { record, tolerance } = await client.call("catalog", { files });
    const file = record.package.files[0];
    const player = {
        source: { files }, info: { record, id: record.selected, bookmarkTolerance: tolerance },
        timeline: {}, invalidate() {},
    };
    const entry = async () => (await db.snapshot()).entries.find(e => e.card.id === record.card.id);
    const flow = new Transfer();
    const handle = Object.getOwnPropertyDescriptor(globalThis, "FileSystemFileHandle");
    const staged = new Set();
    let reason;
    class TestHandle {
        async createWritable() { throw new DOMException("Test writer", reason); }
    }
    const folder = {
        async getDirectoryHandle() { return this; },
        async getFileHandle(name) { staged.add(name); return new TestHandle(); },
        async removeEntry(name) { if (!staged.delete(name)) throw Error("Unexpected stage removal"); },
    };
    const storage = { async getDirectory() { return folder; } };
    try {
        // Keep real IndexedDB transactions and the ZIP worker, but simulate a browser with partial OPFS support.
        Object.defineProperty(navigator, "storage", { configurable: true, value: storage });
        Object.defineProperty(globalThis, "FileSystemFileHandle", { configurable: true, value: TestHandle });
        await library.opened(player);
        check(!await db.object(file.hash) && !staged.size, "Previewing the chart does not retain an original");
        for (reason of ["NotAllowedError", "SecurityError", "QuotaExceededError", "AbortError"]) {
            await rejects(() => library.favorite(player), reason + " prevents a favorite", reason);
            const row = await entry();
            check(!row.managed && !row.card.favorite && $("favorite").getAttribute("aria-pressed") === "false" &&
                !await db.object(file.hash) && !staged.size, reason + " leaves no saved copy, stage or star");
        }
        reason = "NotSupportedError";
        await library.favorite(player);
        const saved = await entry();
        check(saved.managed && saved.card.favorite && $("favorite").getAttribute("aria-pressed") === "true" &&
            !staged.size && (await reopen(saved))[0].data.join() === data.join(),
            "An unsupported writer discards the empty stage and keeps a reopenable favorite in IndexedDB");

        const selected = { library: true, originals: true, settings: false };
        const start = await client.call("backup", { action: "save", selected, entries: [saved] });
        const { blob } = await client.call("backup", { action: "append", bytes: await original(start.next) });
        const archive = new File([blob], "opfs.zip");
        const broken = { buffer: new ArrayBuffer(file.bytes), token: "damaged-opfs" };
        check(await db.publish(file.hash, broken, await db.object(file.hash)), "Damage the fallback copy");
        await flow.load(library);
        await flow.inspect([archive]);
        await flow.preview(selected);
        reason = "QuotaExceededError";
        const before = await db.snapshot();
        await rejects(() => flow.restore(selected, () => {}), "A full store blocks repair", reason);
        check(!staged.size && (await db.object(file.hash)).token === broken.token &&
            (await db.snapshot()).revision === before.revision, "Failed repair publishes no new object or index");
        storage.getDirectory = async () => { throw new DOMException("Test root", "NotSupportedError"); };
        await flow.inspect([archive]);
        await flow.preview(selected);
        await flow.restore(selected, () => {});
        check((await reopen(await entry()))[0].data.join() === data.join(),
            "An unsupported OPFS root allows a verified backup to repair the IndexedDB copy");

        const other = new Uint8Array([3, 1, 4, 1, 5]);
        const indexed = { bytes: other.length, hash: await digest(other) };
        const inaccessible = { name: "a".repeat(32) };
        check(await db.publish(indexed.hash, inaccessible), "Simulate a copy indexed in inaccessible OPFS");
        await rejects(() => retain(indexed, other), "An unreadable existing copy is not damage", "NotSupportedError");
        check((await db.object(indexed.hash)).name === inaccessible.name, "The original OPFS mapping was not replaced");
    } finally {
        delete navigator.storage;
        if (handle) Object.defineProperty(globalThis, "FileSystemFileHandle", handle);
        else delete globalThis.FileSystemFileHandle;
        flow.close();
    }
}

async function blobChecks() {
    const data = new Uint8Array([0, 8, 1, 7, 0]).subarray(1, 4);
    const file = { bytes: data.length, hash: await digest(data) };
    const blob = new Blob([data]);
    const put = IDBObjectStore.prototype.put;
    let reason;
    let attempts = 0;
    // Simulate an engine that can store binary data but rejects Blobs. Use real transactions.
    IDBObjectStore.prototype.put = function (value, key) {
        if (this.name === "objects" && key === file.hash) {
            ++attempts;
            if (value.blob instanceof Blob) throw new DOMException("Test write failure", reason);
        }
        return put.apply(this, arguments);
    };
    try {
        for (reason of ["QuotaExceededError", "NotAllowedError"]) {
            attempts = 0;
            await rejects(() => db.publish(file.hash, { blob, token: "blocked" }), reason + " is reported", reason);
            check(attempts === 1 && !await db.object(file.hash), reason + " does not retry the write");
        }
        reason = "DataCloneError";
        attempts = 0;
        check(await db.publish(file.hash, { blob, token: "first" }), "Blob rejection allows a binary copy");
        const stored = await db.object(file.hash);
        check(attempts === 2 && stored.token === "first" && (await original(file)).length === 3,
            "Binary copy retains the token and exact byte range");
        reason = "UnknownError";
        const late = new Blob([data]);
        late.arrayBuffer = async () => {
            const buffer = await blob.arrayBuffer();
            await db.publish(file.hash, { buffer, token: "other" }, stored);
            return buffer;
        };
        const saved = await db.publish(file.hash, { blob: late, token: "late" }, stored);
        check(!saved && (await db.object(file.hash)).token === "other", "A delayed retry respects concurrent writes");
    } finally {
        IDBObjectStore.prototype.put = put;
    }
}

async function skinBlobChecks() {
    const initial = await db.skinState();
    const book = initial?.book ?? {};
    let revision = initial?.revision ?? 0;
    const put = IDBObjectStore.prototype.put;
    let reason = "QuotaExceededError";
    let attempts = 0;
    const first = new Blob([new Uint8Array([9, 2, 7, 8]).subarray(1, 3)]);
    const add = { id: "test-one", file: first };
    const contents = async id => Array.from(new Uint8Array(await (await db.skinFile(id)).arrayBuffer())).join();
    IDBObjectStore.prototype.put = function (value, key) {
        if (this.name === "meta" && key.startsWith("skin:test-")) {
            ++attempts;
            if (value instanceof Blob) throw new DOMException("Cannot store Blob", reason);
        }
        return put.apply(this, arguments);
    };
    try {
        await rejects(() => db.saveSkins(revision, book, add), "Storage quota is reported", reason);
        check(attempts === 1 && !await db.skinFile(add.id), "Quota failures do not retry or publish a skin");
        reason = "UnknownError";
        revision = await db.saveSkins(revision, book, add);
        check(attempts === 3 && await contents(add.id) === "2,7", "Binary fallback preserves one skin installation");
        const other = new Blob([new Uint8Array([5])]);
        const files = [[add.id, other], ["test-two", first]];
        const expected = { ...await db.snapshot(), skins: await db.skinState() };
        const prefs = expected.prefs?.data ?? {};
        reason = "DataCloneError";
        const copy = other.arrayBuffer.bind(other);
        other.arrayBuffer = async () => {
            revision = await db.saveSkins(revision, book);
            return copy();
        };
        await rejects(() => db.restore(expected, null, prefs, { files }),
            "Delayed skin restore rechecks the revision after copying");
        check(!await db.skinFile("test-two") && await contents(add.id) === "2,7" &&
            (await db.settings())?.revision === expected.prefs?.revision,
            "A skin conflict prevents partial media or settings writes");
        delete other.arrayBuffer;
        await db.restore({ skins: await db.skinState() }, null, null, { files });
        check(await contents(add.id) === "5" && await contents("test-two") === "2,7",
            "All restored skin archives survive one retry");
        const state = await db.skinState();
        check(state.revision === revision + 1, "Restored archives share one new version");
        revision = await db.saveSkins(state.revision, book, null, add.id);
        await db.saveSkins(revision, book, null, "test-two");
    } finally {
        IDBObjectStore.prototype.put = put;
    }
}

async function damagedChecks() {
    const data = new Uint8Array([4, 5, 6]);
    const file = { bytes: data.length, hash: await digest(data) };
    const corrupt = { blob: new Blob([new Uint8Array([1, 1, 1])]) };
    await db.publish(file.hash, corrupt);
    await rejects(() => original(file), "Corrupt blob refused");
    await rejects(() => retain(file, new Uint8Array([9])), "Invalid repair refused");
    check(!(await available([file])).length, "Damaged original does not block backup inspection");
    await Promise.all([retain(file, data), retain(file, data)]);
    check((await original(file))[1] === 5, "Verified original repairs a damaged copy even with concurrent writers");
    check(!await db.publish(file.hash, corrupt, corrupt), "Stale repair cannot replace the verified copy");
}

async function diagnosticChecks() {
    const name = "urg-storage-test-" + crypto.randomUUID();
    const start = Date.now();
    let now = start;
    const first = new Journal(() => openJournal(name), () => now);
    const other = new Journal(() => openJournal(name), () => now);
    const options = { ...journal.options, recordBytes: 300000 };
    const defaults = options.defaults;
    first.record("started");
    first.configure(options);
    other.configure(options);
    await first.read();
    check(!first.temporary && !other.temporary, "Dedicated log store available");
    first.record("play");
    first.record("mediaSkipped");
    other.record("loaded");
    other.record("arbitrary text");
    await Promise.all([first.read(), other.read()]);
    const entries = (await first.read()).records;
    check(entries.length === 3 && entries.every((r) => r.at === now),
        "Two writers share one millisecond without storing unknown or debug events");
    const off = { ...defaults, level: null };
    await first.save(off);
    other.record("actionFailed");
    const disabled = await other.read();
    check(disabled.records.length === 3 && disabled.policy.level === null, "Other tabs honor disabled logging");
    const stale = await other.save({ ...defaults, days: 1 }, defaults);
    check(stale.conflict && stale.policy.level === null, "Stale settings cannot silently turn logs back on");
    await first.save({ ...defaults, capacity: 1, days: 1 }, off);
    now++;
    other.record("loaded");
    other.record("restored");
    const latest = await other.read();
    check(latest.records.length === 3 && latest.records[2].event === "restored", "Capacity prunes oldest events");
    now = start + options.dayMs;
    check((await first.read()).records.length === 3, "Age cutoff includes its boundary");
    now++;
    check((await first.read()).records.length === 2, "Retention removes records beyond the limit");
    await first.clear();
    check(!(await other.read()).records.length, "Clearing a test log is visible across connections");

    const filename = new URL("./player.mjs?secret=private", location.href).href;
    const event = { filename, lineno: 50, colno: 3, message: "private" };
    await first.save({ ...defaults, level: null, crashDays: 1 });
    first.fault("script", event);
    other.fault("worker", { trap: true });
    first.fault("script", { ...event, lineno: 51 });
    await Promise.all([first.read(), other.read()]);
    const state = await first.read();
    check(state.crashCount === 3 && !state.records.length, "Simultaneous crash reports survive disabled logs");
    const page = await other.history();
    check(page.crashes.length === 3 && page.crashes.every((r) => r.at === now && !r.text.includes("private")),
        "Reports contain no original exception or URL");
    let alerts = 0;
    for (let i = 0; i < 2; i++) {
        const next = new Journal(() => openJournal(name), () => now);
        next.onNotice = () => alerts++;
        next.configure({ ...options, crashPage: 2 });
        const recent = await next.history();
        const older = await next.history(2);
        check(recent.crashes.length === 2 && older.crashes.length === 1 &&
            new Set([...recent.crashes, ...older.crashes].map((r) => r.text)).size === 3,
        "Crash pages preserve every tied timestamp");
    }
    check(alerts === 1, "Only one subsequent session acknowledges a failure");
    now += options.dayMs;
    check((await first.clear()).crashCount === 3, "Clearing logs preserves crashes at the exact age cutoff");
    now++;
    check(!(await other.history()).crashCount, "Expired reports disappear in other tabs");
    await first.save(defaults);
    other.record("loaded");
    other.fault("script", event);
    await other.read();
    const retained = await first.clearCrashes();
    check(retained.crashCount === 0 && retained.records[0].event === "loaded",
        "Clearing crash history preserves the current run log");
    // Leave one synthetic report for the viewer check on this fresh, isolated test origin.
    journal.renderer = "WebGL 2";
    journal.fault("script", event);
    check((await journal.read()).crashCount === 1, "The demo library has a synthetic report for preview");
}

async function failedRefresh(library, player) {
    const flow = new Transfer();
    const original = IDBObjectStore.prototype.getAll;
    try {
        IDBObjectStore.prototype.getAll = function() {
            if (this.name === "records") throw new DOMException("Synthetic read failure", "UnknownError");
            return original.apply(this, arguments);
        };
        await rejects(() => flow.load(library), "A failed backup read is reported", "UnknownError");
        check(!library.temporary, "A failed backup read does not switch future writes to memory");
        await rejects(() => flow.load(library, player), "Post-restore read errors reach the dialog", "UnknownError");
        check(!library.temporary, "Refresh failure keeps the previous library available");
    } finally {
        IDBObjectStore.prototype.getAll = original;
        flow.close();
    }
    const at = 1.75;
    await library.mark(player, at);
    const row = (await db.snapshot()).entries.find(e => e.card.id === player.source.key);
    check(row.marks[player.info.id].some(mark => mark.position === at) && player.timeline.marks.includes(at),
        "The next bookmark reaches both the screen and the database");
    await library.mark(player, at, { remove: true });
}

async function rapidChanges(library, player) {
    const { id, bookmarkTolerance: tolerance } = player.info;
    const lookup = async () => (await db.snapshot()).entries.find((row) => row.card.id === player.source.key);
    const mark = (at, options) => library.mark(player, at, options);
    const pair = await Promise.all([mark(3), mark(3 + tolerance / 2)]);
    check(pair[0] && !pair[1] && !player.timeline.marks.includes(3),
        "Repeated bookmark keys toggle the same position in order, including nearby positions");
    const moves = await Promise.all([mark(3), mark(4), mark(3), mark(4)]);
    check(moves.join() === "true,true,false,false" && (await lookup()).marks[id].length === 2,
        "Interleaved keys see the earlier changes for each position");
    await mark(3);
    const removals = await Promise.all([mark(3, { remove: true }), mark(3, { remove: true })]);
    await mark(3, { remove: true });
    check(!removals.some(Boolean) && !player.timeline.marks.includes(3),
        "Repeated explicit removals never add the bookmark back");

    // A same-position addition from another tab must not turn this tab's add into a deletion.
    await db.update(await lookup(), (row) => {
        row.marks[id].push({ position: 4, label: "Other tab" });
        return row;
    });
    const [, added] = await Promise.all([library.setChartOffset(player, 0), mark(4)]);
    check(added && library.label(id, 4) === "Other tab",
        "An unrelated write cannot turn an earlier request to add into deletion of another tab's label");
    await mark(4);
    await Promise.all([library.favorite(player), library.favorite(player)]);
    const updated = await lookup();
    check(!updated.card.favorite && updated.managed && $("favorite").getAttribute("aria-pressed") === "false",
        "Two rapid favorite presses keep the saved copy and return to the original state");
    const files = player.source.files;
    player.source.files = [];
    const rejected = rejects(() => library.favorite(player), "A favorite with missing originals fails");
    player.source.files = files;
    await Promise.all([rejected, library.favorite(player)]);
    check((await lookup()).card.favorite, "A failed favorite does not reverse the queued retry");
    await library.favorite(player);

    const old = 5;
    const replacement = old + tolerance / 2;
    const replaceElsewhere = async () => db.update(await lookup(), (row) => {
        row.marks[id] = row.marks[id].filter((item) => item.position !== old);
        row.marks[id].push({ position: replacement, label: "Moved" });
        return row;
    });
    for (const explicit of [false, true]) {
        await mark(old);
        await replaceElsewhere();
        const [, removed] = await Promise.all([library.setChartOffset(player, 0), mark(old, { remove: explicit })]);
        check(!removed && library.label(id, replacement) === "Moved" && !player.timeline.marks.includes(old),
            "Deleting a visible mark leaves another tab's replacement intact, including after a queued offset");
        await mark(replacement, { remove: true });
    }

    const temporary = { source: {}, info: player.info, timeline: { marks: [5] } };
    await library.mark(temporary, 1, { remove: true });
    check(temporary.timeline.marks.join() === "5", "Removing an absent temporary bookmark leaves other marks intact");
    const step = 1 / 2048;
    temporary.timeline.marks = [1, 1 + 3 * step];
    await library.mark(temporary, 1 + 2 * step);
    check(temporary.timeline.marks.join() === "1", "The closer of two temporary marks is removed");
    await library.mark(temporary, 1 + step, { remove: true });
    check(temporary.timeline.marks.join() === "1", "A stale list item cannot remove a nearby temporary mark");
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
    const previous = { ...prefs, effects: false };
    delete previous.screenEffects;
    await db.restore(await db.snapshot(), null, previous);
    const migratedEffects = await loadPreferences();
    check(!migratedEffects.effects && !migratedEffects.screenEffects, "Legacy effect opt-out on both switches");
    await db.saveSettings(prefs, { music: 21, "ringFeedback.hit_duration": 80 });
    check(!(await db.settings()).data.screenEffects, "An unrelated write respects the old effect opt-out");
    prefs.screenEffects = false;
    prefs["ringFeedback.grade_size"] = 125;
    for (let i = 0; i <= 100; ++i) {
        prefs.hits = i;
        save(prefs);
    }
    await flushSettings();
    const concurrent = (await db.settings()).data;
    check(concurrent.music === 21 && concurrent.hits === 100, "Slider changes preserve other tabs' settings");
    check(concurrent.effects && !concurrent.screenEffects, "Restoring hits leaves screen effects off");
    check(concurrent["ringFeedback.grade_size"] === 125 && concurrent["ringFeedback.hit_duration"] === 80,
        "Simultaneous edits of different feedback sliders survive in one playfield");
    const library = new Library();
    await library.load();
    await failedMigration(library, tolerance);
    const migrated = await library.prepareBackup();
    check(!migrated.failed && migrated.snapshot.entries.length === 2 && migrated.snapshot.legacy.length === 1 &&
        migrated.snapshot.revision === (await db.snapshot()).revision,
        "The first backup snapshot includes the committed v1 migrations");
    await retrySettings(prefs, library);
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
    check(object.name || object.blob || object.buffer, object.name ? "OPFS originals verified" :
        object.blob ? "IndexedDB originals verified" : "IndexedDB buffers verified");
    const player = {
        source: { files }, info: { record, id, bookmarkTolerance: tolerance },
        timeline: {}, invalidate() {},
    };
    await library.opened(player);
    await library.favorite(player);
    await rapidChanges(library, player);
    await failedRefresh(library, player);
    await library.mark(player, 0.25);
    await db.update(saved, (entry) => {
        entry.marks[id].push({ position: 2, label: "Outro" });
        return entry;
    });
    await library.setChartOffset(player, -17);
    await library.mark(player, 0.5);
    const updated = (await db.snapshot()).entries.find((entry) => entry.card.id === saved.card.id);
    check(updated.managed && !updated.card.favorite, "Unstar preserves retained originals");
    check(updated.marks[id].length === 3 && updated.marks[id][2].label === "Outro", "Concurrent mark preserved");
    await rejects(() => db.restore(data, data.entries, null), "Stale restore refused before publishing");
    const op = (action, params) => client.call("backup", { ...params, action });
    const selected = { settings: true, library: true, originals: true };
    let result = await op("save", { selected, entries: [updated], preferences: portablePreferences(prefs) });
    while (result.next) result = await op("append", { bytes: await original(result.next) });
    const file = new File([result.blob], "test.zip");
    const info = await op("inspect", { files: [file] });
    check(info.depth === 1 && info.candidates.length === 3, "ZIP reads through the browser worker");
    const summary = await op("preview", { local: [], retained: [], selected });
    check(summary.added === 1 && summary.missing === 0, "Preview verifies complete original set");
    check(summary.offsets === 1, "Preview counts new chart corrections");
    const restored = await op("restore", { selected });
    check(restored.entries[0].visual_offsets_ms[id] === -17, "Chart correction round-trips in the ZIP index");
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
    await backupReads(library, saved);
    await backupChecks(library, saved, id, player);
    await reconnectMedia(library, saved, client, files[0]);
    await opfsChecks(library, client);
    client.dispose();
    await offsetChecks(adx, tolerance);
    await failedVisit(tolerance);
    await failedSwitch(adx, tolerance);
    await blobChecks();
    await skinBlobChecks();
    await damagedChecks();
    await diagnosticChecks();
    await temporaryBackup();
    await clearActions();
    await historyChecks();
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
