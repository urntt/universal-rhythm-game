import { blockingResource, describe } from "./model.mjs";

// The work of the example converter, kept apart from the Web Worker so that Node.js can test it with the bindings
// built by `wasm-bindgen --target nodejs`. `urg` is the module that `wasm-bindgen` generated, already initialized.
//
// A request is a plain object that `postMessage` can copy:
//
//     {
//         bytes: Uint8Array,          // the chart file or package
//         format: "simai",            // optional; detected when missing
//         chart: "expert",           // optional; limit conversion and export to this difficulty
//         level: "Song",              // optional; picks a level in an AstroDX package
//         files: { "track.mp3": Uint8Array },  // optional; resource files picked next to a chart file
//         // An array of { name, bytes } instead of a path map resolves unique resource basenames.
//         target: "lines",            // optional; "ring" or "lines" converts the playfield first
//         options: { strategy: "gameplay" },   // optional conversion options
//         to: "pez",                  // the format to write, or "urc-archive" for a .urc file
//         pezFormat: "pbc",           // optional; when to is "pez", use "rpe" (default), "pec", "pgr" or "pbc"
//         asWritten: true,           // optional; ignore the URG source saved in an input package
//         readback: { chart: "expert" },  // optional; inspect the output before transferring the bytes
//         keepSource: true,           // optional; stores the chart before conversion in a pez or adx package
//         name: "song.adx",           // optional; file name for format detection and the conversion report
//     }
//
// The answer is `{ ok: true, bytes, info, readDiagnostics, writeDiagnostics, report, reportHtml }`, with `report`
// and `reportHtml` only when the playfield was converted, or `{ ok: false, error }` with an additional `strictCode`
// for strict conversion losses. `bytes` is a Uint8Array that the worker can transfer instead of copying.

function errorMessage(error) {
    return String(error?.message ?? error);
}

function failure(error) {
    const answer = { ok: false, error: errorMessage(error) };
    if (error?.strictCode) answer.strictCode = error.strictCode;
    if (error?.failedLevel) answer.failedLevel = JSON.parse(error.failedLevel);
    return answer;
}

/** Resolve the flat names from a file picker only if each name has a single destination. */
function pickedFiles(files, resources) {
    const paths = [...new Set(resources.map((resource) => resource.path))];
    const resolved = new Map();
    for (const { name, bytes } of files) {
        const matches = paths.filter((path) => path.split("/").at(-1) === name);
        if (matches.length > 1) throw new Error(`Ambiguous resource name: ${name}`);
        const path = matches[0] ?? name;
        if (resolved.has(path)) throw new Error(`Duplicate resource: ${name}`);
        resolved.set(path, bytes);
    }
    return resolved;
}

function read(urg, request) {
    const { bytes, format, level, name } = request;
    const source = request.asWritten
        ? urg.Chart.readAsWritten(bytes, format, level, true, name)
        : urg.Chart.read(bytes, format, level, name);
    try {
        const files = Array.isArray(request.files)
            ? pickedFiles(request.files, [
                ...JSON.parse(source.info()).resources,
                ...JSON.parse(source.missingResources()),
            ])
            : Object.entries(request.files ?? {});
        for (const [path, bytes] of files) source.setFile(path, bytes);
        return {
            source,
            info: JSON.parse(source.info()),
            readDiagnostics: JSON.parse(source.diagnostics()),
        };
    } catch (error) {
        source.free();
        throw error;
    }
}

