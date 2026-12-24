// Keep chart bytes only after explicit collection. Temporary previews retain just a recent-list entry.
import { $, act, button, choice, el, notice, report, t } from "./ui.mjs";
import { official } from "./official.mjs";

const database = "urg-local-player";
const tables = ["entries", "files"];
let opening;

function db() {
    opening ??= new Promise((resolve, reject) => {
        const request = indexedDB.open(database, 1);
        request.onupgradeneeded = () => {
            for (const name of tables) request.result.createObjectStore(name);
        };
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
    });
    return opening;
}

async function transaction(mode, run) {
    const connection = await db();
    return new Promise((resolve, reject) => {
        const tx = connection.transaction(tables, mode);
        const result = run(tx.objectStore("entries"), tx.objectStore("files"));
        tx.oncomplete = () => resolve(result?.result);
        tx.onabort = () => reject(tx.error ?? Error("IndexedDB"));
    });
}

async function fingerprint(files) {
    const hash = async (bytes) => {
        const data = await crypto.subtle.digest("SHA-256", bytes);
        return Array.from(new Uint8Array(data), (n) => n.toString(16).padStart(2, "0")).join("");
    };
    const ids = await Promise.all(files.map(async (file) => [file.name, await hash(file.data)]));
    return hash(new TextEncoder().encode(JSON.stringify(ids)));
}

// Retain the existing IndexedDB keys across upgrades. The picker and the desktop catalog share the metadata.
const examples = official.map(({ card, ids, package: source, selected }) => ({
    key: "sample-" + card.format, sample: true, title: card.title, artist: card.artist,
    name: source.files[0].name, format: card.format, id: selected, last: 0, favorite: false,
    designers: [...new Set(card.levels.map((item) => item.designer).filter(Boolean))],
    levels: card.levels.map((level, i) => [ids[i], [level.name, level.level].filter(Boolean).join(" ") || ids[i]]),
}));

export async function example(format) {
    const item = examples.find((entry) => entry.format === format);
    if (!item) throw Error("Unknown sample");
    const response = await fetch("./samples/" + item.name);
    if (!response.ok) throw Error(t("示例暂不可用", "Sample unavailable"));
    const data = new Uint8Array(await response.arrayBuffer());
    return { ...item, files: [{ name: item.name, data }] };
}

export class Library {
    #entries = new Map();
    #active;
    #query = "";
    #filter = "all";
    #order = "recent";
    #scroll = 0;
    #save = Promise.resolve();
    #available = true;

    async load() {
        try {
            const entries = await transaction("readonly", (songs) => songs.getAll());
            for (const entry of entries) this.#entries.set(entry.key, entry);
        } catch (error) {
            this.#available = false;
            report(error);
        }
    }

    #store(entry, files) {
        if (!this.#available) return Promise.resolve();
        const copy = structuredClone(entry);
        const write = () => transaction("readwrite", (songs, contents) => {
            songs.put(copy, copy.key);
            if (files) contents.put(files, copy.key);
            if (files === null) contents.delete(copy.key);
        });
        this.#save = this.#save.catch(() => {}).then(write);
        return this.#save;
    }

    async opened(player) {
        const { source, info } = player;
        const key = source.key ?? await fingerprint(source.files);
        if (info !== player.info) return;
        source.key = key;
        const entry = {
            favorite: false, marks: {}, ...this.#entries.get(key),
            key, title: info.title || source.name, artist: info.artist, name: source.name, format: info.format,
            sample: Boolean(source.sample), id: info.id, last: Date.now(),
            levels: info.charts.map((c) => [c.id, [c.name, c.level].filter(Boolean).join(" ") || c.id]),
            designers: [...new Set(info.charts.map((c) => c.designer).filter(Boolean))],
        };
        this.#entries.set(key, entry);
        this.#active = entry;
        player.timeline.marks = Object.hasOwn(entry.marks, info.id) && Array.isArray(entry.marks[info.id]) ?
            entry.marks[info.id].filter(Number.isFinite) : [];
        $("favorite").setAttribute("aria-pressed", String(entry.favorite));
        await this.#store(entry);
    }

