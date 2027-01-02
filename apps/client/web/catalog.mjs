// Pure operations on the portable index. Treat every level ID as data, including "__proto__".
import { digest } from "./originals.mjs";
import { hitKeys } from "./hit-levels.mjs";
import options from "./options.mjs";
import { containsSpeed, stepper } from "./speed.mjs";

export function recordView(entry, sample) {
    const { card, package: source, ids, selected, last_opened, managed } = entry;
    const designers = new Set();
    const levels = [];
    for (let i = 0; i < card.levels.length; ++i) {
        const { name, level, designer } = card.levels[i];
        if (designer) designers.add(designer);
        const label = name && level ? name + " " + level : name || level || ids[i];
        levels.push([ids[i], label]);
    }
    return {
        key: card.id, sample, managed, name: source.files[0].name, format: card.format,
        id: selected, title: card.title, artist: card.artist, favorite: card.favorite,
        last: last_opened ?? 0, source: sample ? "official" : "local",
        origin: card.source, tags: card.tags,
        designers: [...designers], levels,
    };
}

// Match urg_library's width and kana rules. Limit compatibility normalization
// to full-width ASCII, half-width kana and their punctuation. Preserve symbols
// such as Roman numerals and circled digits in distinct titles.
// Only the finite set of characters and kana/mark pairs below can enter
// this cache. In particular it never grows with the number of songs.
const foldedUnits = new Map([
    ["\uff9e", "\u309b"], ["\uff9f", "\u309c"],
    ["\u03a3", "\u03c3"], // Rust lowercases even word-final capital sigma to ordinary sigma.
]);

function foldUnit(unit) {
    const cached = foldedUnits.get(unit);
    if (cached !== undefined) return cached;
    let value = unit[0].normalize("NFKC");
    if (value >= "\u30a1" && value <= "\u30f6") value = String.fromCharCode(value.charCodeAt(0) - 0x60);
    if (unit.length === 2) {
        // Join the voicing mark only if a single voiced hiragana exists.
        const voiced = (value + unit[1]).normalize("NFKC");
        value = voiced.length === 1 ? voiced : value + (foldedUnits.get(unit[1]) ?? unit[1]);
    }
    foldedUnits.set(unit, value);
    return value;
}

// Match a pair before the base alone so we never separate its voicing mark.
const foldPattern = new RegExp(
    "[\u3041-\u3096\u30a1-\u30f6\uff66-\uff9d][\uff9e\uff9f\u3099\u309a]" +
    "|[\u03a3\u3000\u30a1-\u30f6\uff01-\uff5e\uff61-\uff9f]", "gu",
);

function fold(text) {
    if (/^[\x00-\x7f]*$/.test(text)) return text.toLowerCase();
    return text.replace(foldPattern, foldUnit).toLowerCase();
}

// Rust trims Unicode White_Space. JavaScript trim() misses NEL and also drops U+FEFF.
function sortName(text) {
    const space = /\p{White_Space}/u;
    let start = 0;
    let end = text.length;
    while (start < end && space.test(text[start])) ++start;
    while (end > start && space.test(text[end - 1])) --end;
    return fold(text.slice(start, end));
}

// Sort names by Unicode scalar value, with missing names last. UTF-16 code
// units have a different order for supplementary characters and high BMP text.
function compareName(a, b) {
    if (a === b) return 0;
    if (!a || !b) return a ? -1 : 1;
    for (let i = 0; i < a.length && i < b.length; ++i) {
        const diff = a.codePointAt(i) - b.codePointAt(i);
        if (diff) return diff;
    }
    return a.length - b.length;
}

// Keep the source order independent of the last sort so ties stay stable.
// Views are snapshots. Replacing a card discards only its own searchable text.
export class SongIndex {
    #items;
    #order;
    #ordered;
    #cache = new WeakMap();

    constructor(items) {
        this.#items = items;
    }

    put(item) {
        this.#items.set(item.key, item);
        this.#ordered = undefined;
    }

