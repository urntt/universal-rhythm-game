// Keep original bytes after explicit collection. Temporary previews retain only the verified inventory.
import { logEvent } from "./journal.mjs";
import { $, act, button, choice, el, keyboardTrigger, notice, t, updateText } from "./ui.mjs";
import { official } from "./official.mjs";
import { SongGrid } from "./song-grid.mjs";
import { Client, localChart, trackPicker } from "./client.mjs";
import {
    SongIndex, bookmarks, changeMark, changeOffset, chartOffset, checkpoint, legacyIdentity, nearestMark, recordView,
    changeOverride, chartOverrides, resumePosition, visit,
} from "./catalog.mjs";
import { digest, reopen, retainFiles, verify } from "./originals.mjs";
import * as db from "./database.mjs";

const samples = new Map(official.map((entry) => [entry.card.id, entry]));
const examples = official.map((entry) => recordView(entry, true));

export async function example(format, signal) {
    const item = examples.find((entry) => entry.format === format);
    if (!item) throw Error("Unknown sample");
    let data;
    try {
        const response = await fetch("./samples/" + item.name, { signal });
        if (!response.ok) throw Error("HTTP " + response.status);
        data = new Uint8Array(await response.arrayBuffer());
    } catch (cause) {
        if (signal?.aborted) throw cause;
        throw Error(t(
            "样例暂不可用。请联网重试，或在“设置 → 离线使用”中下载两套样例。",
            "Sample unavailable. Reconnect and try again, or download both samples in Settings → Offline use.",
        ), { cause });
    }
    await verify(samples.get(item.key).package.files[0], data);
    return { ...item, files: [{ name: item.name, data }] };
}

function mismatch() {
    return Error(t("文件名或内容与原件不符，请重新选择", "Choose the matching original files and names."));
}

function oldSample(item) {
    return item.sample && examples.find((sample) => item.key === "sample-" + sample.format);
}

async function checkLegacy(item, files) {
    const sample = oldSample(item);
    if (sample) {
        if (files.length !== 1 || files[0].name !== sample.name) throw mismatch();
        await verify(samples.get(sample.key).package.files[0], files[0].data);
        return;
    }
    const pairs = [];
    for (const file of files) pairs.push([file.name, await digest(file.data)]);
    if (await digest(new TextEncoder().encode(JSON.stringify(pairs))) !== item.key) throw mismatch();
}

function listItem(entry) {
    const sample = samples.has(entry.card.id);
    if (entry.last_opened || sample || db.keepEntry(entry)) return recordView(entry, sample);
}

function activeMarks(entry, id) {
    return bookmarks(entry, id).map((mark) => mark.position);
}

export class Library {
    #records = new Map();
    #legacy = new Map();
    #active;
    #visitTime;
    #index;
    #query = "";
    #filter = "all";
    #order = "recent";
    #scroll = 0;
    #position;
    #grid;
    #returnFocus;
    #save = Promise.resolve();
    #pendingEdits = new Map();
    #pendingOverrides = new Set();
    #clearing = false;
    #refreshView;
    #available = true;
    #sessionRevision = 0;
    #dismissUnavailable;

