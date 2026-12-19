// The work of the example converter, kept apart from the Web Worker so that Node.js can test it with the bindings
// built by `wasm-bindgen --target nodejs`. `urg` is the module that `wasm-bindgen` generated, already initialized.
//
// A request is a plain object that `postMessage` can copy:
//
//     {
//         bytes: Uint8Array,          // the chart file or package
//         format: "simai",            // optional; detected when missing
//         chart: "expert",           // optional; chart ID to export when the target holds one chart
//         level: "Song",              // optional; picks a level in an AstroDX package
//         files: { "track.mp3": Uint8Array },  // optional; resource files picked next to a chart file
//         target: "lines",            // optional; "ring" or "lines" converts the playfield first
//         options: { strategy: "gameplay" },   // optional conversion options
//         to: "pez",                  // the format to write, or "urc-archive" for a .urc file
//         pezFormat: "pbc",           // optional; when to is "pez", use "rpe" (default), "pec", "pgr" or "pbc"
//         keepSource: true,           // optional; stores the chart before conversion in a pez or adx package
//         name: "song.adx",           // optional; shown in the title of the conversion report
//     }
//
// The answer is `{ ok: true, bytes, info, readDiagnostics, writeDiagnostics, report, reportHtml }`, with `report`
// and `reportHtml` only when the playfield was converted, or `{ ok: false, error }`. `bytes` is a Uint8Array that
// the worker can transfer instead of copying.

/** Runs one request with the initialized `urg` module and returns the answer. Never throws. */
export function handle(urg, request) {
    const owned = [];
    const keep = (object) => {
        owned.push(object);
        return object;
    };
    try {
        const source = keep(urg.Chart.read(request.bytes, request.format ?? undefined, request.level ?? undefined));
        for (const [path, bytes] of Object.entries(request.files ?? {})) {
            source.setFile(path, bytes);
        }
        const answer = {
            ok: true,
            info: JSON.parse(source.info()),
            readDiagnostics: JSON.parse(source.diagnostics()),
        };
        let chart = source;
        let conversion;
        if (request.target) {
            conversion = keep(source.convert(request.target, JSON.stringify(request.options ?? {})));
            chart = keep(conversion.takeChart());
        }
        if (request.pezFormat != null && request.to !== "pez") {
            throw new Error("pezFormat requires a pez package");
        }
        if (request.keepSource && !["pez", "adx"].includes(request.to)) {
            throw new Error("keepSource requires a pez or adx package");
        }
        let written;
        if (request.to === "urc-archive") {
            written = keep(chart.pack());
        } else if (request.keepSource) {
            written = keep(chart.exportWithSource(request.to, source, request.chart, request.pezFormat));
        } else {
            written = keep(chart.export(request.to, request.chart, request.pezFormat));
        }
        answer.bytes = written.bytes;
        answer.writeDiagnostics = JSON.parse(written.diagnostics);
        if (conversion) {
            const diagnostics = JSON.stringify(answer.readDiagnostics.concat(answer.writeDiagnostics));
            const files = keep(conversion.reportFiles(request.name ?? "chart", diagnostics));
            answer.report = JSON.parse(files.json);
            answer.reportHtml = files.html;
        }
        return answer;
    } catch (error) {
        return { ok: false, error: String(error?.message ?? error) };
    } finally {
        // Objects made by wasm-bindgen hold memory inside WebAssembly until they are freed.
        for (const object of owned) {
            object.free();
        }
    }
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