// Compare exactly the bytes about to leave Wasm. Readback is optional and must never discard a usable export.
function readback(chart, info, written, request) {
    let decoded;
    try {
        const plan = describe(request.to, request.target);
        const selected = request.readback.chart ?? request.chart ?? info.charts[0]?.id;
        const original = info.charts.find((item) => item.id === selected);
        if (!original || (request.chart != null && request.chart !== selected)) {
            throw new Error("The selected difficulty was not exported");
        }
        const field = plan.target ?? request.readback.from ?? (original.ring ? "ring" : "lines");
        decoded = written.preview();
        const charts = JSON.parse(decoded.info()).charts;
        let id;
        if (plan.native) {
            id = selected;
        } else if (plan.multiple) {
            const slots = JSON.parse(chart.simaiDifficulties(request.chart));
            id = slots.find((slot) => slot.chart === selected)?.read_id;
        } else if (charts.length === 1) {
            // Single-chart formats can assign a new ID. Do not match an unselected second chart by accident.
            if (request.chart == null && info.charts.length > 1) {
                throw new Error("Select one difficulty for single-chart readback");
            }
            id = charts[0].id;
        }
        if (id == null || !charts.some((item) => item.id === id)) {
            throw new Error("The selected difficulty was not exported");
        }
        const compare = (kind) => JSON.parse(chart.compareTiming(decoded, kind, selected, id));
        const timing = compare(field);
        const result = {
            ok: true, chart: selected, writtenChart: id, field, timing,
            diagnostics: JSON.parse(decoded.diagnostics()),
            validation: JSON.parse(decoded.validate()),
        };
        // Both original playfields survive an unmodified URC export. Switch them without writing the file again.
        if (plan.native && !plan.target && original.ring && original.lines) {
            const other = field === "ring" ? "lines" : "ring";
            result.timings = { [field]: timing, [other]: compare(other) };
        }
        return { decoded, result };
    } catch (error) {
        decoded?.free();
        return { result: { ok: false, error: errorMessage(error) } };
    }
}

// Return ownership of the converted and decoded charts to the caller. The original is always borrowed.
function write({ source, info, readDiagnostics }, request) {
    const damaged = blockingResource(request.to, readDiagnostics);
    if (damaged) {
        const path = damaged.location?.path ?? damaged.message;
        throw new Error(`Cannot read packaged resource: ${path}. Select the package with a replacement file.`);
    }
    if (request.pezFormat != null && request.to !== "pez") throw new Error("pezFormat requires a pez package");
    if (request.keepSource && !["pez", "adx"].includes(request.to)) {
        throw new Error("keepSource requires a pez or adx package");
    }
    const plan = describe(request.to, request.target);
    let selected = request.chart;
    if (selected == null && !plan.multiple) {
        // Conversion can supply the target playfield from either source. Without it, follow the writer.
        selected = info.charts.find((item) => request.target ? item.lines || item.ring : item[plan.target])?.id;
    }
    let conversion, converted, written, reports, preview;
    try {
        if (request.target) {
            conversion = source.convert(request.target, JSON.stringify(request.options ?? {}), selected);
            converted = conversion.takeChart();
        }
        const chart = converted ?? source;
        if (request.to === "urc-archive") {
            written = chart.pack(selected);
        } else if (request.keepSource) {
            written = chart.exportWithSource(request.to, source, selected, request.pezFormat);
        } else {
            written = chart.export(request.to, selected, request.pezFormat);
        }
        const writeDiagnostics = JSON.parse(written.diagnostics);
        const answer = { ok: true, info, readDiagnostics, writeDiagnostics };
        if (conversion) {
            const diagnostics = JSON.stringify(readDiagnostics.concat(writeDiagnostics));
            reports = conversion.reportFiles(request.name ?? "chart", diagnostics);
            answer.report = JSON.parse(reports.json);
            answer.reportHtml = reports.html;
        }
        if (request.readback) {
            preview = readback(chart, info, written, request);
            answer.readback = preview.result;
        }
        answer.bytes = written.takeBytes();
        return { answer, converted, selected, decoded: preview?.decoded };
    } catch (error) {
        preview?.decoded?.free();
        converted?.free();
        throw error;
    } finally {
        reports?.free();
        written?.free();
        conversion?.free();
    }
}

/** Runs one request with the initialized `urg` module and returns the answer. Never throws. */
export function handle(urg, request) {
    let input;
    try {
        input = read(urg, request);
        const { answer, converted, decoded } = write(input, request);
        decoded?.free();
        converted?.free();
        return answer;
    } catch (error) {
        return failure(error);
    } finally {
        input?.source.free();
    }
}

function inspect(source, chart, field) {
    const notes = source.notes(chart, field);
    try {
        // Bound the bucket count even for charts with very distant notes.
        const duration = Math.max(1, notes.end ?? 0);
        const media = JSON.parse(source.mediaPaths(chart));
        return { duration, count: notes.count, density: notes.density(duration / 100), media };
    } finally {
        notes.free();
    }
}

