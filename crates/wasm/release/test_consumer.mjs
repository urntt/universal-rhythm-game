// Run inside an empty consumer project, once per entry point so that each initializes its own module.
import assert from "node:assert/strict";
import { readFile, rename } from "node:fs/promises";

const node = process.argv[2] === "node";
const manifest = JSON.parse(await readFile(new URL(import.meta.resolve("urg-wasm/package.json")), "utf8"));
assert.equal(manifest.private, true);
assert.equal(manifest.scripts, undefined);
assert.equal(manifest.dependencies, undefined);
const wasm = new URL(import.meta.resolve("urg-wasm/urg_wasm_bg.wasm"));
let requests = 0;
globalThis.fetch = async (url) => {
    assert.ok(!node, "Node must load the local file directly");
    assert.equal(url.href, wasm.href);
    requests++;
    return new Response(await readFile(wasm), { headers: { "Content-Type": "application/wasm" } });
};
const web = await import("urg-wasm");
const library = node ? await import("urg-wasm/node") : web;
assert.equal(library.Chart, web.Chart);
if (node) {
    // Move only this throwaway installation's own copy. A failed first read must not poison future attempts.
    const moved = new URL("temporarily-missing.wasm", wasm);
    await rename(wasm, moved);
    try {
        await assert.rejects(library.default(), { code: "ENOENT" });
    } finally {
        await rename(moved, wasm);
    }
    assert.equal(library.default(), library.default());
}
const first = await library.default();
assert.equal(await library.default(), first);
assert.equal(library.version(), manifest.version);
const source = new TextEncoder().encode("&inote_4=(120){4}1,2,3,E");
assert.equal(library.detectFormat(source), "simai");
const owned = [];
function own(object) {
    owned.push(object);
    return object;
}
try {
    const chart = own(library.Chart.read(source));
    const conversion = own(chart.convert("lines"));
    const mapped = own(conversion.takeChart());
    const result = own(mapped.export("rpe"));
    const preview = own(result.preview());
    const bytes = result.takeBytes();
    const restored = own(library.Chart.readAsWritten(bytes, "rpe"));
    assert.deepEqual(JSON.parse(preview.info()), JSON.parse(restored.info()));
    const timing = JSON.parse(mapped.compareTiming(restored, "lines"));
    assert.equal(timing.before.judged, 3);
    assert.equal(timing.after.judged, 3);
    assert.equal(timing.starts.delta_seconds, 0);
    assert.equal(timing.ends.delta_seconds, 0);
    const notes = own(restored.notes(undefined, "lines"));
    assert.equal(notes.count, 3);
    assert.equal(requests, node ? 0 : 1);
    console.log(node ? "Node" : "Web", library.version(), chart.format, "->", restored.format, bytes.length);
} finally {
    for (const object of owned.reverse()) object.free();
}
