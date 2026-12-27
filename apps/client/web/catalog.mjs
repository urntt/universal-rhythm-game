// Pure operations on the portable index. Treat every level ID as data, including "__proto__".
import { digest } from "./originals.mjs";
import options from "./options.mjs";

export function recordView(entry, sample) {
    const { card, package: source, ids, selected, last_opened, managed } = entry;
    return {
        key: card.id, sample, managed, name: source.files[0].name, format: card.format,
        id: selected, title: card.title, artist: card.artist, favorite: card.favorite,
        last: last_opened ?? 0, source: sample ? "official" : "local",
        designers: [...new Set(card.levels.map((item) => item.designer).filter(Boolean))],
        levels: card.levels.map((level, i) => [ids[i], [level.name, level.level].filter(Boolean).join(" ") || ids[i]]),
    };
}

// Keep the source order independent of the last sort so ties stay stable.
// Views are snapshots. Replacing a card discards only its own searchable text.
export class SongIndex {
    #items;
    #order;
    #ordered;
    #text = new WeakMap();

    constructor(items) {
        this.#items = items;
    }

    put(item) {
        this.#items.set(item.key, item);
        this.#ordered = undefined;
    }

    #mentions(item, words) {
        let text = this.#text.get(item);
        if (text === undefined) {
            const fields = [item.title, item.artist, item.source, ...item.designers ?? [], item.format];
            for (const [id, label] of item.levels) fields.push(id, label);
            text = fields.join(" ").toLowerCase();
            this.#text.set(item, text);
        }
        return words.every(word => text.includes(word));
    }

    select(query, filter, order) {
        if (!this.#ordered || this.#order !== order) {
            this.#ordered = [...this.#items.values()].sort((a, b) => order === "recent" ? b.last - a.last :
                a[order].localeCompare(b[order]));
            this.#order = order;
        }
        const words = query.toLowerCase().match(/\S+/g);
        return this.#ordered.filter(item => {
            if (filter === "recent" ? !item.last : filter !== "all" && !item[filter]) return false;
            return !words || this.#mentions(item, words);
        });
    }
}

export function bookmarks(entry, id) {
    const marks = entry?.marks;
    return marks && Object.hasOwn(marks, id) && Array.isArray(marks[id]) ? marks[id] : [];
}

function checkOffset(entry, id, ms) {
    if (!entry.ids.includes(id) || !Number.isInteger(ms) || Math.abs(ms) > options.offsetLimitMs) {
        throw Error("Invalid chart offset");
    }
}

export function chartOffset(entry, id) {
    const offsets = entry.visual_offsets_ms;
    if (offsets === undefined || !Object.hasOwn(offsets, id)) return 0;
    checkOffset(entry, id, offsets[id]);
    if (!offsets[id]) throw Error("Invalid stored chart offset");
    return offsets[id];
}

export function changeOffset(entry, id, ms) {
    checkOffset(entry, id, ms);
    const next = { ...entry.visual_offsets_ms, [id]: ms };
    if (!ms) delete next[id];
    if (Object.keys(next).length) entry.visual_offsets_ms = next;
    else delete entry.visual_offsets_ms;
    return entry;
}

function setMarks(entry, id, positions) {
    if (!entry.ids.includes(id)) throw Error("Unknown difficulty");
    if (positions.length) entry.marks = { ...entry.marks, [id]: positions };
    else delete entry.marks[id];
}

// Stored marks carry labels. Temporary previews keep just the numbers. Both are in time order,
// so on a tie keep the earlier mark, as in urg_playback::Bookmarks.
export function nearestMark(marks, at, tolerance) {
    let index = -1;
    let best = Infinity;
    for (let i = 0; i < marks.length; ++i) {
        const distance = Math.abs((marks[i].position ?? marks[i]) - at);
        if (distance <= tolerance && distance < best) {
            index = i;
            best = distance;
        }
    }
    return index;
}

// Apply one intent to the most recent database row, preserving the labels of all unaffected bookmarks.
export function changeMark(entry, id, at, add, tolerance) {
    if (!Number.isFinite(at)) throw Error("Invalid bookmark");
    const next = bookmarks(entry, id).slice();
    const near = nearestMark(next, at, tolerance);
    if (add && near === -1) {
        next.push({ position: at, label: "" });
        next.sort((a, b) => a.position - b.position);
    } else if (!add && near !== -1) {
        next.splice(near, 1);
    }
    setMarks(entry, id, next);
    return entry;
}

// Merge a v1 entry only after its package has been identified. Sort and coalesce old numeric marks once.
// A re-open counts as a visit. A migration during export must leave the user's history untouched.
export function visit(entry, record, legacy, tolerance, opening = true) {
    if (entry.card.id !== record.card.id || entry.ids.length !== record.ids.length ||
        entry.ids.some((id, i) => id !== record.ids[i])) throw Error("Library inventory changed");
    if (legacy) {
        entry.card.favorite ||= Boolean(legacy.favorite);
        for (const [id, positions] of Object.entries(legacy.marks ?? {})) {
            if (!Array.isArray(positions) || !entry.ids.includes(id)) throw Error("Invalid legacy bookmarks");
            const existing = bookmarks(entry, id);
            const numeric = [...positions].sort((a, b) => a - b);
            const next = [];
            let index = 0;
            for (const at of numeric) {
                if (!Number.isFinite(at)) throw Error("Invalid legacy bookmark");
                while (index < existing.length && existing[index].position < at - tolerance) ++index;
                if (existing[index]?.position <= at + tolerance || next.at(-1)?.position >= at - tolerance) continue;
                next.push({ position: at, label: "" });
            }
            setMarks(entry, id, [...existing, ...next].sort((a, b) => a.position - b.position));
        }
        if (!opening && legacy.last > (entry.last_opened ?? 0)) {
            entry.last_opened = legacy.last;
            if (entry.ids.includes(legacy.id)) entry.selected = legacy.id;
        }
    }
    if (opening) {
        entry.last_opened = record.last_opened;
        entry.selected = record.selected;
    }
    return entry;
}

// v1 keys followed the file picker's original media order. Consider the old order only when a
// caller can supply it and the new order differs. Never associate charts by title or filename alone.
export async function legacyIdentity(record, names) {
    if (!names) return record.card.id;
    const files = record.package.files;
    const byName = new Map(files.map(({ name, hash }) => [name, hash]));
    if (names.length !== files.length || names[0] !== files[0].name || new Set(names).size !== names.length ||
        names.some((name) => !byName.has(name))) throw Error("Mismatched file selection");
    const pairs = names.map((name) => [name, byName.get(name)]);
    return digest(new TextEncoder().encode(JSON.stringify(pairs)));
}