// Keep at most one scene per side. A scene failure must not prevent a successful export.
function preview() {
    let scene, id, field;
    const clear = () => {
        scene?.free();
        scene = undefined;
    };
    const frame = (chart, chartId, playfield, at) => {
        try {
            if (!scene || id !== chartId || field !== playfield) {
                clear();
                id = chartId;
                field = playfield;
                scene = field === "ring" ? chart.ringScene(id) : chart.lineScene(id);
            }
            return { field, svg: field === "ring" ? scene.svg(at, 720) : scene.svg(at) };
        } catch (error) {
            return { field: playfield, error: errorMessage(error) };
        }
    };
    return { frame, clear };
}

/** Keeps a parsed document and its last converted playfield in one worker. Call close() before discarding it. */
export function createSession(urg) {
    let input, output;
    const before = preview();
    const after = preview();
    const encoded = preview();
    const discard = () => {
        after.clear();
        encoded.clear();
        output?.decoded?.free();
        output?.converted?.free();
        output = undefined;
    };
    const close = () => {
        discard();
        before.clear();
        input?.source.free();
        input = undefined;
    };
    const run = (request) => {
        try {
            if (!request.op) return handle(urg, request);
            if (request.op === "close") {
                close();
                return { ok: true };
            }
            if (request.op === "open") {
                close();
                try {
                    input = read(urg, request);
                    const { info, readDiagnostics, source } = input;
                    const files = JSON.parse(source.files());
                    const validation = JSON.parse(source.validate());
                    return { ok: true, info, readDiagnostics, files, validation, version: urg.version() };
                } catch (error) {
                    close();
                    throw error;
                }
            }
            if (!input) throw new Error("Open a chart first");
            if (request.op === "discard") {
                discard();
                return { ok: true };
            }
            if (request.op === "inspect") {
                return { ok: true, ...inspect(input.source, request.chart, request.field) };
            }
            if (request.op === "music") {
                const { music } = JSON.parse(input.source.mediaPaths(request.chart));
                const bytes = music == null ? undefined : input.source.fileBytes(music);
                if (!bytes) throw new Error("No music loaded for this difficulty");
                return { ok: true, path: music, bytes };
            }
            if (request.op === "convert") {
                discard();
                const { answer, converted, selected, decoded } = write(input, request);
                const { chart: checked, field, writtenChart } = answer.readback ?? {};
                output = {
                    converted, decoded, target: request.target, chart: selected, checked, field, writtenChart,
                    switchable: Boolean(answer.readback?.timings),
                };
                return answer;
            }
            if (request.op !== "frame") throw new Error(`Unknown operation: ${request.op}`);
            const { chart, at } = request;
            if (!Number.isFinite(at)) throw new Error("Expected a finite time in seconds");
            const charts = input.info.charts;
            const selected = chart == null ? charts[0] : charts.find((item) => item.id === chart);
            if (!selected) throw new Error("No matching chart");
            const field = request.from ?? (selected.ring ? "ring" : "lines");
            if (!["ring", "lines"].includes(field)) throw new Error(`Unknown playfield: ${field}`);
            const view = request.view ?? "conversion";
            if (!["conversion", "export", "encoding"].includes(view)) throw new Error("Unknown comparison view");
            if (view !== "conversion") {
                if (!output?.decoded || output.checked !== selected.id) {
                    throw new Error("No exported preview for this difficulty");
                }
                const target = output.switchable ? request.from ?? output.field : output.field;
                const left = view === "encoding"
                    ? after.frame(output.converted ?? input.source, selected.id, target, at)
                    : before.frame(input.source, selected.id, field, at);
                const right = encoded.frame(output.decoded, output.writtenChart, target, at);
                return { ok: true, left, right };
            }
            const left = before.frame(input.source, selected.id, field, at);
            // A single-chart export cannot be used to preview a different difficulty.
            if (!output || (output.chart != null && output.chart !== selected.id)) return { ok: true, left };
            const right = output.converted ? after.frame(output.converted, selected.id, output.target, at) : left;
            return { ok: true, left, right };
        } catch (error) {
            return failure(error);
        }
    };
    return { run, close };
}

/** The file name extension for each format a request can write. */
export const EXTENSIONS = {
    "urc": "urc.json",
    "urc-archive": "urc",
    "simai": "txt",
    "ma2": "ma2",
    "rpe": "json",
    "pec": "pec",
    "pgr": "json",
    "pbc": "pbc",
    "pez": "pez",
    "adx": "adx",
};
