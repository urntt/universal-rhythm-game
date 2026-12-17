// Runs the JavaScript API built by `wasm-bindgen --target nodejs` on the samples. CI runs it after building the
// library:
//
//     node crates/wasm/tests/smoke.mjs <folder with urg_wasm.js> <tests/samples>
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";

const [pkg, samples] = process.argv.slice(2).map((path) => resolve(path));
const urg = createRequire(import.meta.url)(join(pkg, "urg_wasm.js"));

const simai = readFileSync(join(samples, "simai/features/maidata.txt"));
const rpe = readFileSync(join(samples, "rpe/features/chart.json"));
const pec = readFileSync(join(samples, "pec/features/chart.pec"));
const pgr = readFileSync(join(samples, "pgr/features/chart.json"));

assert.match(urg.version(), /^\d+\.\d+\.\d+/);
assert.equal(urg.detectFormat(simai), "simai");
assert.equal(urg.detectFormat(rpe), "rpe");
assert.equal(urg.detectFormat(pec), "pec");
assert.equal(urg.Chart.read(pec).format, "pec");
assert.equal(urg.detectFormat(pgr), "pgr");
assert.equal(urg.detectFormat(new TextEncoder().encode("hello")), undefined);

const chart = urg.Chart.read(simai);
assert.equal(chart.format, "simai");
assert.ok(Array.isArray(JSON.parse(chart.diagnostics())));
assert.ok(Array.isArray(JSON.parse(chart.validate())));
const document = JSON.parse(chart.toUrcJson());
assert.equal(document.format, "urc");

const conversion = chart.convert("lines", JSON.stringify({ flicks: "tap" }));
const report = JSON.parse(conversion.report);
assert.ok(report.summary.source_objects > 0);
const page = conversion.reportHtml("<maidata>.txt");
assert.match(page, /^<!DOCTYPE html>/);
assert.match(page, /<title>Conversion report: &lt;maidata&gt;\.txt<\/title>/);
const lines = conversion.takeChart();
assert.throws(() => conversion.takeChart(), /already taken/);
assert.equal(lines.format, "urc");

const exported = lines.export("rpe");
assert.ok(exported.bytes instanceof Uint8Array && exported.bytes.length > 0);
assert.equal(urg.detectFormat(exported.bytes), "rpe");
assert.ok(Array.isArray(JSON.parse(exported.diagnostics)));

assert.throws(() => chart.convert("lines", JSON.stringify({ strategy: "strict" })), /strict|exact/i);
assert.throws(() => chart.export("osu"), /unknown format/);
assert.throws(() => urg.Chart.read(new TextEncoder().encode("hello")), /cannot tell/);
// Only charts read from packages have a package folder and levels; the Rust tests read the packages themselves.
assert.equal(chart.packageRoot, undefined);
assert.deepEqual(JSON.parse(chart.levels()), []);
assert.throws(() => urg.Chart.read(simai, undefined, "Song"), /AstroDX package/);
assert.throws(() => chart.export("pez"), /read only/);

const again = urg.Chart.read(simai);
assert.equal(JSON.parse(chart.diff(again)).entries.length, 0);
assert.equal(chart.diffText(again), "No differences.");
const differences = JSON.parse(chart.diff(lines));
assert.ok(differences.summary.added > 0);
assert.match(chart.diffText(lines), /added, \d+ removed, \d+ changed\.$/);

const back = urg.Chart.read(rpe, "rpe").convert("ring").takeChart().export("simai");
assert.equal(urg.detectFormat(back.bytes), "simai");

console.log("urg-wasm smoke test passed");
