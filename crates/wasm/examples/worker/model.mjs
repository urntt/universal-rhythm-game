// Pure decisions shared by the page and its tests. A URC document can keep both playfields.
const TARGETS = {
    ring: ["simai", "ma2", "adx"],
    lines: ["rpe", "pec", "pgr", "pbc", "pez"],
};

export function describe(to, field) {
    const fixed = Object.keys(TARGETS).find((target) => TARGETS[target].includes(to));
    return {
        target: fixed ?? (field || undefined),
        native: !fixed,
        package: ["adx", "pez"].includes(to),
        multiple: ["simai", "adx", "urc", "urc-archive"].includes(to),
    };
}

// A bare chart can still be recovered when the package holding its media was damaged.
export function blockingResource(to, diagnostics) {
    if (to !== "urc-archive" && !describe(to).package) return undefined;
    return diagnostics.find((issue) => issue.code === "wasm.unreadable_resource");
}

// A fixed destination stays fixed when inspecting the other view of a dual-playfield source.
export function checkFor(readback, field) {
    const timing = readback?.timings?.[field];
    return timing ? { ...readback, field, timing } : readback;
}

// Number() also accepts hexadecimal, binary and octal strings. The CLI expects decimal floats.
export function validLaneWidth(value) {
    const width = Number(value);
    return Number.isFinite(width) && width > 0 && /^[0-9.eE+-]+$/.test(value);
}

export function conversion(settings) {
    const { to, name } = settings;
    const format = describe(to, settings.field);
    const plan = { to, name };
    if (format.package && settings.keep) plan.keepSource = true;
    if (to === "pez") plan.pezFormat = settings.encoding;
    if (!(format.multiple && settings.all)) plan.chart = settings.chart;
    if (format.target) {
        plan.target = format.target;
        const rules = format.target === "ring"
            ? ["lanes", "drags", "flicks"]
            : ["touches", "stars", "fireworks", "breaks", "slide_flicks"];
        plan.options = { strategy: settings.strategy };
        for (const key of rules) {
            if (settings[key]) plan.options[key] = settings[key];
        }
        const width = settings.lane_width;
        if (format.target === "ring" && width != null && width !== "") {
            if (!validLaneWidth(width)) throw new RangeError("lane_width");
            plan.options.lane_width = Number(width);
        }
    }
    return plan;
}

// Keep names portable across browsers, including when a title was taken from untrusted chart metadata.
export function safeTitle(title) {
    const cleaned = title.replace(/[<>:"/\\|?*\x00-\x1f\x7f\u202a-\u202e\u2066-\u2069]/gu, "_");
    let name = "";
    let space = 170;
    const encoder = new TextEncoder();
    for (const letter of cleaned.trim()) {
        space -= encoder.encode(letter).length;
        if (space < 0) break;
        name += letter;
    }
    name = name.replace(/^\.+|[. ]+$/gu, "");
    if (/^(?:con|prn|aux|nul|com[1-9¹²³]|lpt[1-9¹²³]) *(?:\.|$)/iu.test(name)) name = "_" + name;
    return name || "chart";
}

export function fileSize(bytes) {
    const units = ["B", "KiB", "MiB", "GiB"];
    let i = 0;
    while (bytes >= 1024 && i < units.length - 1) {
        bytes /= 1024;
        i++;
    }
    return bytes.toFixed(i && bytes < 100 ? 1 : 0) + " " + units[i];
}

export function clock(seconds, digits = 2) {
    const scale = 10 ** digits;
    const ticks = Math.round(seconds * scale);
    const whole = Math.floor(ticks / scale);
    const pair = (value) => String(value).padStart(2, "0");
    return pair(Math.floor(whole / 60)) + ":" + pair(whole % 60)
        + "." + String(ticks % scale).padStart(digits, "0");
}

export function locationOf(diagnostic) {
    const loc = diagnostic.location;
    if (!loc) return "";
    if (loc.text) {
        const { section, position } = loc.text;
        return [section, position && "L" + position.line + ":" + position.column].filter(Boolean).join(" · ");
    }
    if (typeof loc.path === "string") return loc.path;
    if (loc.object) return [loc.object.chart, "#" + loc.object.object].join(" · ");
    return JSON.stringify(loc);
}

export function issues(opened, result) {
    const items = [];
    function collect(kind, list) {
        for (const diagnostic of list ?? []) items.push({ kind, diagnostic });
    }
    collect("read", opened?.readDiagnostics);
    collect("validation", opened?.validation);
    for (const item of result?.report?.entries ?? []) items.push(item);
    collect("write", result?.writeDiagnostics);
    collect("readback", result?.readback?.diagnostics);
    collect("readback", result?.readback?.validation);
    return items;
}

// A rounded nonzero shift still needs a direction. Preserve exact zero as a distinct result.
export function shiftText(seconds) {
    if (seconds === 0) return "0 ms";
    const ms = Math.abs(seconds) * 1000;
    const sign = seconds > 0 ? "+" : "−";
    return sign + Number(ms < 0.001 ? ms.toPrecision(2) : ms.toFixed(3)) + " ms";
}

export function cue(shift) {
    if (!shift?.delta_seconds || Math.max(shift.before_seconds, shift.after_seconds) < 0) return;
    return Math.max(0, Math.min(shift.before_seconds, shift.after_seconds) - 0.08);
}

export function bytesFromBase64(value) {
    const binary = atob(value);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    return bytes;
}