    #fields(item) {
        let fields = this.#cache.get(item);
        if (!fields) {
            fields = {};
            this.#cache.set(item, fields);
        }
        return fields;
    }

    #name(item, field) {
        return this.#fields(item)[field] ??= sortName(item[field] ?? "");
    }

    #mentions(item, words) {
        const fields = this.#fields(item);
        if (fields.text === undefined) {
            const parts = [item.title, item.artist, item.source, item.origin, ...item.tags ?? [],
                ...item.designers ?? [], item.format];
            for (const [id, label] of item.levels) parts.push(id, label);
            fields.text = fold(parts.join(" "));
        }
        return words.every(word => fields.text.includes(word));
    }

    select(query, filter, order) {
        if (!this.#ordered || this.#order !== order) {
            this.#ordered = [...this.#items.values()].sort((a, b) => {
                if (order === "recent" && a.last !== b.last) return b.last - a.last;
                if (order === "artist") {
                    const diff = compareName(this.#name(a, "artist"), this.#name(b, "artist"));
                    if (diff) return diff;
                }
                return compareName(this.#name(a, "title"), this.#name(b, "title"));
            });
            this.#order = order;
        }
        const words = query.match(/\P{White_Space}+/gu)?.map(fold);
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

// Resume points belong to a completed visit, never to the display name of a song.
export function resumePosition(entry, id, start, end) {
    const points = entry?.resume_seconds;
    if (entry?.last_opened == null || !points || !Object.hasOwn(points, id)) return;
    const at = points[id];
    if (Number.isFinite(at) && start < at && at < end) return at;
}

export function checkpoint(entry, id, visit, at) {
    if (visit == null || entry.last_opened !== visit || !entry.ids.includes(id)) return;
    const points = { ...entry.resume_seconds, [id]: at };
    if (!Number.isFinite(at)) delete points[id];
    if (Object.keys(points).length) entry.resume_seconds = points;
    else delete entry.resume_seconds;
    return entry;
}

// The on-disk names match the native library. A false value is distinct from inheritance.
const viewFields = {
    musicOffset: "music_offset",
    normalizeMusic: "normalize_music",
    brightness: "brightness",
    skipVideo: "skip_video",
    breakFlick: "break_flick",
    allBreak: "all_break",
    allEx: "all_ex",
    allTouch: "all_touch",
    ringSpeed: "ring_speed", touchSpeed: "touch_speed", scroll: "scroll", touchLine: "touch_line",
    appearRate: "appear_rate", slideFadeMs: "slide_fade_ms",
    ringFlicks: "ring_flicks",
    ringDrags: "ring_drags",
    ringLanes: "ring_lanes",
    ringRotation: "ring_rotation",
    ringMirror: "ring_mirror",
    slideStyle: "slide_style",
    pathFlick: "path_flick",
    dragFlick: "drag_flick",
    ringGrade: "ring_grade",
    lineGrade: "line_grade",
    perfectLabel: "perfect_label",
    breakLabel: "break_label",
    holdLabel: "hold_label",
    noteFilter: "note_filter",
    touchFilter: "touch_filter",
    slideFilter: "slide_filter",
    breakFilter: "break_filter",
    fastLate: "fast_late",
    breakFastLate: "break_fast_late",
    lineFilter: "line_filter",
    lineFade: "line_fade",
    areaFeedback: "area_feedback",
    touchRadius: "touch_radius",
    sensorStyle: "sensor_style",
    ringPrimary: "ring_primary",
    ringSecondary: "ring_secondary",
    ringCenter: "ring_center",
    slideSpacing: "slide_spacing",
    lineIndicator: "line_indicator",
    lineMirror: "line_mirror",
    lineAspect: "line_aspect",
    coverBlur: "cover_blur",
    outerDistance: "outer_distance",
    innerDistance: "inner_distance",
};

const ringFilters = new Set(["noteFilter", "touchFilter", "slideFilter", "breakFilter", "fastLate", "breakFastLate"]);

export const gradeDistances = ["outerDistance", "innerDistance"];

// IndexedDB saves deltas per setting, so two tabs editing different sliders must never write
// a whole playfield over each other. Group them only in portable backups and library entries.
export const feedbackFields = Object.fromEntries(["ring", "line"].flatMap(field =>
    options.feedback.filter(option => option[field]).map(option => {
        const { id, range, units = 1, initial = 100 * units, section = "feedback" } = option;
        return [field + "Feedback." + id, {
            field, id, range, units, section, names: option[field], group: field + "_feedback",
            portable: field + "Feedback", initial, mappedLinesOnly: field === "line" && !!option.mappedLinesOnly,
        }];
    }),
));

export const scopedFields = {
    ...feedbackFields,
    ...Object.fromEntries(options.hitGroups.map(({ id, zh, en }, index) => [hitKeys[index], {
        id, names: [zh, en], group: "hit_levels", portable: "hitLevels", initial: 100, range: [0, 200],
    }])),
};

export function validFeedback(option, value) {
    if (typeof option.initial === "boolean") return typeof value === "boolean";
    return Number.isInteger(value) && value >= option.range[0] && value <= option.range[1];
}

const feedbackKeys = Object.entries(feedbackFields);
const ringKeys = feedbackKeys.filter(([, option]) => option.field === "ring");
const lineKeys = feedbackKeys.filter(([, option]) => option.field === "line");

export const statSwitches = ["show_score", "show_progress", "show_combo"];

export function followsRing(player) {
    return player.info?.field === "lines" && Boolean(player.info.mapping)
        && player.viewValue("lineFeedback.follow_ring");
}

export function activeFeedback(player) {
    const keys = player.info?.field === "ring" ? ringKeys : lineKeys;
    const values = {};
    const follow = followsRing(player);
    for (const [key, { id }] of keys) {
        values[id] = player.viewValue(follow && statSwitches.includes(id) ? "ringFeedback." + id : key);
    }
    // Original Slides keep the ring head and arrow sizes and the approach spin, even over falling lanes.
    if (player.info?.field === "lines" && player.info.mapping && player.viewValue("slideStyle") === "original") {
        for (const id of ["tap_size", "slide_size", "star_rotation"]) {
            values[id] = player.viewValue("ringFeedback." + id);
        }
    }
    return values;
}

export const mappingSwitches = ["touchLine", "breakFlick", "allBreak", "allEx", "allTouch"];

export const ringMeters = ["ringPrimary", "ringSecondary", "ringCenter"];

export function viewChoices(key) {
    if (ringMeters.includes(key)) return options.ringMeters;
    if (key === "lineMirror" || key === "ringMirror") return options.mirror;
    return ringFilters.has(key) ? options.ringFilter : options[key];
}

function validateViewField(key, value) {
    if (!Object.hasOwn(viewFields, key)) throw Error("Invalid chart setting");
    if (mappingSwitches.includes(key) || key === "normalizeMusic" || key === "skipVideo") {
        if (typeof value === "boolean") return;
    } else if (key === "brightness") {
        if (Number.isFinite(value) && value >= 0 && value <= 100) return;
    } else if (key === "musicOffset") {
        if (Number.isInteger(value) && value >= -100 && value <= 100) return;
    } else if (gradeDistances.includes(key)) {
        if (Number.isInteger(value) && value >= 0 && value <= 100) return;
    } else if (Array.isArray(viewChoices(key))) {
        if (viewChoices(key).some(item => item.id === value)) return;
    } else if (containsSpeed(stepper(key), value)) return;
    throw Error("Invalid chart setting");
}

export function chartOverrides(entry, id) {
    const table = entry.view_overrides;
    const prefs = {};
    if (!table || !Object.hasOwn(table, id)) return prefs;
    const row = table[id];
    for (const [key, option] of Object.entries(scopedFields)) {
        if (!Object.hasOwn(row, option.group)) continue;
        const values = row[option.group];
        if (!values || typeof values !== "object" || Array.isArray(values)) throw Error("Invalid feedback settings");
        if (!Object.hasOwn(values, option.id)) continue;
        if (!validFeedback(option, values[option.id])) throw Error("Invalid feedback value");
        prefs[key] = values[option.id];
    }
    for (const [key, field] of Object.entries(viewFields)) {
        if (Object.hasOwn(row, field)) {
            validateViewField(key, row[field]);
            prefs[key] = row[field];
        }
    }
    return prefs;
}

export function changeOverride(entry, id, key, value) {
    const option = Object.hasOwn(scopedFields, key) ? scopedFields[key] : null;
    if (!entry.ids.includes(id) || (!option && !Object.hasOwn(viewFields, key))) throw Error("Unknown chart setting");
    const table = { ...entry.view_overrides };
    const row = Object.hasOwn(table, id) ? { ...table[id] } : {};
    if (option) {
        const values = { ...row[option.group] };
        if (value === undefined) delete values[option.id];
        else {
            if (!validFeedback(option, value)) throw Error("Invalid feedback value");
            values[option.id] = value;
        }
        if (Object.keys(values).length) row[option.group] = values;
        else delete row[option.group];
    } else if (value === undefined) delete row[viewFields[key]];
    else {
        validateViewField(key, value);
        row[viewFields[key]] = value;
    }
    if (Object.keys(row).length) entry.view_overrides = { ...table, [id]: row };
    else {
        delete table[id];
        if (Object.keys(table).length) entry.view_overrides = table;
        else delete entry.view_overrides;
    }
    return entry;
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