    #replace({ entries, legacy }) {
        const records = new Map();
        const prior = new Map();
        for (const entry of entries) records.set(entry.card.id, entry);
        for (const entry of legacy) prior.set(entry.key, entry);
        this.#records = records;
        this.#legacy = prior;
        this.#index = undefined;
    }

    async #reload() {
        const snapshot = await db.snapshot();
        this.#replace(snapshot);
        if (this.temporary) {
            this.#available = true;
            this.#dismissUnavailable?.();
            this.#dismissUnavailable = undefined;
            this.#refreshView?.(true);
        }
        logEvent("libraryReady");
        return snapshot;
    }

    async load() {
        // Only startup can fall back to memory. A read failure in
        // Backups must reach that dialog and leave subsequent writes alone.
        try {
            await this.#reload();
        } catch (error) {
            this.#available = false;
            logEvent("libraryUnavailable");
            const message = t("无法读取曲库。本页记录仅临时保留，关闭前可在离线备份中导出。",
                "Library unavailable. Edits last only in this tab. Export in Offline backups before closing.");
            this.#dismissUnavailable = notice(message + " " + error.message, 7200);
        }
    }

    #queue(task) {
        const call = this.#save.then(task);
        // Fail the originating action, but a failed save must not block all future actions.
        this.#save = call.catch(() => logEvent("storageFailed"));
        return call;
    }

    async #prior(record, source) {
        if (source.legacyKey) {
            const old = this.#legacy.get(source.legacyKey);
            if (!old) return;
            if (oldSample(old)?.key === record.card.id) return old;
            if (await legacyIdentity(record, source.names) !== old.key && record.card.id !== old.key) throw mismatch();
            return old;
        }
        const sample = samples.get(record.card.id);
        if (sample) {
            const old = this.#legacy.get("sample-" + sample.card.format);
            if (old) return old;
        }
        if (this.#legacy.has(record.card.id)) return this.#legacy.get(record.card.id);
        if (this.#legacy.size && source.names) return this.#legacy.get(await legacyIdentity(record, source.names));
    }

    async preferred(record, source) {
        if (!record) return;
        const id = this.#records.get(record.card.id)?.selected ?? (await this.#prior(record, source))?.id;
        if (record.ids.includes(id)) return id;
    }

    #sync(player, entry, session = player.chartSession) {
        // An older edit can commit while another difficulty of the same package is opening.
        // Only that new visit may make its preview editable, even if reading the record fails.
        if (!entry || session !== player.chartSession || entry.card.id !== player.source?.key) return;
        this.#active = entry;
        const id = player.info.id;
        player.timeline.marks = activeMarks(entry, id);
        player.chartOffsetMs = chartOffset(entry, id);
        this.#showOverrides(player, entry);
        $("favorite").setAttribute("aria-pressed", String(entry.card.favorite));
        player.invalidate();
    }

    // The transaction reads the current record and v1 row after writing any required original files.
    async #visit(record, source, tolerance, preview) {
        const opening = Boolean(preview);
        const legacy = await this.#prior(record, source);
        const seed = structuredClone(record);
        if (samples.has(seed.card.id)) seed.card.source = "official";
        if (!opening) {
            seed.last_opened = null;
            seed.card.added_at = legacy?.last || 0;
            if (seed.ids.includes(legacy?.id)) seed.selected = legacy.id;
        }
        if (legacy?.favorite) await retainFiles(seed, source.files);
        const apply = (current, old, fresh) => {
            if (fresh) current.card.added_at = opening ? record.last_opened : old?.last ?? 0;
            const next = visit(current, record, old, tolerance, opening);
            if (old?.favorite) next.managed = true;
            // Bookmarks and offsets read from a verified row are usable even if saving the visit fails.
            // A v1 merge must commit before we can edit the replacement record.
            if (!old) preview?.(next);
            return next;
        };
        const entry = this.#available ? await db.update(seed, apply, legacy?.key) :
            apply(this.#records.get(seed.card.id) ?? seed);
        if (legacy) {
            this.#legacy.delete(legacy.key);
            this.#index = undefined;
        }
        this.#remember(entry);
        logEvent("libraryUpdated");
        return entry;
    }

    async opened(player) {
        const { source, info } = player;
        this.#active = null;
        this.#visitTime = undefined;
        player.chartOffsetMs = undefined;
        player.viewOverrides = undefined;
        $("favorite").setAttribute("aria-pressed", "false");
        source.record = info.record ?? source.record;
        if (!source.record) {
            notice(t("无法建立曲库索引，继续临时预览", "Could not index this selection. Continuing as a preview."));
            return;
        }
        const record = { ...source.record, selected: info.id, last_opened: Date.now() };
        source.key = record.card.id;
        let entry;
        const preview = row => { entry = row; };
        try {
            entry = await this.#queue(() => this.#visit(record, source, info.bookmarkTolerance, preview));
            if (player.info === info) this.#visitTime = entry.last_opened;
        } finally {
            if (entry && player.info === info) this.#sync(player, entry);
        }
    }

    resume(player) {
        if (this.#active?.card.id !== player.source?.key || !player.info) return;
        return resumePosition(this.#active, player.info.id, player.info.start, player.info.end);
    }

    async checkpoint(player, at) {
        const entry = this.#active;
        const visit = this.#visitTime;
        if (!entry || visit == null || entry.card.id !== player.source?.key) return;
        const { id, start, end } = player.info;
        const session = player.chartSession;
        const position = start < at && at < end ? at : undefined;
        const update = current => checkpoint(current, id, visit, position);
        await this.#queue(async () => {
            const current = this.#records.get(entry.card.id);
            const saved = this.#available ? await db.update(entry, update) : current && update(current);
            if (saved) this.#remember(saved);
            if (player.chartSession !== session) return;
            if (saved) this.#sync(player, saved, session);
            else {
                this.#visitTime = undefined;
                delete entry.resume_seconds;
            }
            player.controls?.();
        });
    }

    #editable(player, session = player.chartSession) {
        const entry = this.#active;
        if (!entry || session !== player.chartSession || entry.card.id !== player.source?.key) {
            throw Error(t("请重新打开谱面", "Please reopen the chart."));
        }
        return entry;
    }

    // Decide a toggle from what this tab showed at input plus its own earlier successful edits.
    // An unrelated write can pick up another tab's bookmarks before our turn in the queue.
    #edit(player, entry, decide) {
        const session = player.chartSession;
        // Inputs from the same visible record share one copy. Each commit updates it once.
        let batch = this.#pendingEdits.get(entry);
        if (!batch) {
            const view = { card: { ...entry.card }, ids: entry.ids, marks: { ...entry.marks } };
            batch = { view, waiting: 0 };
            this.#pendingEdits.set(entry, batch);
        }
        batch.waiting++;
        return this.#queue(async () => {
            if (--batch.waiting === 0) this.#pendingEdits.delete(entry);
            const { enabled, update } = await decide(batch.view);
            const result = this.#available ? await db.update(entry, update) :
                update(this.#records.get(entry.card.id) ?? entry);
            for (const { view } of this.#pendingEdits.values()) {
                if (view.card.id === entry.card.id) update(view);
            }
            this.#remember(result);
            this.#sync(player, result, session);
            return enabled;
        });
    }

    async favorite(player) {
        if (!this.#available) throw Error(t("本地存储不可用", "Local storage unavailable"));
        const entry = this.#editable(player);
        const files = player.source.files;
        const next = await this.#edit(player, entry, async (view) => {
            const keep = !view.card.favorite;
            if (keep) await retainFiles(entry, files);
            const update = (current) => {
                current.card.favorite = keep;
                current.managed ||= keep;
                return current;
            };
            return { enabled: keep, update };
        });
        if (player.source?.key !== entry.card.id) return;
        notice(next ? t("已在本机收藏", "Added to favorites") :
            t("已取消收藏，保留已保存的副本", "Removed from favorites. Saved copies kept."));
    }

    async mark(player, at, { remove = false } = {}) {
        const { id, bookmarkTolerance } = player.info;
        if (!player.source?.record) {
            const { marks } = player.timeline;
            const index = nearestMark(marks, at, remove ? 0 : bookmarkTolerance);
            const add = !remove && index < 0;
            if (add) marks.push(at);
            else if (index >= 0) marks.splice(index, 1);
            marks.sort((a, b) => a - b);
            return add;
        }
        const entry = this.#editable(player);
        return this.#edit(player, entry, (view) => {
            // Resolve the target in this tab. A later transaction can find a different mark
            // within the same tolerance, even after the selected one has already been removed.
            const marks = bookmarks(view, id);
            const target = remove ? at : marks[nearestMark(marks, at, bookmarkTolerance)]?.position;
            const add = target === undefined;
            const update = (current) => changeMark(current, id, target ?? at, add, add ? bookmarkTolerance : 0);
            return { enabled: add, update };
        });
    }

    get temporary() {
        return !this.#available;
    }

    get sessionRevision() {
        return this.temporary ? this.#sessionRevision : undefined;
    }

    // The next input targets the scope the user just chose, even before IndexedDB commits.
    // Reapply only this visit's uncommitted changes over each fresh record, including checkpoints.
    #showOverrides(player, entry) {
        const id = player.info.id;
        const values = chartOverrides(entry, id);
        for (const edit of this.#pendingOverrides) {
            if (edit.session !== player.chartSession || edit.chart !== entry.card.id || edit.id !== id) continue;
            if (edit.value === undefined) delete values[edit.key];
            else values[edit.key] = edit.value;
        }
        player.viewOverrides = values;
    }

    async setOverride(player, key, value, session = player.chartSession) {
        const entry = this.#editable(player, session);
        const id = player.info.id;
        const update = current => changeOverride(current, id, key, value);
        // Validate against a shallow copy. changeOverride copies the edited row before writing to it.
        update({ ...entry });
        const edit = { session, chart: entry.card.id, id, key, value };
        this.#pendingOverrides.add(edit);
        this.#showOverrides(player, entry);
        await this.#queue(async () => {
            let result;
            try {
                result = this.#available ? await db.update(entry, update) :
                    update(this.#records.get(entry.card.id) ?? entry);
                this.#remember(result);
            } finally {
                this.#pendingOverrides.delete(edit);
                // When a transaction fails, keep later choices over the last successful save.
                this.#sync(player, result ?? this.#active, session);
            }
        });
    }

    async setChartOffset(player, value, session = player.chartSession) {
        const entry = this.#editable(player, session);
        const { info } = player;
        await this.#queue(async () => {
            const update = (current) => changeOffset(current, info.id, value);
            const result = this.#available ? await db.update(entry, update) : update(entry);
            this.#remember(result);
            this.#sync(player, result, session);
        });
    }

    label(id, at) {
        return bookmarks(this.#active, id).find((mark) => mark.position === at)?.label;
    }

    async #clear() {
        const temporary = this.temporary;
        await this.#queue(async () => {
            if (temporary !== this.temporary) throw Error(t("曲库已变动，请重试", "Library changed. Try again."));
            if (this.#available) {
                this.#replace(await db.clearRecent());
                logEvent("libraryUpdated");
            } else {
                ++this.#sessionRevision;
                this.#index = undefined;
                for (const [id, entry] of this.#records) {
                    entry.last_opened = null;
                    delete entry.resume_seconds;
                    if (!db.keepEntry(entry)) {
                        this.#records.delete(id);
                    }
                }
            }
            this.#visitTime = undefined;
            if (this.#active) {
                this.#active.last_opened = null;
                delete this.#active.resume_seconds;
            }
        });
    }

    #files(item, open) {
        const legacy = this.#legacy.get(item.key);
        const entry = this.#records.get(item.key);
        if (legacy?.favorite) {
            return open(async () => {
                const files = await db.legacyFiles(item.key);
                if (!files) throw mismatch();
                await checkLegacy(legacy, files);
                return { files, legacyKey: legacy.key, names: files.map((f) => f.name), name: item.name };
            });
        }
        if (entry?.managed) {
            return open(async () => ({
                files: await reopen(entry), name: item.name, format: item.format,
                level: entry.package.selector ?? undefined,
            }));
        }
        if (item.sample) return open((signal) => example(item.format, signal));
        const current = trackPicker();
        const picker = el("input");
        picker.type = "file";
        picker.multiple = true;
        picker.onchange = act(() => {
            if (!current() || !picker.files.length) return;
            return open(async () => {
                const source = await localChart(picker.files);
                const { files, names } = source;
                if (entry) {
                    if (files.length !== entry.package.files.length) throw mismatch();
                    for (const [i, file] of files.entries()) {
                        if (file.name !== entry.package.files[i].name) throw mismatch();
                        await verify(entry.package.files[i], file.data, mismatch);
                    }
                } else if (legacy) {
                    const sorted = new Map(files.map((f) => [f.name, f]));
                    await checkLegacy(legacy, names.map((name) => sorted.get(name)));
                }
                return {
                    ...source, legacyKey: legacy?.key, format: item.format,
                    level: entry?.package.selector ?? undefined,
                };
            });
        });
        notice(t("请选择原谱面及配套文件", "Choose the original chart and matching media files."));
        picker.click();
    }

    async prepareBackup(player, flushSettings) {
        let snapshot = await this.#queue(async () => {
            // Access may have returned since startup. Never replace edits made in
            // this tab with the unrelated library now available in IndexedDB.
            if (this.temporary && this.#records.size) {
                const entries = structuredClone([...this.#records.values()]);
                return { temporary: true, revision: this.#sessionRevision, entries, legacy: [] };
            }
            await flushSettings?.();
            // A second tab may have migrated v1 rows or cleared recent visits.
            return this.#reload();
        });
        // V1 temporary records have no inventory. They need the exact files from the user.
        const pending = snapshot.legacy.filter(old => old.favorite || oldSample(old));
        let failed = 0;
        if (pending.length) {
            failed = await this.#migrate(pending);
            // Migration can change both tables and the revision while files are being checked.
            snapshot = await this.#queue(() => this.#reload());
        }
        if (player?.info) {
            const current = this.#records.get(player.source?.key);
            if (current) this.#sync(player, current);
        }
        return { snapshot, failed };
    }

    async #migrate(pending) {
        const client = new Client();
        let failed = 0;
        try {
            for (const old of pending) {
                try {
                    const files = old.favorite ? await db.legacyFiles(old.key) : null;
                    const sample = oldSample(old);
                    if (files) await checkLegacy(old, files);
                    else if (old.favorite) throw mismatch();
                    const { record, tolerance } = await client.call("catalog", { files, id: old.id });
                    const source = { files, legacyKey: old.key, names: files?.map((file) => file.name) };
                    const seed = record ?? samples.get(sample.key);
                    await this.#queue(() => this.#visit(seed, source, tolerance));
                } catch {
                    // Keep the original v1 row and files. The dialog reports incomplete migration before export.
                    ++failed;
                }
            }
        } finally {
            client.dispose();
        }
        return failed;
    }

    #remember(entry) {
        if (this.temporary) ++this.#sessionRevision;
        this.#records.set(entry.card.id, entry);
        if (!this.#index) return;
        const item = listItem(entry);
        if (item) this.#index.put(item);
        // A record hidden by a concurrent clear can reveal a matching legacy row.
        else this.#index = undefined;
    }

    #items() {
        const all = new Map(examples.map((e) => [e.key, e]));
        for (const old of this.#legacy.values()) {
            const sample = oldSample(old);
            all.set(sample?.key ?? old.key, { ...old, managed: old.favorite, sample: Boolean(sample) });
        }
        for (const entry of this.#records.values()) {
            const item = listItem(entry);
            if (item) all.set(item.key, item);
        }
        return new SongIndex(all);
    }

    rememberPosition(trigger) {
        this.#scroll = window.scrollY;
        this.#position = this.#grid?.position();
        this.#grid?.close();
        this.#grid = undefined;
        this.#refreshView = undefined;
        const card = trigger?.closest("#library .song-card");
        this.#returnFocus = card && trigger === document.activeElement
            ? { key: card.dataset.key, level: trigger.dataset.level } : undefined;
    }

    render(open) {
        if (this.#grid) this.rememberPosition();
        const page = $("library");
        const title = el("div", undefined, "library-title");
        const count = el("span");
        count.setAttribute("role", "status");
        const heading = el("h1");
        title.append(heading, count);
        const filters = el("div", undefined, "row library-options");
        const search = el("input");
        search.type = "search";
        search.id = "librarySearch";
        search.placeholder = t("搜索曲名、艺术家或谱师", "Search title, artist or charter");
        search.setAttribute("aria-label", search.placeholder);
        search.value = this.#query;
        let composing = false;
        const commit = () => {
            if (this.#query === search.value || !search.isConnected || page.hidden) return;
            this.#query = search.value;
            list();
        };
        // Some keyboards deliver the final input before compositionend, others
        // after it. Read the committed value once and keep the grid on cancel.
        search.addEventListener("compositionstart", () => { composing = true; });
        search.addEventListener("compositionend", () => {
            composing = false;
            commit();
        });
        search.oninput = event => {
            if (!composing && !event.isComposing) commit();
        };
        const filter = choice(t("显示", "Show"), [
            ["all", t("全部", "All")], ["favorite", t("收藏", "Favorites")], ["recent", t("最近", "Recent")],
            ["sample", t("官方样例", "Samples")],
        ], this.#filter, (v) => { this.#filter = v; list(); });
        const sort = choice(t("排序", "Sort"), [
            ["recent", t("最近打开", "Recently opened")], ["title", t("曲名", "Title")], ["artist", t("艺术家", "Artist")],
        ], this.#order, (v) => { this.#order = v; list(); });
        const label = t("清除最近记录", "Clear recent");
        const clear = button(label, async () => {
            if (this.#clearing || !clear.isConnected || page.hidden) return;
            const message = this.temporary ? t("仅清除此标签页的最近记录和进度？保留书签和单谱设置。",
                "Clear visits and progress in this tab only? Keep bookmarks and chart settings.") :
                t("清除最近记录和进度？保留收藏、原件、书签和单谱设置。",
                    "Clear visits and progress? Keep favorites, files, bookmarks and chart settings.");
            if (!window.confirm(message)) return;
            this.#clearing = true;
            let changed = false;
            try {
                this.#refreshView?.();
                await this.#clear();
                changed = true;
            } finally {
                this.#clearing = false;
                this.#refreshView?.(changed);
            }
        });
        filters.append(search, filter, sort, clear);
        const grid = el("div", undefined, "songs");
        const list = () => {
            if (!grid.isConnected || page.hidden) return;
            this.#grid?.close();
            this.#index ??= this.#items();
            const visible = this.#index.select(this.#query, this.#filter, this.#order);
            const n = visible.length;
            updateText(count, t(n + " 个谱包", n === 1 ? "1 package" : n + " packages"));
            this.#grid = new SongGrid(grid, visible, (entry) => {
                const launch = (id, trigger) => this.#files(entry, (source) =>
                    open(source, id, undefined, { trigger }));
                return card(entry, launch);
            });
            if (!visible.length) {
                grid.removeAttribute("role");
                grid.append(el("p", t("没有符合条件的谱面", "No matching charts.")));
            }
        };
        const hint = el("p", t(
            "官方样例按需加载。收藏后在本机保留副本，取消收藏仍可打开。",
            "Samples load on demand. Favorites keep local copies even after you remove the star.",
        ), "hint");
        const credits = el("a", t("《Unary》署名与授权", "Unary credits and licenses"));
        credits.href = "./samples/README.md";
        credits.target = "_blank";
        hint.append(" ", credits);
        // A clear or a successful storage retry can finish after leaving and
        // reopening the library. Refresh only the current controls.
        this.#refreshView = changed => {
            updateText(heading, this.temporary ? t("临时曲库", "Temporary library") : t("我的曲库", "Library"));
            clear.setAttribute("aria-disabled", String(this.#clearing));
            updateText(clear, this.#clearing ? t("正在清除…", "Clearing…") : label);
            if (changed) list();
        };
        page.replaceChildren(title, filters, grid, hint);
        this.#refreshView();
        list();
        this.#grid.restore(this.#position, this.#scroll);
        if (this.#returnFocus) {
            // A visit can reorder the list. Match by package and level, not by
            // index, display text or a selector constructed from a chart ID.
            const { key, level } = this.#returnFocus;
            this.#returnFocus = undefined;
            const song = this.#grid.find(key);
            const controls = song ? [...song.querySelectorAll("button")] : [];
            const target = controls.find(node => node.dataset.level === level) ?? controls[0] ?? search;
            target.focus({ preventScroll: true, focusVisible: true });
            target.scrollIntoView({ block: "nearest" });
        }
    }
}

function card(entry, launch) {
    const box = el("div", undefined, "song-card surface");
    box.dataset.key = entry.key;
    const image = el("img");
    image.alt = "";
    // Reuse a decoded app icon. Repainting the same SVG in many cards can
    // cost several refresh intervals during a fast scroll.
    image.src = entry.sample ? "./samples/cover.png" : "./icon-512.png";
    const banner = el("button", undefined, "song-banner");
    banner.append(image);
    const caption = el("div");
    caption.append(el("h2", entry.title), el("p", entry.artist));
    const type = entry.format.toUpperCase();
    const origin = entry.sample ? t("官方样例", "Official") : entry.managed ?
        t("已保留", "Saved") : t("临时", "Temporary");
    caption.append(el("small", [type, origin, ...entry.designers ?? ["urntt"]].join(" · ")));
    banner.append(caption);
    banner.onclick = act((event) => launch(entry.id, keyboardTrigger(event)));
    const levels = el("div", undefined, "row");
    levels.setAttribute("role", "group");
    levels.setAttribute("aria-label", t("难度", "Difficulty"));
    const song = [entry.title, entry.artist, type].filter(Boolean).join(" · ");
    for (const [id, label] of entry.levels) {
        const level = button(label, (event) => launch(id, keyboardTrigger(event)));
        level.dataset.level = id;
        level.setAttribute("aria-label", label + " · " + song);
        if (id === entry.id) level.setAttribute("aria-current", "true");
        levels.append(level);
    }
    box.append(banner, levels);
    return box;
}