    async favorite(player) {
        const entry = this.#active;
        if (!entry || entry.key !== player.source?.key) return;
        if (!this.#available) throw Error(t("本地存储不可用", "Local storage unavailable"));
        const next = { ...entry, favorite: !entry.favorite };
        await this.#store(next, next.favorite ? player.source.files : null);
        this.#entries.set(next.key, next);
        if (this.#active === entry) {
            this.#active = next;
            $("favorite").setAttribute("aria-pressed", String(next.favorite));
        }
        notice(next.favorite ? t("已在本机收藏原始谱包", "Original files saved locally") :
            t("已取消收藏，原文件未改动", "Removed from favorites. Original files unchanged."));
    }

    async marks(player) {
        const entry = this.#active;
        if (!entry || entry.key !== player.source?.key) return;
        entry.marks = { ...entry.marks, [player.info.id]: [...player.timeline.marks] };
        await this.#store(entry);
    }

    async #clear() {
        await this.#save.catch(() => {});
        const cleared = [...this.#entries.values()].map((entry) => ({ ...entry, last: 0 }));
        if (this.#available) {
            await transaction("readwrite", (songs) => {
                for (const entry of cleared) {
                    if (entry.favorite || Object.keys(entry.marks).length) songs.put(entry, entry.key);
                    else songs.delete(entry.key);
                }
            });
        }
        this.#entries.clear();
        for (const entry of cleared) {
            if (entry.favorite || Object.keys(entry.marks).length) this.#entries.set(entry.key, entry);
        }
        if (this.#active) this.#active.last = 0;
    }

    async #files(entry) {
        if (entry.favorite) {
            const files = await transaction("readonly", (_, store) => store.get(entry.key));
            if (files) return { name: entry.name, sample: entry.sample, key: entry.key, files };
        }
        if (entry.sample) return example(entry.format);
        notice(t("临时预览未保留文件，请重新选择原谱", "Temporary preview. Please select the original file again."));
        $("files").click();
    }

    rememberPosition() {
        this.#scroll = window.scrollY;
    }

    render(open) {
        const page = $("library");
        const title = el("h1", t("我的曲库", "Library"));
        const filters = el("div", undefined, "row library-options");
        const search = el("input");
        search.type = "search";
        search.placeholder = t("搜索曲名、艺术家或谱师", "Search title, artist or charter");
        search.setAttribute("aria-label", search.placeholder);
        search.value = this.#query;
        search.oninput = () => {
            this.#query = search.value;
            list();
        };
        const filter = choice(t("显示", "Show"), [
            ["all", t("全部", "All")], ["favorite", t("收藏", "Favorites")], ["recent", t("最近", "Recent")],
            ["sample", t("官方样例", "Samples")],
        ], this.#filter, (v) => { this.#filter = v; list(); });
        const sort = choice(t("排序", "Sort"), [
            ["recent", t("最近打开", "Recently opened")], ["title", t("曲名", "Title")], ["artist", t("艺术家", "Artist")],
        ], this.#order, (v) => { this.#order = v; list(); });
        filters.append(search, filter, sort, button(t("清除最近记录", "Clear recent"), async () => {
            await this.#clear();
            list();
        }));
        const grid = el("div", undefined, "songs");
        const list = () => {
            const all = new Map(examples.map((e) => [e.key, e]));
            for (const e of this.#entries.values()) {
                if (e.last || e.favorite || e.sample) all.set(e.key, e);
            }
            const visible = [...all.values()].filter((e) => {
                const fields = [e.title, e.artist, ...(e.designers ?? []), e.format, ...e.levels.flat()];
                const matches = fields.join(" ").toLowerCase().includes(this.#query.trim().toLowerCase());
                const filter = this.#filter === "recent" ? e.last : this.#filter === "all" || e[this.#filter];
                return filter && matches;
            });
            visible.sort((a, b) => this.#order === "recent" ? b.last - a.last :
                a[this.#order].localeCompare(b[this.#order]));
            grid.replaceChildren();
            for (const entry of visible) {
                const launch = async (id) => {
                    const source = await this.#files(entry);
                    if (source) await open(source, id, entry.sample && id === "remaster" ? 68.25 : undefined);
                };
                grid.append(card(entry, launch));
            }
            if (!visible.length) grid.append(el("p", t("没有符合条件的谱面", "No matching charts.")));
        };
        list();
        const hint = el("p", t(
            "官方样例按需加载。打开本地文件只会临时预览，收藏后保留原始文件副本。",
            "Samples load on demand. Only favorites keep a local copy of your original files.",
        ), "hint");
        const credits = el("a", t("《Unary》署名与授权", "Unary credits and licenses"));
        credits.href = "./samples/README.md";
        credits.target = "_blank";
        hint.append(" ", credits);
        page.replaceChildren(title, filters, grid, hint);
        window.scrollTo(0, this.#scroll);
    }
}

function card(entry, launch) {
    const box = el("article", undefined, "song-card surface");
    const image = el("img");
    image.alt = "";
    image.src = entry.sample ? "./samples/cover.png" : "./icon.svg";
    const banner = el("button", undefined, "song-banner");
    banner.append(image);
    const caption = el("div");
    caption.append(el("h2", entry.title), el("p", entry.artist));
    const type = entry.format.toUpperCase();
    const origin = entry.sample ? t("官方样例", "Official") : entry.favorite ?
        t("已收藏", "Saved") : t("临时", "Temporary");
    caption.append(el("small", [type, origin, ...entry.designers ?? ["urntt"]].join(" · ")));
    banner.append(caption);
    banner.onclick = act(() => launch(entry.id));
    const levels = el("div", undefined, "row");
    for (const [id, label] of entry.levels) {
        const level = button(label, () => launch(id));
        level.classList.toggle("active", id === entry.id);
        levels.append(level);
    }
    box.append(banner, levels);
    return box;
}
