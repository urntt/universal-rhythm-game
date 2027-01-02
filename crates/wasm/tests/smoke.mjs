// Runs the JavaScript API built by `wasm-bindgen --target nodejs` on the samples. CI runs it after building the
// library:
//
//     node crates/wasm/tests/smoke.mjs <folder with urg_wasm.js> <tests/samples>
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";

import { handle } from "../examples/worker/convert.mjs";
import { checkWorker } from "./worker.mjs";

const [pkg, samples] = process.argv.slice(2).map((path) => resolve(path));
const urg = createRequire(import.meta.url)(join(pkg, "urg_wasm.js"));

const simai = readFileSync(join(samples, "simai/features/maidata.txt"));
const rpe = readFileSync(join(samples, "rpe/features/chart.json"));
const pec = readFileSync(join(samples, "pec/features/chart.pec"));
const pgr = readFileSync(join(samples, "pgr/features/chart.json"));

assert.match(urg.version(), /^\d+\.\d+\.\d+/);
assert.equal(urg.detectFormat(simai), "simai");
assert.equal(urg.detectFormat(rpe), "rpe");
{
    const chart = urg.Chart.read(rpe);
    const scene = chart.lineScene();
    const frame = JSON.parse(scene.frame(0));
    assert.deepEqual(frame.lines.map((line) => line.opacity), [1, 0]);
    assert.ok(frame.notes.some((note) => note.line === 2 && note.opacity > 0));
    scene.free();
    chart.free();
}
assert.equal(urg.detectFormat(pec), "pec");
const pecChart = urg.Chart.read(pec);
assert.equal(pecChart.format, "pec");
pecChart.free();
assert.equal(urg.detectFormat(pgr), "pgr");
assert.equal(urg.detectFormat(new TextEncoder().encode("hello")), undefined);

const chart = urg.Chart.read(simai);
assert.equal(chart.format, "simai");
assert.ok(Array.isArray(JSON.parse(chart.diagnostics())));
assert.ok(Array.isArray(JSON.parse(chart.validate())));
const info = JSON.parse(chart.info());
assert.equal(info.source_format, "simai");
assert.ok(info.charts.length > 0 && info.charts.every((entry) => entry.ring));
assert.ok(info.charts.every((entry) => /^[0-9a-f]{64}$/.test(entry.content_hash)));
const document = JSON.parse(chart.toUrcJson());
assert.equal(document.format, "urc");

// Newer URC fields follow the original objects through a web edit, undo and ZIP round trip.
{
    const newer = structuredClone(document);
    newer.version = "0.7";
    const first = newer.charts[0].ring.notes[0];
    first.trail = { duration: "1/2", enabled: false };
    const future = urg.Chart.read(new TextEncoder().encode(JSON.stringify(newer)));
    assert.match(future.diagnostics(), /urc\.unknown_field/);
    future.edit("Remove", JSON.stringify([{ edit: "remove_ring_note", chart: newer.charts[0].id, id: first.id }]));
    assert.equal(JSON.parse(future.toUrcJson()).charts[0].ring.notes[0].trail, undefined);
    assert.equal(future.undo(), "Remove");
    const packed = future.pack();
    const restored = urg.Chart.read(packed.bytes);
    assert.deepEqual(JSON.parse(restored.toUrcJson()), newer);
    restored.free();
    packed.free();
    future.free();
}

const conversion = chart.convert("lines", JSON.stringify({ flicks: "tap" }));
const report = JSON.parse(conversion.report);
assert.ok(report.summary.source_objects > 0);
const page = conversion.reportHtml("<maidata>.txt");
assert.match(page, /^<!DOCTYPE html>/);
assert.match(page, /<title>Conversion report: &lt;maidata&gt;\.txt<\/title>/);
const sourceKeys = conversion.sourceKeys();
assert.ok(JSON.parse(sourceKeys).every((note) => note.zone === null || (note.zone >= 0 && note.zone < 8)));
const slidePaths = JSON.parse(conversion.slidePoints());
const scorePlan = conversion.scorePlan();
assert.equal(JSON.parse(scorePlan).paths.length, slidePaths.length);
assert.ok(slidePaths.length > 0 && slidePaths.every((path) => path.track >= 0 && path.points.length > 0));
const lines = conversion.takeChart();
assert.throws(() => conversion.takeChart(), /already taken/);
assert.throws(() => conversion.sourceKeys(), /already taken/);
const keyed = lines.keyJudge(1, undefined, 8, sourceKeys);
assert.equal(keyed.zoneCount, 8);
keyed.free();
assert.throws(() => lines.keyJudge(1, undefined, undefined, "{"), /note zones/);
const sliding = lines.keyJudge(1);
sliding.finish();
for (const path of slidePaths) {
    assert.equal(sliding.slideGrade(JSON.stringify(path.points)), "miss");
    assert.equal(sliding.slideShare(JSON.stringify(path.points), 2), 0);
}
assert.throws(() => sliding.slideGrade("{"), /check points/);
const sourceScore = JSON.parse(sliding.sourceScore(chart, scorePlan));
assert.equal(sourceScore.achievement, 0);
assert.ok(sourceScore.unplayed >= 0);
assert.equal(JSON.parse(sliding.sourceScore(chart, scorePlan, 2)).max_combo, 0);
assert.throws(() => sliding.sourceScore(chart, "{"), /score plan/);
assert.deepEqual(Array.from(urg.checkPointWeights(4, 2)), [2, 1, 1, 2]);
sliding.free();
const touching = lines.touchJudge(1, undefined, undefined, JSON.stringify({ flick: true }));
touching.replay(touching.autoTouches());
touching.finish();
for (const path of slidePaths) {
    assert.equal(touching.slideGrade(JSON.stringify(path.points)), "critical_perfect");
    assert.equal(touching.slideShare(JSON.stringify(path.points)), 1);
}
assert.ok(JSON.parse(touching.sourceScore(chart, scorePlan)).achievement > 100);
const strictTouch = lines.touchJudge(1, undefined, 0.5);
strictTouch.replay(touching.touches());
strictTouch.finish();
assert.equal(JSON.parse(touching.compareWith(strictTouch)).worse, 0);
assert.throws(() => lines.touchJudge(1, undefined, undefined, "{"), /auto/);
strictTouch.free();
touching.free();
const scene = lines.lineScene();
const autoFrame = JSON.parse(scene.frame(0));
assert.equal(autoFrame.lines.length, JSON.parse(lines.linePoses(0)).length);
assert.ok(autoFrame.lines.length > 0 && autoFrame.notes.length > 0);
assert.ok(autoFrame.lines.every((line) => line.opacity >= 0 && line.opacity <= 1));
assert.ok(autoFrame.lines.every((line) => line.length === 4000), "converted charts draw lines at RPE's length");
assert.ok(autoFrame.notes.every((note) => note.opacity > 0 && note.opacity <= 1 && note.width > 0));
assert.ok(autoFrame.notes.every((note) => note.height_scale === 1), "notes keep their height without noteUniformScale");
assert.ok(autoFrame.notes.every((note) => typeof note.is_each === "boolean"));
assert.ok(autoFrame.notes.every((note) => note.tint === null));
assert.deepEqual(JSON.parse(scene.frame(0, "{}")).lines, autoFrame.lines);
assert.throws(() => scene.frame(Number.NaN), /time to draw/);
assert.throws(() => scene.frame(0, "["), /notes played/);
const autoEffects = Array.from({ length: 100 }, (_, step) => JSON.parse(scene.effects(step * 0.1, 1))).flat();
assert.ok(autoEffects.length > 0);
assert.ok(autoEffects.every((effect) => effect.progress >= 0 && effect.progress < 1 && effect.is_perfect));
const [firstHit] = autoEffects;
const hitEffects = JSON.parse(scene.effects(0, 1, JSON.stringify([{ id: firstHit.id, is_perfect: false, from: 0 }])));
assert.equal(hitEffects.length, 1);
assert.equal(hitEffects[0].is_perfect, false);
assert.throws(() => scene.effects(0, 0), /rate/);
assert.ok(scene.svg(1).startsWith("<svg "));
assert.throws(() => scene.svg(Number.NaN), /time to draw/);
assert.throws(() => scene.effects(0, 1, "{"), /hits/);
assert.throws(() => chart.lineScene(), /no judgment lines/);
const hiddenLines = lines.lineScene(undefined, JSON.stringify([{ mod: "hide_lines" }, { mod: "note_size", scale: 2 }]));
const hiddenFrame = JSON.parse(hiddenLines.frame(0));
assert.ok(hiddenFrame.lines.every((line) => line.opacity === 0));
assert.equal(hiddenFrame.notes.length, autoFrame.notes.length);
assert.ok(hiddenFrame.notes.every((note, index) => Math.abs(note.width - 2 * autoFrame.notes[index].width) < 1e-6));
assert.throws(() => lines.lineScene(undefined, "{"), /mods/i);
hiddenLines.free();
scene.free();
const ringScene = chart.ringScene(undefined, '{"tap_speed": 8}');
const ringFrames = [0.5, 1, 2, 4, 8].map((at) => JSON.parse(ringScene.frame(at)).notes);
assert.ok(ringFrames.some((notes) => notes.length > 0));
for (const note of ringFrames.flat()) {
    assert.ok(["tap", "hold", "touch", "slide_path", "slide_star"].includes(note.part), note.part);
    assert.ok(note.part !== "slide_star" || [null, "counterclockwise", "clockwise"].includes(note.fan));
    assert.ok(note.opacity > 0 && note.opacity <= 1 && Number.isFinite(note.x) && Number.isFinite(note.y));
}
for (const note of ringFrames.flat().filter((note) => note.part === "slide_path")) {
    assert.ok(note.passed >= 0 && note.passed <= 1 && note.passed === note.progress);
}
assert.throws(() => ringScene.frame(1, "{}", "[{}]"), /slide paths passed/);
assert.ok(ringScene.svg(1, 540).startsWith('<svg xmlns="http://www.w3.org/2000/svg" viewBox="-270 -270 540 540"'));
assert.throws(() => ringScene.svg(1, 0), /picture size/);
assert.throws(() => ringScene.svg(Number.NaN, 540), /time to draw/);
assert.throws(() => chart.ringScene(undefined, '{"speed": 1}'), /ring drawing settings/);
const trackless = chart.ringScene(undefined, '{"tap_speed": 8}', JSON.stringify([{ mod: "hide_slide_tracks" }]));
const tracklessFrames = [0.5, 1, 2, 4, 8].map((at) => JSON.parse(trackless.frame(at)).notes);
assert.ok(tracklessFrames.flat().every((note) => note.part !== "slide_path"));
assert.deepEqual(
    tracklessFrames.map((notes) => notes.length),
    ringFrames.map((notes) => notes.filter((note) => note.part !== "slide_path").length),
);
assert.throws(() => chart.ringScene(undefined, undefined, '[{"mod": "note_size", "scale": 0}]'), /above zero/);
trackless.free();
ringScene.free();
const tracing = chart.ringJudge(1, "keys", "keys");
const untraced = JSON.parse(tracing.pathsPassed());
assert.ok(untraced.length > 0 && untraced.every((path) => path.passed === 0 && Number.isInteger(path.track)));
tracing.free();
assert.equal(lines.format, "urc");

const exported = lines.export("rpe");
assert.ok(exported.bytes instanceof Uint8Array && exported.bytes.length > 0);
assert.equal(urg.detectFormat(exported.bytes), "rpe");
assert.ok(Array.isArray(JSON.parse(exported.diagnostics)));
exported.free();

assert.throws(() => chart.convert("lines", JSON.stringify({ strategy: "strict" })), /strict|exact/i);
assert.throws(() => chart.export("osu"), /unknown format/);
assert.throws(() => urg.Chart.read(new TextEncoder().encode("hello")), /cannot tell/);
// Only charts read from packages have a package folder and levels; the Rust tests read the packages themselves.
assert.equal(chart.packageRoot, undefined);
assert.deepEqual(JSON.parse(chart.levels()), []);
assert.throws(() => urg.Chart.read(simai, undefined, "Song"), /AstroDX package/);

// Packages carry the resource files the chart holds, also through a conversion.
const silent = urg.Chart.read(simai);
assert.equal(silent.fileBytes("bg.png"), undefined);
silent.setFile("bg.png", new Uint8Array());
assert.deepEqual(silent.fileBytes("bg.png"), new Uint8Array());
assert.equal(silent.removeFile("bg.png"), true);
assert.equal(silent.fileBytes("bg.png"), undefined);
assert.throws(() => silent.mediaPaths("nope"), /no chart/);
silent.free();
const song = urg.Chart.read(simai);
song.setFile("track.ogg", new TextEncoder().encode("audio"));
assert.deepEqual(JSON.parse(song.files()), ["track.ogg"]);
assert.throws(() => song.setFile("notes.txt", new Uint8Array()), /no resource uses/);
const adx = song.export("adx");
assert.equal(urg.detectFormat(adx.bytes), "adx");
const level = urg.Chart.read(adx.bytes);
assert.deepEqual(JSON.parse(level.files()), ["track.ogg"]);
const remap = level.convert("lines");
const convertedLines = remap.takeChart();
remap.free();
const pez = convertedLines.export("pez");
assert.equal(urg.detectFormat(pez.bytes), "pez");
const reloadedPez = urg.Chart.read(pez.bytes);
assert.deepEqual(JSON.parse(reloadedPez.files()), ["track.ogg"]);
reloadedPez.free();
pez.free();
const kept = convertedLines.exportWithSource("pez", level);
const restored = urg.Chart.read(kept.bytes);
assert.match(restored.diagnostics(), /urc\.source\.restored/);
restored.free();
kept.free();
assert.throws(() => level.exportWithSource("rpe", level), /only pez and adx/);

const bothFields = convertedLines.notes();
const ringOnly = convertedLines.notes(undefined, "ring");
const linesOnly = convertedLines.notes(undefined, "lines");
assert.equal(bothFields.count, ringOnly.count + linesOnly.count);
assert.ok(ringOnly.count && linesOnly.count);
assert.throws(() => level.notes(undefined, "lines"), /lines/);
assert.throws(() => level.notes(undefined, "other"), /other/);
for (const index of [bothFields, ringOnly, linesOnly]) index.free();
for (const format of ["rpe", "pec", "pgr", "pbc"]) {
    const encoded = convertedLines.export("pez", undefined, format);
    const imported = urg.Chart.read(encoded.bytes);
    encoded.free();
    assert.deepEqual(JSON.parse(imported.files()), ["track.ogg"]);
    const original = convertedLines.exportWithSource("pez", level, undefined, format);
    const originalChart = urg.Chart.read(original.bytes);
    assert.match(originalChart.diagnostics(), /urc\.source\.restored/);
    originalChart.free();
    const target = urg.Chart.readAsWritten(original.bytes);
    assert.deepEqual(JSON.parse(target.info()), JSON.parse(imported.info()));
    assert.deepEqual(JSON.parse(target.files()), ["track.ogg"]);
    assert.doesNotMatch(target.diagnostics(), /urc\.source\./);
    const preview = urg.Chart.readAsWritten(original.bytes, "pez", undefined, false);
    assert.equal(preview.info(), target.info());
    const roundTrip = JSON.parse(convertedLines.compareTiming(preview, "lines"));
    assert.equal(roundTrip.before.judged, roundTrip.after.judged);
    // This fixture fits all four encodings. PBC rounds event times to milliseconds.
    for (const peak of [roundTrip.starts, roundTrip.ends]) {
        assert.ok(Math.abs(peak.delta_seconds) <= 0.0005 + 1e-9, format);
    }
    const comparison = JSON.parse(target.compareTiming(preview, "lines"));
    assert.ok(comparison.before.judged > 0);
    assert.deepEqual(comparison.after, comparison.before);
    assert.equal(comparison.starts.delta_seconds, 0);
    assert.equal(comparison.ends.delta_seconds, 0);
    assert.throws(() => target.compareTiming(preview, "ring"), /ring/);
    assert.throws(() => target.compareTiming(preview, "other"), /other/);
    assert.throws(() => target.compareTiming(preview, "lines", undefined, "invalid"), /no chart/);
    assert.deepEqual(JSON.parse(preview.files()), []);
    assert.throws(() => urg.Chart.readAsWritten(original.bytes, "other"), /format/);
    preview.free();
    const direct = original.preview();
    assert.equal(direct.info(), target.info());
    assert.deepEqual(JSON.parse(direct.files()), []);
    const originalBytes = original.bytes;
    assert.deepEqual(original.takeBytes(), originalBytes);
    assert.equal(original.bytes.length, 0);
    assert.equal(original.takeBytes().length, 0);
    assert.throws(() => original.preview(), /no bytes/);
    direct.free();
    original.free();
    target.free();
    imported.free();
}
assert.throws(() => convertedLines.export("pez", undefined, "simai"), /unknown pezFormat/);
assert.throws(() => convertedLines.export("pbc", undefined, "pbc"), /pezFormat requires/);
convertedLines.free();

const slots = JSON.parse(level.simaiDifficulties());
assert.ok(slots.length > 0);
const adxPreview = adx.preview();
const all = JSON.parse(adxPreview.info()).charts;
adxPreview.free();
adx.free();
assert.deepEqual(slots.map((slot) => slot.read_id), all.map((chart) => chart.id));
assert.deepEqual(JSON.parse(level.simaiDifficulties(slots[0].chart)), [slots[0]]);
assert.throws(() => level.simaiDifficulties("invalid"));
const onlyLines = urg.Chart.read(rpe);
assert.throws(() => onlyLines.simaiDifficulties());
onlyLines.free();
const packed = level.pack();
level.free();
assert.deepEqual(JSON.parse(packed.diagnostics), []);
const packedPreview = packed.preview();
assert.deepEqual(JSON.parse(packedPreview.files()), []);
const readPacked = urg.Chart.read(packed.bytes);
assert.equal(packedPreview.info(), readPacked.info());
assert.deepEqual(JSON.parse(readPacked.files()), ["track.ogg"]);
readPacked.free();
packedPreview.free();
packed.free();

// Two IDs sharing a file cannot silently re-embed a resource marked as an external reference.
{
    const input = structuredClone(document);
    input.resources = ["audio", "shared"].map((id) => ({ id, kind: "music", path: "song.ogg" }));
    const shared = urg.Chart.read(new TextEncoder().encode(JSON.stringify(input)));
    shared.setFile("song.ogg", new TextEncoder().encode("audio"));
    const choices = JSON.stringify({ shared: "reference" });
    const plan = JSON.parse(shared.planBundle(choices, false));
    assert.deepEqual(plan.placements, { audio: "reference", shared: "reference" });
    const archive = shared.packPlanned(choices, false);
    assert.match(archive.diagnostics, /urc\.pack\.shared_reference/);
    const reopened = urg.Chart.read(archive.bytes);
    assert.deepEqual(JSON.parse(reopened.files()), []);
    reopened.free();
    archive.free();
    shared.free();

    input.resources[1].path = "SONG.OGG";
    const clash = urg.Chart.read(new TextEncoder().encode(JSON.stringify(input)));
    assert.throws(() => clash.pack(), /would be the same file/);
    clash.free();
}
// A difficulty is copied within the document, or imported from another one with the files it uses.
const theirs = urg.Chart.read(simai);
theirs.setFile("track.ogg", new TextEncoder().encode("theirs"));
const theirFirst = JSON.parse(theirs.toUrcJson()).charts[0].id;
assert.equal(JSON.parse(song.copyChart("Copy", theirFirst, "copy")).chart, "copy");
const imported = JSON.parse(song.importChart("Import", theirs, theirFirst));
assert.equal(imported.chart, `${theirFirst}-2`);
assert.deepEqual(imported.files, [{ from: "track.ogg", to: `imported/${theirFirst}-2/track.ogg` }]);
assert.ok(JSON.parse(song.files()).includes(`imported/${theirFirst}-2/track.ogg`));
assert.throws(() => song.importChart("Import", theirs, "missing"), /no chart `missing`/);
theirs.free();
const single = song.extractChart(imported.chart);
assert.equal(JSON.parse(single.toUrcJson()).charts.length, 1);
assert.deepEqual(JSON.parse(single.files()), [`imported/${theirFirst}-2/track.ogg`]);
single.free();
song.undo();
song.undo();
assert.equal(song.removeFile("track.ogg"), true);
const withoutAudio = song.export("adx");
assert.match(withoutAudio.diagnostics, /wasm\.export\.missing_resource/);
withoutAudio.free();
const missing = JSON.parse(song.missingResources());
assert.equal(missing.find((resource) => resource.path === "track.ogg").fallback, "silent");
const keptOut = Object.fromEntries(missing.map((resource) => [resource.id, "reference"]));
const referencedFiles = song.packPlanned(JSON.stringify(keptOut), false);
assert.doesNotMatch(referencedFiles.diagnostics, /missing_resource/);
referencedFiles.free();
assert.equal(JSON.parse(song.planBundle(JSON.stringify(keptOut), false)).placements[missing[0].id], "reference");
song.free();

const again = urg.Chart.read(simai);
assert.equal(JSON.parse(chart.diff(again)).entries.length, 0);
assert.equal(chart.diffText(again), "No differences.");
const differences = JSON.parse(chart.diff(lines));
assert.ok(differences.summary.added > 0);
assert.match(chart.diffText(lines), /added, \d+ removed, \d+ changed\.$/);
lines.free();

// Edits are one undoable step each, and what is written follows them.
const edited = urg.Chart.read(simai);
const master = JSON.parse(edited.toUrcJson()).charts[0];
const first = master.ring.notes[0];
const removeFirst = JSON.stringify([{ edit: "remove_ring_note", chart: master.id, id: first.id }]);
assert.equal(edited.edit("Remove a note", removeFirst), "[]");
assert.equal(JSON.parse(edited.toUrcJson()).charts[0].ring.notes.length, master.ring.notes.length - 1);
assert.throws(() => edited.edit("Again", removeFirst), /no ring note/);
assert.throws(() => edited.edit("Bad", "[{}]"), /invalid edits/);
assert.deepEqual(JSON.parse(edited.history()), { undo: ["Remove a note"], redo: [] });
assert.equal(edited.undo(), "Remove a note");
assert.equal(edited.undo(), undefined);
assert.equal(JSON.parse(edited.diff(again)).entries.length, 0);
assert.equal(edited.redo(), "Remove a note");
assert.equal(edited.position(), 1);
assert.equal(edited.goTo(0), 0);
assert.equal(edited.goTo(5), 1);
assert.ok(edited.historySize() > 0);
const savedHistory = edited.saveHistory();
const reopened = urg.Chart.read(new TextEncoder().encode(edited.toUrcJson()));
reopened.restoreHistory(savedHistory);
assert.equal(reopened.undo(), "Remove a note");
assert.throws(() => reopened.restoreHistory(savedHistory), /document has changed/);
assert.throws(() => reopened.restoreHistory("5"), /invalid saved history/);
reopened.setHistoryLimits(0);
reopened.free();
edited.free();

// Mirrors and rotations are undoable steps too.
const turned = urg.Chart.read(simai);
assert.deepEqual(JSON.parse(turned.transform("Mirror", JSON.stringify({ kind: "mirror_left_right" }))), {
    raw_notes: 0,
});
assert.ok(JSON.parse(turned.diff(again)).entries.length > 0);
assert.equal(turned.undo(), "Mirror");
assert.throws(() => turned.transform("Bad", "{}"), /invalid transform/);
const firstNote = JSON.parse(turned.toUrcJson()).charts[0].ring.notes[0];
const turnOne = JSON.stringify({ kind: "rotate", steps: 1 });
assert.deepEqual(JSON.parse(turned.flip("Flip", JSON.stringify({ ring_notes: [firstNote.id] }), turnOne)), []);
assert.equal(turned.undo(), "Flip");
assert.throws(() => turned.flip("Bad", JSON.stringify({ lines: [7] }), turnOne), /no judgment line/);
const onlyFirst = JSON.stringify({ ring_notes: [firstNote.id] });
turned.moveSelection("Later", onlyFirst, "1/3");
assert.equal(turned.quantizeSelection("Snap", onlyFirst, 2), 1);
assert.equal(turned.undo(), "Snap");
assert.equal(turned.undo(), "Later");
assert.throws(() => turned.moveSelection("Early", onlyFirst, "-1"), /before the first beat/);
assert.throws(() => turned.moveSelection("Bad", onlyFirst, "x"), /invalid move offset/);
turned.deleteSelection("Delete", onlyFirst);
assert.equal(turned.undo(), "Delete");
assert.throws(() => turned.deleteSelection("Bad", onlyFirst, "{}"), /invalid followers choice/);
const boxed = urg.Chart.read(new TextEncoder().encode("&first=0\n&inote_5=(120){4}1,2h[2:1],3,E\n"));
const boxedIds = JSON.parse(boxed.toUrcJson()).charts[0].ring.notes.map((note) => note.id);
const held = JSON.parse(boxed.selectArea(JSON.stringify({ from: "3/2", to: "3", reach: "overlaps" })));
assert.deepEqual(held.ring_notes, [boxedIds[1], boxedIds[2]]);
assert.deepEqual(JSON.parse(boxed.selectArea(JSON.stringify({ from: "0", to: "1" }))).ring_notes, [boxedIds[0]]);
assert.throws(() => boxed.selectArea(JSON.stringify({ from: "2", to: "1" })), /before it starts/);
assert.throws(() => boxed.selectArea("{}"), /invalid selection area/);
const holds = JSON.parse(boxed.selectMatching(JSON.stringify({ ring_kinds: ["hold"] })));
assert.deepEqual(holds.ring_notes, [boxedIds[1]]);
const firstOnly = JSON.stringify({ ring_notes: [boxedIds[0]] });
assert.deepEqual(JSON.parse(boxed.selectMatching("{}", firstOnly)).ring_notes, [boxedIds[0]]);
assert.throws(() => boxed.selectMatching(JSON.stringify({ kinds: ["hold"] })), /invalid note filter/);
const clicked = JSON.stringify({ ring_notes: [boxedIds[1], boxedIds[0]] });
const toggled = JSON.parse(urg.combineSelections(JSON.stringify(held), clicked, "toggle"));
assert.deepEqual(toggled.ring_notes, [boxedIds[2], boxedIds[0]]);
assert.throws(() => urg.combineSelections("{}", "{}", "merge"), /unknown way to combine/);
boxed.stretchSelection("Denser", JSON.stringify({ ring_notes: boxedIds }), "0", "1/2");
const denser = JSON.parse(boxed.toUrcJson()).charts[0].ring.notes;
assert.deepEqual(denser.map((note) => note.beat), ["0", "1/2", "1"]);
assert.deepEqual(denser[1].duration, { fixed_tempo: { beats: "1", bpm: "120" } });
assert.equal(boxed.undo(), "Denser");
assert.throws(() => boxed.stretchSelection("Bad", "{}", "0", "0"), /more than 0/);
assert.throws(() => boxed.stretchSelection("Bad", "{}", "x", "1"), /invalid stretch anchor or factor/);
assert.equal(boxed.setLength("Holds", JSON.stringify({ ring_notes: boxedIds }), "1"), 3);
const lengthened = JSON.parse(boxed.toUrcJson()).charts[0].ring.notes;
assert.ok(lengthened.every((note) => note.type === "hold" && note.duration.beats === "1"));
assert.equal(boxed.undo(), "Holds");
assert.throws(() => boxed.setLength("Bad", "{}", "-1"), /cannot be negative/);
assert.throws(() => boxed.setLength("Bad", "{}", "x"), /invalid note length/);
const breaks = JSON.stringify({ ring: { is_break: true } });
assert.equal(boxed.changeProperties("Breaks", JSON.stringify({ ring_notes: boxedIds }), breaks), 3);
assert.ok(JSON.parse(boxed.toUrcJson()).charts[0].ring.notes.every((note) => note.modifiers.is_break));
assert.equal(boxed.undo(), "Breaks");
const badChange = (line) => () => boxed.changeProperties("Bad", "{}", JSON.stringify({ line }));
assert.throws(badChange({ colour: 1 }), /invalid property change/);
assert.throws(badChange({ alpha: 300 }), /alpha cannot be 300/);
boxed.free();
assert.equal(JSON.parse(turned.changeNotes("All touch", JSON.stringify({ kind: "all_touch" }))).raw_notes, 0);
assert.equal(turned.undo(), "All touch");
const simpler = urg.Chart.read(new TextEncoder().encode("&first=0\n&inote_5=(120){4}1-5[4:1]*-3[4:1],E\n"));
assert.equal(JSON.parse(simpler.changeNotes("Simplify", JSON.stringify({ kind: "simplify" }))).tracks_removed, 1);
simpler.free();
const randomized = JSON.parse(turned.randomize("Random", 5));
assert.deepEqual(randomized, JSON.parse(again.randomize("Random", 5)));
assert.equal(again.undo(), "Random");
assert.ok(randomized.transforms.length > 0);
assert.equal(turned.undo(), "Random");
const shuffled = JSON.parse(turned.shuffle("S-Random", 5));
assert.deepEqual(shuffled, JSON.parse(again.shuffle("S-Random", 5)));
again.free();
assert.equal(shuffled.raw_notes, 0);
assert.equal(turned.undo(), "S-Random");
assert.deepEqual(JSON.parse(turned.phraseShuffle("Phrases", 5)), { raw_notes: 0 });
assert.equal(turned.undo(), "Phrases");
assert.deepEqual(JSON.parse(turned.randomTypes("Random types", 6)), { raw_notes: 0 });
assert.equal(turned.undo(), "Random types");
turned.free();
const swaying = urg.Chart.read(rpe, "rpe");
assert.throws(
    () => swaying.transform("Turn", JSON.stringify({ kind: "rotate", steps: 2 })),
    /half a circle/,
);
assert.deepEqual(JSON.parse(swaying.lineSway("Sway", 3)), { raw_notes: 0 });
assert.equal(swaying.undo(), "Sway");
assert.deepEqual(JSON.parse(swaying.dynamicSpeed("Speed", 4)), { raw_notes: 0 });
assert.equal(swaying.undo(), "Speed");
swaying.free();

const posed = urg.Chart.read(rpe, "rpe");
assert.deepEqual(
    JSON.parse(posed.linePoses(0)).map((pose) => [pose.y, pose.judge_y]),
    [[-250, -250], [-150, -150]],
);
assert.throws(() => posed.linePoses(Number.NaN), /beat to pose/);
const looks = JSON.parse(posed.lineLooks(0));
assert.equal(looks.length, 2);
assert.ok(looks.every((look) => typeof look.alpha === "number" && "color" in look && "text" in look));
assert.deepEqual(JSON.parse(chart.lineLooks(0)), []);
assert.throws(() => posed.lineLooks(Number.NaN), /beat to pose/);
const scrolled = JSON.parse(posed.lineDistances(2));
assert.equal(scrolled.length, 2);
assert.ok(Math.abs(posed.lineBeatAt(0, scrolled[0], 0) - 2) < 1e-6);
assert.equal(posed.lineBeatAt(1, 10, 0), undefined);
assert.throws(() => posed.lineBeatAt(5, 10, 0), /no judgment line 5/);
const spot = JSON.parse(posed.lineSpotAt(40, -140, 0));
assert.deepEqual([spot.line, spot.position_x, spot.side, spot.beat], [1, 40, "above", null]);
assert.equal(JSON.parse(chart.lineSpotAt(0, 0, 0)), null);
{
    const lineNotes = () => JSON.parse(posed.toUrcJson()).charts[0].lines.lines.flatMap((line) => line.notes ?? []);
    const before = lineNotes();
    const picked = JSON.stringify({ line_notes: before.map((note) => note.id) });
    const right = JSON.stringify({ add: { position_x: 10 }, multiply: { speed: 2 } });
    assert.equal(posed.adjustNotes("Right", picked, right), before.length);
    lineNotes().forEach((note, i) => assert.equal(note.speed, before[i].speed * 2));
    assert.equal(posed.undo(), "Right");
    assert.throws(() => posed.adjustNotes("Bad", picked, '{"multiply": {"size": -1}}'), /0 or more/);
    assert.throws(() => posed.adjustNotes("Bad", picked, '{"add": {"speed": 1}}'), /invalid note adjustment/);
}
const speedTrack = JSON.stringify({ line: JSON.parse(posed.linePoses(0))[0].id, property: "speed" });
posed.editKeyframe("Split", speedTrack, JSON.stringify({ action: "split", beat: "1/2" }));
assert.deepEqual(JSON.parse(posed.keyframes(speedTrack)).map((frame) => frame.beat), ["0", "1/2", "1"]);
posed.editKeyframe("Ease", speedTrack, JSON.stringify({ action: "ease", beat: "0", easing: { curve: "sine_in" } }));
assert.throws(
    () => {
        const last = { action: "ease", beat: "1", easing: { curve: "linear" } };
        posed.editKeyframe("Last", speedTrack, JSON.stringify(last));
    },
    /no event starts at beat 1/,
);
assert.throws(() => posed.editKeyframe("Bad", speedTrack, "{}"), /invalid keyframe edit/);
const scaleTrack = JSON.stringify({ line: JSON.parse(posed.linePoses(0))[0].id, layer: 1, property: "scale_x" });
assert.throws(() => posed.keyframes(scaleTrack), /scale_x animation has no layers/);
const textTrack = JSON.stringify({ line: JSON.parse(posed.linePoses(0))[0].id, property: "text" });
posed.editKeyframe("Go", textTrack, JSON.stringify({ action: "insert", beat: "1", value: "Go" }));
assert.equal(JSON.parse(posed.keyframes(textTrack))[0].value, "Go");
assert.throws(
    () => posed.editKeyframe("Bad", textTrack, JSON.stringify({ action: "set", beat: "1", value: [1, 2, 3] })),
    /holds text/,
);
assert.equal(posed.undo(), "Go");
const [firstLine, secondLine] = JSON.parse(posed.linePoses(1));
posed.reparentLine("Free", secondLine.id, undefined, 1);
const freed = JSON.parse(posed.linePoses(1))[1];
assert.ok(Math.abs(freed.x - secondLine.x) < 1e-9 && Math.abs(freed.y - secondLine.y) < 1e-9);
assert.throws(() => posed.reparentLine("Loop", firstLine.id, firstLine.id, 0), /follows it/);
assert.throws(() => posed.reparentLine("Half", 1.5, undefined, 0), /invalid object ID/);
posed.free();

// The worker example's requests, run here without a worker.
checkWorker(urg, simai, rpe);

// Run the same real package as the CLI regression. The source map must survive difficulty selection.
{
    const bytes = readFileSync(join(samples, "../../assets/songs/unary/Unary.adx"));
    const request = { bytes, chart: "remaster", target: "lines", to: "pez", asWritten: true, keepSource: true };
    const result = handle(urg, request);
    assert.ok(result.ok, result.error);
    assert.equal(result.report.summary.source_objects, 1022);
    const sections = result.report.entries.map((e) => e.diagnostic.location?.text?.section).filter(Boolean);
    assert.deepEqual([...new Set(sections)], ["inote_6"]);
    const source = urg.Chart.read(result.bytes);
    assert.equal(JSON.parse(source.info()).charts.length, 5, "keepSource preserves the original difficulties");
    source.free();
    const stopped = handle(urg, { ...request, options: { strategy: "strict" } });
    assert.equal(stopped.ok, false);
    assert.match(stopped.error, /inote_6/);
    assert.doesNotMatch(stopped.error, /basic|inote_2/);
}
const answer = handle(urg, {
    bytes: simai,
    files: { "track.ogg": new TextEncoder().encode("audio") },
    target: "lines",
    options: { strategy: "gameplay" },
    to: "pez",
    keepSource: true,
    chart: "expert",
    readback: true,
    name: "maidata.txt",
});
assert.equal(answer.ok, true, answer.error);
assert.equal(answer.info.source_format, "simai");
assert.ok(answer.readback.ok, answer.readback.error);
assert.equal(answer.readback.field, "lines");
assert.equal(answer.readback.chart, "expert");
assert.equal(answer.readback.timing.before.judged, answer.readback.timing.after.judged);
const rereadAsWritten = handle(urg, { bytes: answer.bytes, asWritten: true, to: "urc", readback: true });
assert.ok(rereadAsWritten.ok, rereadAsWritten.error);
assert.equal(rereadAsWritten.readback.field, "lines");
assert.ok(rereadAsWritten.info.charts[0].lines);
assert.ok(answer.report.summary.source_objects > 0);
assert.match(answer.reportHtml, /maidata\.txt/);
const reread = urg.Chart.read(answer.bytes);
assert.equal(reread.format, "pez");
assert.match(reread.diagnostics(), /urc\.source\.restored/);
reread.free();
const binaryReport = handle(urg, {
    bytes: rpe, target: "lines", to: "pez", pezFormat: "pbc", chart: "chart", name: "author@example.com",
});
assert.equal(binaryReport.ok, true, binaryReport.error);
assert.ok(binaryReport.writeDiagnostics.some((item) => item.code === "pbc.export.time_rounded"));
assert.deepEqual(binaryReport.report.diagnostics, binaryReport.readDiagnostics.concat(binaryReport.writeDiagnostics));
assert.equal(binaryReport.report.entries.length, 0);
assert.match(binaryReport.reportHtml, /pbc\.export\.time_rounded/);
assert.doesNotMatch(binaryReport.reportHtml, /Nothing changed|0 object\(s\) became 0|author@example\.com/);
assert.throws(() => conversion.reportFiles("example", "false"), /invalid report diagnostics/);
conversion.free();
const badPez = handle(urg, { bytes: rpe, to: "urc-archive", pezFormat: "pbc" });
assert.equal(badPez.ok, false);
assert.match(badPez.error, /pezFormat requires/);

// Keeping the original is independent of converting the playfield.
for (const [bytes, to] of [[simai, "adx"], [rpe, "pez"]]) {
    const kept = handle(urg, { bytes, to, keepSource: true });
    assert.equal(kept.ok, true, kept.error);
    const restored = urg.Chart.read(kept.bytes);
    assert.match(restored.diagnostics(), /urc\.source\.restored/);
    restored.free();
}
for (const to of ["simai", "urc-archive"]) {
    const unsupported = handle(urg, { bytes: simai, to, keepSource: true });
    assert.equal(unsupported.ok, false);
    assert.match(unsupported.error, /keepSource/);
}
const mixedCase = handle(urg, { bytes: simai, files: { "Track.OGG": new Uint8Array([1, 2]) }, to: "adx" });
assert.equal(mixedCase.ok, true, mixedCase.error);
const mixedLevel = urg.Chart.read(mixedCase.bytes);
assert.deepEqual(JSON.parse(mixedLevel.files()), ["track.OGG"]);
mixedLevel.free();

const archive = handle(urg, { bytes: rpe, to: "urc-archive" });
assert.equal(archive.ok, true, archive.error);
assert.equal(urg.detectFormat(archive.bytes), "urc");
assert.equal(archive.report, undefined);
const failed = handle(urg, { bytes: new TextEncoder().encode("hello"), to: "rpe" });
assert.equal(failed.ok, false);
assert.match(failed.error, /cannot tell/);

// Playback timing: a timeline, note spans and a transport driven by a given clock.
const timed = urg.Chart.read(new TextEncoder().encode("&first=1\n&inote_5=(120){4}1,2h[2:1],E\n"));
const timeline = timed.timeline();
const analysis = JSON.parse(timed.analyze());
assert.equal(analysis.analysis.notes, 2);
assert.equal(analysis.analysis.long_share, 0.5);
assert.ok(analysis.radar.holds > 0 && analysis.radar.holds <= 1);
assert.ok(Array.isArray(analysis.flashes));
assert.ok(Array.isArray(analysis.sweeps));
assert.throws(() => timed.analyze("missing"), /missing/);
const same = JSON.parse(timed.compareImport(timed));
assert.equal(same.case, "same_content");
assert.equal(same.charts[0].kind, "same");
assert.equal(same.charts[0].existing_id, same.charts[0].incoming_id);
assert.equal(urg.importConflict(false, JSON.stringify(same)), "same_file");
assert.equal(urg.importConflict(false), undefined);
assert.deepEqual(JSON.parse(urg.importChoices("same_title")), ["keep_both", "update", "skip"]);
const importBatch = new urg.ImportBatch();
importBatch.answer("same_title", "keep_both", true);
const copiedBatch = new urg.ImportBatch(importBatch.toJson());
assert.equal(copiedBatch.remembered("same_title"), "keep_both");
copiedBatch.free();
assert.equal(importBatch.remembered("same_file"), undefined);
assert.throws(() => importBatch.answer("same_file", "update", true), /not offered/);
importBatch.free();
assert.throws(() => urg.importChoices("other"), /invalid import conflict/);
assert.equal(timeline.secondsAt(2), 2);
assert.equal(timeline.step(1.2, "beats", 1), 1.5);
assert.equal(timeline.step(1, "frames", 1, 50), 1.02);
assert.equal(JSON.parse(timeline.locate(3)).measure, 1);
assert.deepEqual(Array.from(timeline.measuresAround(3.2, 3.4, 1)), [1, 5]);
assert.equal(urg.veilOpacity("hidden", 0.5), 1);
assert.equal(urg.veilOpacity("hidden", 0.7), 0);
assert.equal(urg.veilOpacity("fade_in", 0.25, 0, 0.5), 0.5);
assert.throws(() => urg.veilOpacity("flashlight", 0.5), /unknown veil/);
const pacer = new urg.Pacer(JSON.stringify({ start: 0.5, target: 1, step: 0.25, slowest: 0.5, passes: 2 }));
assert.equal(pacer.pass(), "same");
assert.equal(pacer.pass(), "faster");
assert.equal(pacer.rate, 0.75);
assert.equal(pacer.fail(), "slower");
assert.equal(pacer.streak, 0);
assert.throws(
    () => new urg.Pacer(JSON.stringify({ start: 2, target: 1, step: 0.25, slowest: 0.5, passes: 1 })),
    /slowest/,
);
pacer.free();
const clicks = JSON.parse(timeline.clicks(0, 3, 2));
assert.ok(clicks.length > 0 && clicks.every((click) => ["measure", "beat", "subdivision"].includes(click.accent)));
assert.equal(clicks[0].at, 0);
assert.equal(clicks.find((click) => click.at === 1).accent, "measure");
assert.equal(clicks.find((click) => click.at === 1.25).accent, "subdivision");
assert.deepEqual(JSON.parse(timeline.clicks(3, 3)), []);
assert.throws(() => timeline.step(1, "bars", 1), /unknown unit/);
assert.deepEqual(JSON.parse(timeline.tempoMarks(0, 10)), [{ at: 1, beat: 0, bpm: 120 }]);
assert.deepEqual(Array.from(timeline.measureLines(0.5, 6)), [1, 3, 5]);
timeline.free();
const bookmarks = new urg.Bookmarks(JSON.stringify([{ position: 5, label: "drop" }]));
assert.equal(bookmarks.add(2, "verse"), true);
assert.equal(bookmarks.add(2.0004, "intro"), false);
assert.equal(bookmarks.count, 2);
assert.equal(JSON.parse(bookmarks.nextAfter(2)).label, "drop");
assert.equal(JSON.parse(bookmarks.previousBefore(5)).label, "intro");
assert.equal(bookmarks.previousBefore(2), undefined);
assert.equal(JSON.parse(bookmarks.removeNear(4.8, 0.5)).position, 5);
assert.deepEqual(JSON.parse(bookmarks.toJson()), [{ position: 2, label: "intro" }]);
assert.throws(() => bookmarks.add(NaN), /finite/);
assert.throws(() => new urg.Bookmarks("{"), /invalid bookmarks/);
bookmarks.free();
const preset = [{ mod: "mirror_left_right" }, { mod: "sudden" }, { mod: "fade_in" }];
const modCheck = JSON.parse(urg.checkMods(JSON.stringify(preset)));
assert.deepEqual(modCheck.conflicts, [{ first: 1, second: 2, clash: "same_cover" }]);
assert.equal(modCheck.counts_for_best, true);
assert.deepEqual(modCheck.categories, ["transform", "visual", "visual"]);
assert.equal(modCheck.plays_slides, false);
const pilotCheck = JSON.parse(urg.checkMods(JSON.stringify([{ mod: "auto_pilot" }])));
assert.deepEqual(pilotCheck.auto_kinds, { tap: false, hold: false, drag: true, flick: true });
assert.equal(pilotCheck.plays_slides, true);
assert.equal(pilotCheck.plays_touches, false);
assert.throws(() => urg.checkMods(JSON.stringify([{ mod: "windows", scale: 0 }])), /finite number above zero/);
const run = (playedAt, score, mods) => JSON.stringify({
    played_at: playedAt, chart: "hash", playfield: "ring", system: "achievement", score, mods,
});
const history = new urg.History();
history.add(run(2000, 100.2, [{ mod: "auto_play" }]));
history.add(run(1000, 99.5, [{ mod: "hidden" }]));
assert.equal(history.count, 2);
assert.equal(JSON.parse(history.best("hash", "ring", "achievement")).played_at, 1000);
assert.equal(history.best("hash", "lines", "million"), undefined);
assert.deepEqual(JSON.parse(history.list(JSON.stringify({ with_mods: ["hidden"] }))).map((r) => r.score), [99.5]);
const copiedHistory = new urg.History(history.toJson());
assert.equal(copiedHistory.count, 2);
copiedHistory.free();
assert.throws(() => history.best("hash", "disc", "achievement"), /invalid play history/);
const historySummary = JSON.parse(history.summary("hash", "ring", "achievement"));
assert.equal(historySummary.plays, 2);
assert.deepEqual(historySummary.progress.map((point) => point.best), [99.5]);
assert.throws(() => history.summary("hash", "ring", "points"), /invalid play history/);
assert.throws(() => history.add("{}"), /invalid play history/);
const results = JSON.parse(history.planResults(run(3000, 99.8, []), JSON.stringify({ video: "never" }), true, true));
assert.deepEqual(results, {
    is_new_best: true,
    score: { choice: "save" },
    replay: { choice: "ask", suggested: true },
    video: { choice: "skip" },
});
assert.throws(() => history.planResults(run(3000, 99.8, []), "5", true, false), /invalid results settings/);
const majScore = { LevelHash: "m", Acc: { DX: 98 }, PlayCount: 2, Timestamp: "2026-01-01T00:00:00Z" };
const majBackup = JSON.stringify([majScore]);
const migrated = JSON.parse(history.importMajdataPlay(majBackup, JSON.stringify({ m: "hash" }), 0));
assert.equal(migrated.scores[0].record.source, "majdataplay");
assert.equal(migrated.scores[0].plays, 2);
assert.throws(() => history.importMajdataPlay("5", "{}", 0), /MajdataPlay score backup/);
const groups = JSON.parse(chart.noteGroups());
assert.ok(groups.length > 0 && groups.every((group) => group.notes.every((id) => Number.isInteger(id))));
const card = JSON.parse(chart.libraryCard("pack", 5));
assert.equal(card.levels.length, info.charts.length);
const cards = JSON.stringify([card]);
const hits = urg.searchLibrary(cards, JSON.stringify({ goal: "unplayed", sort: "level" }), history);
assert.equal(JSON.parse(hits)[0].card, 0);
assert.equal(JSON.parse(urg.pickCard(hits, 3)).card, 0);
assert.equal(urg.pickCard("[]", 3), undefined);
assert.equal(JSON.parse(urg.rightsHandling("share_by_link")), "confirm");
const compound = {
    method: { kind: "worst" },
    stages: [{ is_scored: true, is_combo: true }, { is_scored: true, is_combo: true }],
};
const stages = JSON.stringify([{ value: 1, is_hit: true }, { value: 0.5, is_hit: true }]);
assert.equal(JSON.parse(urg.compoundResult(JSON.stringify(compound), stages)).parts[0].value, 0.5);
const noteTemplate = {
    name: "Swipe",
    steps: [{ at: 0, kind: "flick" }, { at: 0, kind: "direction", angle: 0, tolerance: 45 }],
    scoring: { method: { kind: "whole" }, stages: [{ is_scored: true, is_combo: true }] },
};
assert.deepEqual(JSON.parse(urg.checkNoteTemplate(JSON.stringify(noteTemplate))).problems, []);
let dispute = JSON.parse(urg.stepDispute(undefined, JSON.stringify(["song"]), JSON.stringify({ kind: "review" })));
const takeDown = JSON.stringify({ kind: "decide", decision: "take_down" });
dispute = JSON.parse(urg.stepDispute(JSON.stringify(dispute.case), undefined, takeDown));
assert.deepEqual([dispute.is_listed, dispute.can_appeal], [false, true]);
assert.throws(() => urg.stepDispute(JSON.stringify(dispute.case), undefined, takeDown), /cannot/);
const local = JSON.stringify({ content: "a", file: "f" });
const online = JSON.stringify({ content: "a", remote: { server: "urg.example", chart: "1" } });
assert.deepEqual(JSON.parse(urg.sharedScores(local, online)), { history: true, online: false, file: false });
const linked = JSON.parse(urg.addChartLink("[]", "a", "b", "converted"));
assert.equal(linked.added, true);
assert.equal(JSON.parse(urg.addChartLink("[]", "a", "a", "converted")).added, false);
assert.deepEqual(JSON.parse(urg.chartLinks(JSON.stringify(linked.links), "b")).related, ["a"]);
const librarySelection = new urg.LibrarySelection();
const shownCards = ["a", "b", "c", "d"];
librarySelection.click(shownCards, "b", "only");
librarySelection.click(shownCards, "d", "range");
assert.deepEqual(librarySelection.selected(shownCards), ["b", "c", "d"]);
const selectedCards = JSON.stringify(["b", "c", "d"].map((id) => ({ id, favorite: id !== "c" })));
assert.equal(librarySelection.favorite(selectedCards), true);
librarySelection.retain(["a", "b"]);
const copiedCards = new urg.LibrarySelection(librarySelection.toJson());
assert.equal(copiedCards.count, 1);
copiedCards.free();
assert.throws(() => librarySelection.click(shownCards, "a", "double"), /invalid library selection/);
librarySelection.free();
const libraryViewport = JSON.stringify({ width: 800, height: 600, scroll: 0 });
assert.deepEqual(JSON.parse(urg.libraryWindow(1000, JSON.stringify({ view: "grid" }), libraryViewport)), {
    per_row: 4,
    first: 0,
    end: 20,
});
const libraryBack = JSON.parse(urg.restoreLibraryPlace(JSON.stringify({ scroll: 0 }), 30, 100, "{}", libraryViewport));
assert.deepEqual(libraryBack, { page: 0, scroll: 2376 });
assert.throws(() => urg.libraryWindow(1, "5", libraryViewport), /invalid library view/);
const listed = (ids) => JSON.parse(urg.searchLibrary(cards, JSON.stringify({ cards: ids, sort: "listed" }), history));
assert.equal(listed(["pack"]).length, 1);
assert.equal(listed([]).length, 0);
assert.throws(() => urg.searchLibrary(cards, JSON.stringify({ sort: "nope" }), history), /invalid library data/);
const saved = JSON.stringify([
    { key: "old", chart: "x", kind: "replay", played_at: 1, bytes: 10 },
    { key: "new", chart: "x", kind: "replay", played_at: 2, bytes: 10 },
]);
assert.deepEqual(JSON.parse(urg.planCleanup(saved, JSON.stringify("replay"), 3)), []);
const latest = { keep_latest: 1, max_age: null, max_bytes: null, keep_bests: true };
assert.deepEqual(JSON.parse(urg.planCleanup(saved, JSON.stringify(latest), 3)), ["old"]);
assert.throws(() => urg.planCleanup(saved, "{}", 3), /invalid cleanup data/);
const data = JSON.stringify([{ path: "scores.json", category: "scores", hash: "a", bytes: 3 }]);
const backup = JSON.parse(urg.planBackup("one", 1, data, JSON.stringify(["scores"]), "[]"));
assert.deepEqual(backup.copy, ["scores.json"]);
const fromBackup = JSON.parse(urg.planRestore(JSON.stringify([backup.manifest]), JSON.stringify(["scores"]), "[]"));
assert.equal(fromBackup[0].backup, "one");
assert.throws(() => urg.planRestore("[]", "[]", "[]"), /no backups/);
const chain = JSON.stringify([backup.manifest]);
assert.throws(() => urg.planBackup("one", 2, data, '["scores"]', chain), /backup ID/);
assert.throws(() => urg.planRestore(chain.replace("scores.json", "../scores.json"), "[]", "[]"), /relative/);
const oversized = '[{"path":"a","category":"scores","hash":"x","bytes":18446744073709551615},' +
    '{"path":"b","category":"scores","hash":"y","bytes":1}]';
assert.throws(() => urg.planBackup("two", 2, oversized, '["scores"]', "[]"), /size/);
const monitor = new urg.PerformanceMonitor();
for (let frame = 0; frame <= 60; frame += 1) {
    monitor.record(frame / 60, 0.004, undefined);
}
const frames = JSON.parse(monitor.stats());
assert.equal(frames.frames, 60);
assert.equal(Math.round(frames.average_fps), 60);
assert.equal(frames.gpu_time, null);
assert.equal(monitor.curve().length, 60);
monitor.reset();
assert.equal(JSON.parse(monitor.stats()).frames, 0);
monitor.free();
const keys = new urg.KeyBindings("ring_letters");
assert.deepEqual(JSON.parse(keys.press("KeyD")), { action: "ring", key: 3 });
assert.equal(keys.press("KeyD"), undefined);
assert.deepEqual(Array.from(keys.ringKeysDown()), [3]);
assert.deepEqual(JSON.parse(keys.releaseAll()), [{ action: "ring", key: 3 }]);
assert.deepEqual(JSON.parse(keys.bind("KeyW", JSON.stringify({ action: "ring", key: 2 }))), { action: "ring", key: 1 });
assert.deepEqual(JSON.parse(keys.check()), [{ problem: "ring_key_unbound", key: 1 }]);
const copiedKeys = new urg.KeyBindings(keys.toJson());
assert.equal(copiedKeys.action("KeyW"), JSON.stringify({ action: "ring", key: 2 }));
copiedKeys.free();
keys.press("KeyW");
keys.bind("KeyW", JSON.stringify({ action: "pause" }));
assert.deepEqual(JSON.parse(keys.release("KeyW")), { action: "ring", key: 2 });
assert.throws(() => new urg.KeyBindings("piano"), /invalid key bindings/);
keys.free();
history.free();
const notes = timed.notes();
assert.equal(notes.count, 2);
assert.equal(notes.end, 2.5);
assert.deepEqual(
    JSON.parse(notes.overlapping(2, 2)).map((span) => [span.start, span.end, span.line]),
    [[1.5, 2.5, null]],
);
assert.deepEqual(Array.from(notes.density(1)), [0, 2, 0]);
assert.throws(() => timed.notes("nope"), /no chart/);
notes.free();
assert.deepEqual(JSON.parse(timed.moments()).map((moment) => moment.tag), ["note.tap", "note.hold"]);
const straightChart = urg.Chart.read(new TextEncoder().encode("&first=0\n&inote_5=(120){4}1-5[4:1],E\n"));
const fingers = straightChart.fingers();
straightChart.free();
assert.equal(fingers.end, 1);
const middle = JSON.parse(fingers.at(0.75));
assert.equal(middle.length, 1);
assert.equal(middle[0].track, 0);
assert.ok(Math.abs(middle[0].x) < 1e-9 && Math.abs(middle[0].y) < 1e-9);
assert.equal(fingers.most, 1);
assert.equal(JSON.parse(fingers.crowded(1)).length, 0);
assert.equal(JSON.parse(fingers.crowded(0))[0].fingers, 1);
assert.deepEqual(JSON.parse(fingers.hands()).map((hint) => hint.hand), ["right", "right"]);
fingers.free();
const fanChart = urg.Chart.read(new TextEncoder().encode("&first=0\n&inote_5=(120){4}1w5[4:1],,,E\n"));
const fanFingers = fanChart.fingers();
fanChart.free();
assert.equal(fanFingers.most, 3);
assert.deepEqual(JSON.parse(fanFingers.at(1)).map(finger => finger.track), [0, 0, 0]);
assert.deepEqual(JSON.parse(fanFingers.crowded(2)).map(span => span.fingers), [3]);
fanFingers.free();
const transport = new urg.Transport();
transport.setLoop(0, 1, 2);
transport.play(10);
assert.equal(transport.position(12.5), 1.5);
assert.equal(transport.laps(12.5), 1);
assert.throws(() => transport.setRate(12.5, 0), /rate/);
transport.pause(13);
assert.equal(transport.isPlaying, false);
transport.setLength(13, 1);
assert.equal(transport.hasEnded(13), true);
transport.free();
const shortLoop = new urg.Transport();
shortLoop.setLoop(0, 0.075, 0.155);
shortLoop.seek(0, 0.075);
shortLoop.setRate(0, 0.5);
shortLoop.play(0);
assert.equal(shortLoop.position(13.44), 0.075);
assert.equal(shortLoop.laps(13.44), 84);
shortLoop.free();
const practice = new urg.Transport();
practice.setLoop(0, 1, 2);
practice.setRangeEnd(0, "rewind");
assert.equal(practice.rangeEnd, "rewind");
practice.play(0);
assert.equal(practice.position(5), 1);
assert.equal(practice.laps(5), 1);
practice.play(5);
assert.equal(practice.position(5.5), 1.5);
assert.throws(() => practice.setRangeEnd(6, "stop"), /range end/);
practice.free();
const resume = new urg.Resume(10, 1, 3, 1);
assert.equal(resume.from, 7);
assert.equal(resume.length, 4);
assert.equal(JSON.parse(resume.phase(0.5)).phase, "countdown");
assert.equal(JSON.parse(resume.phase(2)).position, 8);
assert.equal(resume.count(3.5), 1);
assert.equal(resume.count(4), undefined);
assert.throws(() => new urg.Resume(10, 1, -1), /rewind or countdown/);
const device = new urg.Offsets(0.2, undefined, 0.01, 0.03);
const shift = new urg.Offsets(-0.05);
const adjusted = device.plus(shift);
shift.free();
assert.ok(Math.abs(adjusted.audio - 0.15) < 1e-12);
assert.ok(Math.abs(device.inputAt(10, 1) - 9.79) < 1e-12);
assert.ok(Math.abs(device.drawAt(10, 2) - 9.6) < 1e-12);
assert.ok(Math.abs(device.hitsoundAt(12, 1) - 11.97) < 1e-12);
assert.throws(() => new urg.Offsets(3), /calibration offset/);
const outside = new urg.Offsets(1.9);
assert.throws(() => device.plus(outside), /calibration offset/);
outside.free();
device.free();
adjusted.free();
const wave = new urg.Waveform(new Float32Array([0.5, -0.25, 0.75, -1]), 2, 2);
assert.equal(wave.duration, 1);
assert.deepEqual(Array.from(wave.peaks(0, 2, 2)), [-1, 0.75, 0, 0]);
assert.throws(() => new urg.Waveform(new Float32Array(4), 0, 2), /channel/);
wave.free();
resume.free();

// Full-screen key judgment of a judgment-line chart.
assert.throws(() => timed.keyJudge(1), /judgment lines/);
timed.free();
const linesSource = urg.Chart.read(rpe, "rpe");
const judge = linesSource.keyJudge(1);
assert.ok(judge.noteCount > 0);
judge.press(0);
assert.equal(judge.keysDown, 1);
judge.release(0.01);
assert.throws(() => judge.press(-1), /after the judge/);
judge.holdKeys(0.02, 2);
assert.equal(judge.keysDown, 2);
judge.finish();
const lineChallenge = JSON.parse(judge.challenge('[{"kind": "no_combo_break"}]'));
assert.equal(lineChallenge.judged, judge.noteCount);
assert.throws(() => judge.challenge("{"), /challenge conditions/);
assert.deepEqual(JSON.parse(judge.goals('[{"kind": "score", "at_least": 0}]')), [true]);
assert.throws(() => judge.goals("{"), /invalid goals/);
assert.ok(judge.pressOffsets().every((offset) => Number.isFinite(offset)));
const everyKind = '{"tap": true, "hold": true, "drag": true, "flick": true}';
const autoKinds = linesSource.keyJudge(1, undefined, undefined, undefined, undefined, everyKind);
autoKinds.finish();
assert.equal(JSON.parse(autoKinds.score()).perfect, autoKinds.noteCount);
assert.equal(autoKinds.pressOffsets().length, 0);
autoKinds.free();
const touchJudge = linesSource.touchJudge(1);
touchJudge.touchDown(1, 0, 0, 0);
touchJudge.touchMove(1, 0.1, 10, 0);
assert.equal(touchJudge.touchesDown, 1);
touchJudge.finish();
assert.equal(touchJudge.judgedCount, touchJudge.noteCount);
assert.equal(JSON.parse(touchJudge.judgments(0)).length, touchJudge.noteCount);
assert.ok(touchJudge.pressOffsets().every((offset) => Number.isFinite(offset)));
assert.equal(typeof JSON.parse(touchJudge.score()).score, "number");
assert.throws(() => touchJudge.touchUp(1, -1), /came after/);
assert.throws(() => linesSource.touchJudge(0), /playback rate/);
assert.throws(() => linesSource.touchJudge(Number.MIN_VALUE), /sampling/);
assert.deepEqual(JSON.parse(touchJudge.touches()).map((touch) => touch.kind), ["down", "move"]);
assert.equal(touchJudge.areaScale, 1);
const wideTouch = linesSource.touchJudge(1, undefined, undefined, undefined, 1.5);
assert.equal(wideTouch.areaScale, 1.5);
wideTouch.replay(wideTouch.autoTouches());
wideTouch.finish();
assert.equal(wideTouch.judgedCount, wideTouch.noteCount);
wideTouch.free();
const invalidArea = linesSource.touchJudge(1, undefined, undefined, undefined, -1);
assert.equal(invalidArea.areaScale, 1);
invalidArea.free();
const autoTouches = linesSource.touchJudge(1);
autoTouches.replay(autoTouches.autoTouches());
autoTouches.finish();
assert.equal(JSON.parse(autoTouches.score()).perfect, autoTouches.noteCount);
assert.equal(JSON.parse(autoTouches.touches()).length, JSON.parse(autoTouches.autoTouches()).length);
assert.ok(JSON.parse(autoTouches.humanTouches(7, 0.02)).length > 0);
assert.throws(() => autoTouches.replay("[{}]"), /inputs/);
autoTouches.free();
touchJudge.free();
assert.throws(
    () => linesSource.keyJudge(1, undefined, undefined, undefined, undefined, "["),
    /automatically/,
);
assert.equal(JSON.parse(urg.calibrateOffsets([])), null);
const tempo = JSON.parse(urg.tempoFromTaps([0.3, 0.8, 1.3, 2.3, 2.8, 3.3]));
assert.ok(Math.abs(tempo.bpm - 120) < 1e-9 && Math.abs(tempo.offset - 0.3) < 1e-9);
assert.deepEqual([tempo.beats, tempo.used, tempo.dropped], [7, 6, 0]);
assert.equal(urg.tempoFromTaps([1, 2]), "null");
const tapped = JSON.parse(urg.calibrateTaps([0.5, 1, 1.5], [0.52, 1.02, 1.52]));
assert.equal(tapped.count, 3);
assert.ok(Math.abs(tapped.offset - 0.02) < 1e-9);
const seenTaps = JSON.parse(urg.calibrateVisual([1, 2, 3], [1.07, 2.07, 3.07], 0.03));
assert.ok(Math.abs(seenTaps.offset - 0.04) < 1e-9);
const touchFit = JSON.parse(urg.fitTouch(JSON.stringify([{ target: { x: 10, y: 10 }, touch: { x: 14, y: 8 } }])));
assert.deepEqual([touchFit.offset_x, touchFit.offset_y, touchFit.scale_x], [4, -2, 1]);
assert.deepEqual(JSON.parse(urg.correctTouch(JSON.stringify(touchFit), 14, 8)), { x: 10, y: 10 });
assert.deepEqual(JSON.parse(urg.checkTouchCalibration(JSON.stringify({ area_scale: 5 }))), ["area_scale"]);
assert.equal(JSON.parse(urg.fitTouch("[]")), null);
assert.throws(() => urg.fitTouch("{}"), /invalid touch calibration/);
assert.ok("latest" in JSON.parse(judge.mistakes("miss", 4, 3)));
const savedKeys = judge.inputs();
assert.deepEqual(JSON.parse(savedKeys).map((input) => input.kind), ["press", "release", "resume"]);
const replayed = linesSource.keyJudge(1);
replayed.replay(savedKeys);
replayed.finish();
assert.equal(replayed.judgments(0), judge.judgments(0));
assert.deepEqual(JSON.parse(judge.compareWith(replayed)), { changes: [], better: 0, worse: 0 });
const strict = linesSource.keyJudge(1, undefined, undefined, undefined, 0.5);
strict.replay(savedKeys);
strict.finish();
const simulated = JSON.parse(replayed.compareWith(strict));
assert.equal(simulated.changes.length, simulated.better + simulated.worse);
strict.free();
assert.throws(() => replayed.replay("[1]"), /invalid inputs/);
replayed.free();
assert.equal(judge.judgedCount, judge.noteCount);
assert.equal(JSON.parse(judge.judgments(judge.noteCount)).length, 0);
const score = JSON.parse(judge.score());
assert.equal(score.perfect + score.good + score.bad + score.miss, judge.noteCount);
judge.free();
const zoned = linesSource.keyJudge(1, undefined, 4);
assert.equal(zoned.zoneCount, 4);
assert.ok(JSON.parse(zoned.zones()).every((note) => note.zone >= 0 && note.zone < 4));
assert.throws(() => zoned.pressZone(4, 0), /no zone 4/);
zoned.pressZone(1, 0);
zoned.releaseZone(1, 0.01);
zoned.holdZoneKeys(0.02, [0, 1]);
assert.equal(zoned.keysDown, 1);
assert.throws(() => linesSource.keyJudge(1, undefined, 17), /17 zones/);
zoned.free();
const autoLines = linesSource.keyJudge(1);
autoLines.replay(autoLines.autoInputs());
autoLines.finish();
assert.equal(JSON.parse(autoLines.score()).perfect, autoLines.noteCount);
assert.equal(JSON.parse(autoLines.score()).status, "all_perfect");
assert.deepEqual(JSON.parse(autoLines.score()).line_color, [254, 255, 169]);
assert.equal(JSON.parse(autoLines.achievementScore()).achievement, 100);
assert.equal(autoLines.keysDown, 0);
autoLines.free();

assert.throws(() => linesSource.ringTouchJudge(1), /ring notes/);
assert.throws(() => chart.ringJudge(1, "areas", "auto"), /touch scheme/);
assert.throws(() => chart.ringTouchJudge(1, undefined, "areas", "trace"), /slide scheme/);
const slowSlide = chart.ringTouchJudge(1e-100);
assert.throws(() => slowSlide.autoTouches(), /touch events/);
assert.throws(() => slowSlide.humanTouches(1, 0.01), /touch events/);
assert.deepEqual(JSON.parse(slowSlide.touches()), []);
slowSlide.free();
const ringTouch = chart.ringTouchJudge(1);
assert.equal(ringTouch.fingerRadius, 0.05);
assert.deepEqual(JSON.parse(ringTouch.areasAt(0, 0)), ["C"]);
assert.throws(() => ringTouch.isAreaDown("F1"), /touch area/);
ringTouch.touchDown(7, -1, 0, 0);
assert.ok(ringTouch.isAreaDown("C") && ringTouch.touchesDown === 1);
ringTouch.touchMove(7, -0.9, 0, 0.4);
assert.ok(!ringTouch.isAreaDown("C"));
ringTouch.touchUp(7, -0.8);
assert.equal(ringTouch.touchesDown, 0);
assert.equal(JSON.parse(ringTouch.touches()).length, 3);
const unskipping = chart.ringTouchJudge(1, undefined, undefined, undefined, undefined, undefined,
    undefined, undefined, undefined, false);
unskipping.replay(ringTouch.autoTouches());
unskipping.finish();
assert.equal(unskipping.judgedCount, unskipping.partCount);
unskipping.free();
const autoRingTouch = chart.ringTouchJudge(1);
autoRingTouch.replay(ringTouch.autoTouches());
autoRingTouch.finish();
assert.equal(autoRingTouch.judgedCount, autoRingTouch.partCount);
assert.ok(JSON.parse(autoRingTouch.judgments(0)).every((judgment) => judgment.grade !== "miss"));
assert.ok(JSON.parse(autoRingTouch.score()).full_combo !== undefined);
assert.ok(Array.isArray(JSON.parse(autoRingTouch.compareWith(ringTouch)).changes));
const tracedPaths = JSON.parse(autoRingTouch.pathsPassed());
assert.ok(tracedPaths.length > 0 && tracedPaths.every((path) => path.passed === 1));
assert.ok(JSON.parse(ringTouch.humanTouches(1, 0.01)).length > 0);
assert.throws(() => autoRingTouch.touchDown(1, 0, Number.NaN, 0), /finite/);
ringTouch.free();
autoRingTouch.free();

function checkRingOptions(...args) {
    const candidate = chart.ringJudge(...args);
    assert.ok(candidate.partCount > 0);
    candidate.free();
}

assert.throws(() => linesSource.ringJudge(1, "auto", "auto"), /ring notes/);
assert.throws(() => chart.ringJudge(1, "tap", "auto"), /touch scheme/);
checkRingOptions(1, "any", "keys");
assert.throws(() => chart.ringJudge(1, "auto", "auto", undefined, "arcade"), /judge mode/);
checkRingOptions(1, "auto", "auto", undefined, "classic");
assert.throws(
    () => chart.ringJudge(1, "auto", "auto", undefined, undefined, "lanes"),
    /buttons scheme/,
);
checkRingOptions(1, "auto", "auto", undefined, undefined, "any");
assert.throws(
    () => chart.ringJudge(1, "auto", "auto", undefined, undefined, undefined, "strict"),
    /strictness/,
);
checkRingOptions(1, "auto", "auto", undefined, undefined, undefined, "maji");
assert.throws(
    () => chart.ringJudge(1, "auto", "auto", undefined, undefined, undefined, undefined, 0),
    /windows/,
);
const widerRing = chart.ringJudge(1, "auto", "auto", undefined, undefined, undefined, undefined, 1.5);
assert.ok(widerRing.partCount > 0);
widerRing.free();
assert.throws(() => linesSource.keyJudge(1, undefined, undefined, undefined, -1), /windows/);
const ring = chart.ringJudge(1, "keys", "hold");
assert.ok(ring.partCount > 0);
ring.press(1, 0);
assert.ok(ring.isDown(1));
ring.release(1, 0.01);
ring.holdKeys(0.015, [2, 3]);
assert.ok(ring.isDown(2) && ring.isDown(3) && !ring.isDown(1));
ring.holdKeys(0.016, []);
assert.throws(() => ring.press(9, 0.02), /key 9/);
ring.finish();
const classicRun = chart.ringJudge(1, "keys", "hold", undefined, "classic");
classicRun.replay(ring.inputs());
assert.throws(() => classicRun.replay(JSON.stringify([{ kind: "press", key: 9, at: 1 }])), /input 0 of the replay/);
classicRun.finish();
assert.equal(classicRun.judgedCount, ring.partCount);
classicRun.free();
assert.equal(ring.judgedCount, ring.partCount);
const ringJudgments = JSON.parse(ring.judgments(0));
assert.equal(ringJudgments.length, ring.partCount);
assert.ok(["critical_perfect", "miss", "good"].includes(ringJudgments[0].grade));
const ringScore = JSON.parse(ring.score());
const ringChallenge = JSON.parse(ring.challenge('[{"kind": "at_least", "tier": "critical"}, {"kind": "life"}]'));
assert.equal(ringChallenge.judged, ring.partCount);
assert.ok(ringChallenge.life >= 0 && ringChallenge.life <= 100);
const ringGoals = JSON.parse(ring.goals('[{"kind": "score", "at_least": 101}, {"kind": "full_combo"}]'));
assert.equal(ringGoals[0], false);
assert.equal(ringGoals[1], ringScore.full_combo !== null);
const ringMistakes = JSON.parse(ring.mistakes("good", 2, 2));
assert.ok(Array.isArray(ringMistakes.stretches));
assert.throws(() => ring.mistakes("fine", 2, 2), /unknown tier/);
assert.equal(Object.values(ringScore.counts).reduce((sum, count) => sum + count, 0), ring.partCount);
ring.free();
const autoRing = chart.ringJudge(1, "keys", "auto");
const autoRingInputs = JSON.parse(autoRing.autoInputs());
assert.ok(autoRingInputs.every((input) => input.key >= 1 && input.key <= 8));
const humanRing = JSON.parse(autoRing.humanInputs(4, 0.01));
assert.equal(humanRing.length, autoRingInputs.length);
assert.deepEqual(JSON.parse(autoRing.humanInputs(4, 0)), autoRingInputs);
autoRing.replay(JSON.stringify(autoRingInputs));
autoRing.finish();
assert.equal(autoRing.judgedCount, autoRing.partCount);
assert.ok(JSON.parse(autoRing.score()).counts.critical_perfect > 0);
const ringMillion = JSON.parse(autoRing.millionScore());
assert.equal(ringMillion.perfect + ringMillion.good + ringMillion.bad + ringMillion.miss, autoRing.partCount);
autoRing.free();

// A ring play of a converted RPE chart, scored against the source lines.
assert.throws(() => linesSource.ringScene(), /no ring notes/);
const toRing = linesSource.convert("ring");
const ringPlan = toRing.scorePlan();
const ringOfLines = toRing.takeChart();
toRing.free();
const back = ringOfLines.export("simai");
assert.equal(urg.detectFormat(back.bytes), "simai");
back.free();
const ringOfLinesJudge = ringOfLines.ringJudge(1, "auto", "auto");
ringOfLinesJudge.replay(ringOfLinesJudge.autoInputs());
ringOfLinesJudge.finish();
const linesScore = JSON.parse(ringOfLinesJudge.sourceScore(linesSource, ringPlan));
assert.ok(linesScore.perfect > 0 && linesScore.miss === 0, JSON.stringify(linesScore));
assert.equal(typeof linesScore.unplayed, "number");
assert.throws(() => ringOfLinesJudge.sourceScore(linesSource, "{"), /score plan/);
ringOfLinesJudge.free();
ringOfLines.free();
linesSource.free();

const stressChart = urg.Chart.stress('{"playfield": "lines", "seconds": 2, "lines": 3, "moves_per_beat": 1}');
assert.equal(JSON.parse(stressChart.toUrcJson()).charts[0].lines.lines.length, 3);
stressChart.free();
assert.throws(() => urg.Chart.stress('{"chord": 9}'), /chords must have 1 to 8 notes/);

const benchMonitor = new urg.PerformanceMonitor();
for (let frame = 0; frame <= 60; frame += 1) benchMonitor.record(frame / 60);
const benchMetrics = JSON.parse(benchMonitor.metrics());
assert.equal(benchMetrics[0].name, "average_fps");
benchMonitor.free();
const benchBefore = { scene: "s", device: "d", version: "1", metrics: benchMetrics };
const benchAfter = { ...benchBefore, version: "2", settings: { vsync: "off" } };
const benchComparison = JSON.parse(urg.compareBenchmarks(JSON.stringify(benchBefore), JSON.stringify(benchAfter)));
assert.ok(benchComparison.changes.every((change) => change.verdict === "same" || change.verdict === "unknown"));
assert.equal(benchComparison.settings[0].name, "vsync");
assert.throws(() => urg.compareBenchmarks("{}", "{}"), /invalid benchmark report/);

const launches = new urg.LaunchRecord();
launches.start(0, "1", false);
launches.reach("renderer");
const relaunched = new urg.LaunchRecord(launches.toJson());
launches.free();
const launchCheck = JSON.parse(relaunched.start(1, "1", true));
assert.equal(launchCheck.offer_safe_mode, true);
assert.equal(launchCheck.stage, "renderer");
relaunched.enable("plugin", "lyrics");
assert.equal(JSON.parse(relaunched.start(2, "1", false)).suspect.id, "lyrics");
assert.throws(() => relaunched.enable("theme", "x"), /invalid launch record/);
relaunched.free();

const logEntries = [
    { at: 0, level: "warn", module: "renderer", message: "falling back" },
    { at: 1, level: "trace", module: "renderer", message: "frame" },
];
assert.deepEqual(Array.from(urg.filterLog(JSON.stringify(logEntries), '{"level": "info"}')), [0]);
assert.equal(urg.redactLog("token=abc for x@example.com", "[]"), "token=<redacted> for <email>");
assert.equal(
    urg.redactLog(
        String.raw`{"dir":"C:\\Users\\A B\\d","secret":"a \"b\", c"}`,
        '[{"text":"secret","label":"account"}]',
    ),
    String.raw`{"dir":"C:\\Users\\<user>\\d","<account>":"<redacted>"}`,
);
const logFiles = [{ name: "a.log", kind: "log", created_at: 0, bytes: 1 }];
assert.deepEqual(JSON.parse(urg.planLogCleanup(JSON.stringify(logFiles), 30 * 86400000)), ["a.log"]);
assert.throws(() => urg.filterLog("{}", "{}"), /invalid log data/);

const fallbackPlan = JSON.parse(urg.planFallbacks(
    JSON.stringify({ renderers: ["webgl2"], refresh_rates: [60], audio_backends: ["web_audio"] }),
    JSON.stringify({ renderer: "webgpu", refresh_rate: 144, background_video: true, has_still_background: true }),
));
assert.equal(fallbackPlan.renderer, "webgl2");
assert.equal(fallbackPlan.refresh_rate, 60);
assert.equal(fallbackPlan.video, "still_background");
assert.deepEqual(fallbackPlan.measures.map((measure) => measure.area), ["renderer", "refresh_rate", "video"]);
assert.throws(() => urg.planFallbacks("5", "{}"));

const crash = JSON.stringify({
    id: "r1", kind: "crash", created_at: 0, version: "0.1.0", stack: "at /home/kim/main.rs:3",
    environment: { os: "Linux", gpu: "X" }, log: [{ at: 1, level: "error", module: "render", message: "lost GPU" }],
});
const crashPreview = JSON.parse(urg.previewReport(crash, undefined, JSON.stringify([{ environment: "gpu" }, "log"])));
assert.equal(crashPreview.stack, "at /home/<user>/main.rs:3");
assert.deepEqual(Object.keys(crashPreview.environment), ["os"]);
assert.deepEqual(crashPreview.log, []);
assert.equal(crashPreview.upload.state, "not_uploaded");
assert.match(urg.reportText(crash), /^URG crash report r1\n/);
assert.throws(() => urg.reportText("5"));

const leftPlay = JSON.parse(urg.respondToLeaving("play", "background"));
assert.equal(leftPlay.pause, true);
assert.equal(leftPlay.resumes_on_return, false);
assert.deepEqual(JSON.parse(urg.respondToLeaving("menu", "minimized")).rendering, { mode: "limit", frame_rate: 10 });
const noFocusRule = JSON.stringify({ on_focus_lost: false });
assert.equal(JSON.parse(urg.respondToLeaving("play", "focus_lost", noFocusRule)).pause, false);
assert.equal(JSON.parse(urg.respondToInterruption("practice", "audio_device_lost")).keep_practice_range, true);
assert.throws(() => urg.respondToLeaving("lobby", "locked"));

const cached = JSON.stringify([
    { key: "cover", category: "cover", bytes: 10, last_used: 0, is_derived: true, made_from: { "chart:a": "h0" } },
    { key: "playing", category: "audio", bytes: 99, last_used: 0, is_in_use: true, is_derived: true },
]);
assert.deepEqual(JSON.parse(urg.releaseCache(cached, 600000)), ["cover"]);
assert.deepEqual(JSON.parse(urg.staleCache(cached, JSON.stringify({ "chart:a": "h1" }))), ["cover"]);
assert.deepEqual(JSON.parse(urg.cacheUsage(cached)).audio, { items: 1, bytes: 99, clearable_bytes: 0 });
assert.deepEqual(JSON.parse(urg.clearCache(cached, "[]")), ["cover"]);
assert.throws(() => urg.clearCache("{}", "[]"));

assert.equal(urg.statisticsAllowed(undefined, false), false);
const dismissed = urg.answerStatisticsPrompt(undefined, undefined, 1);
assert.equal(JSON.parse(dismissed).state, "dismissed");
assert.equal(urg.statisticsAllowed(dismissed, false), false);
const granted = urg.answerStatisticsPrompt(dismissed, true, 2);
assert.equal(urg.statisticsAllowed(granted, false), true);
assert.equal(urg.statisticsAllowed(granted, true), false);
urg.checkStatistics(JSON.stringify({ os: "web", counts: { "playfield.ring": 1 } }));
assert.throws(() => urg.checkStatistics(JSON.stringify({ counts: { "chart.My Song": 1 } })));

const skinPacks = JSON.stringify({ blue: { provides: ["notes", "hit_sounds"] } });
const skinPreset = JSON.stringify({ components: { notes: "blue", hit_sounds: "blue" } });
const skin = JSON.parse(urg.resolveSkin(JSON.stringify(["notes"]), skinPreset, skinPacks));
assert.deepEqual(skin.notes, { source: "chart" });
assert.deepEqual(skin.hit_sounds, { source: "player", pack: "blue" });
assert.deepEqual(skin.theme, { source: "default" });
const playerFirst = JSON.stringify({ prefer: "player" });
const playerSkin = JSON.parse(urg.resolveSkin(JSON.stringify(["notes"]), skinPreset, skinPacks, playerFirst));
assert.equal(playerSkin.notes.source, "player");
const skinAssignments = JSON.stringify({ global: "g", playfields: { ring: "r" } });
assert.equal(urg.skinPresetFor(skinAssignments, undefined, "ring"), "r");
assert.equal(urg.skinPresetFor("{}", "song", "ring"), undefined);
assert.throws(() => urg.resolveSkin(JSON.stringify(["capes"]), undefined, "{}"));

const dirDefaults = JSON.stringify({ directories: { data: "/d", cache: "/c", recordings: "/r", backups: "/b" } });
const installed = urg.directoryLayout(dirDefaults);
const portable = urg.directoryLayout(dirDefaults, JSON.stringify({ is_portable: true }), "/opt/urg");
assert.equal(JSON.parse(portable).directories.data, "/opt/urg/data");
assert.deepEqual(JSON.parse(urg.directoryMoves(installed, portable)).map((move) => move.kind), [
    "data",
    "recordings",
    "backups",
]);
assert.throws(() => urg.directoryLayout(dirDefaults, JSON.stringify({ directories: { backups: "/c/b" } })));

const longSong = JSON.stringify({ seconds: 120, sample_rate: 48000, channels: 2 });
assert.equal(urg.audioLoading("effect", JSON.stringify({ seconds: 0.2, sample_rate: 44100, channels: 1 })), "decode");
assert.equal(urg.audioLoading("play", longSong), "stream");
assert.equal(urg.audioLoading("editor", longSong), "chunks");
assert.deepEqual(JSON.parse(urg.audioChunks(longSong, 10, 15, 1)), [4, 8]);
assert.equal(urg.audioChunks(longSong, 15, 10, 0), undefined);
const keptPitch = JSON.parse(urg.audioProcessing(JSON.stringify({ rate: 0.75 })));
assert.deepEqual(keptPitch, { tempo: 0.75, pitch_ratio: 1, needs_stretching: true });
assert.equal(urg.audioCacheKey(JSON.stringify({ rate: 0.75 })), "tempo0.7500-pitch1.0000");
assert.throws(() => urg.audioProcessing(JSON.stringify({ rate: 0.1 })));

const audioOutputs = JSON.stringify([{ id: "speakers", is_system_default: true }, { id: "phones" }]);
const audioSettings = JSON.stringify({ preferred: "phones", profiles: { phones: { audio_offset: 0.2 } } });
const audioOutput = JSON.parse(urg.selectAudioOutput(audioSettings, audioOutputs));
assert.equal(audioOutput.id, "phones");
assert.equal(audioOutput.profile.audio_offset, 0.2);
const speakersOnly = JSON.stringify([{ id: "speakers", is_system_default: true }]);
assert.equal(JSON.parse(urg.selectAudioOutput(audioSettings, speakersOnly)).is_preferred, false);
assert.equal(urg.selectAudioOutput(undefined, "[]"), undefined);
assert.equal(JSON.parse(urg.checkAudioProfile("{}")).max_voices, 64);
assert.throws(() => urg.checkAudioProfile(JSON.stringify({ audio_offset: 3 })));

const backgroundClip = JSON.stringify({ start: 2, duration: 5 });
assert.deepEqual(JSON.parse(urg.videoFrameAt(backgroundClip, 4.5)), { frame: "at", at: 2.5 });
assert.deepEqual(JSON.parse(urg.videoFrameAt(backgroundClip, 9)), { frame: "after" });
assert.deepEqual(JSON.parse(urg.videoAction(2.5, 2.5, 1 / 30)), { action: "show" });
assert.deepEqual(JSON.parse(urg.videoAction(0, 2.5, 1 / 30)), { action: "seek", to: 2.5 });

const plugins = JSON.stringify([
    { manifest: { id: "extra", name: "Extra", version: "1.0.0", dependencies: { base: "^1" } }, is_enabled: true },
    { manifest: { id: "base", name: "Base", version: "1.2.0" }, is_enabled: true },
]);
assert.deepEqual(JSON.parse(urg.pluginLoadOrder(plugins)), { load: ["base", "extra"], issues: [] });
assert.throws(() => urg.pluginLoadOrder("[]", "one"), /plugin API version/);
assert.deepEqual(JSON.parse(urg.pluginUpdate("base", plugins, JSON.stringify([{ version: "2.0.0" }]))), {
    update: "available",
    version: "2.0.0",
    is_breaking: true,
    breaks: ["extra"],
});
assert.throws(() => urg.readPluginPackage(new Uint8Array()), /plugin package/);
assert.throws(() => urg.readResourcePack(new Uint8Array()), /resource pack/);
assert.throws(() => urg.readTemplatePackage(new Uint8Array()), /template package/);
const hud = { id: "neon", name: "Neon", hud: { combo: { anchor: "top" } } };
assert.deepEqual(JSON.parse(urg.hudLayout(JSON.stringify(hud), 200, 100)), { combo: [100, 0] });
const markup = JSON.parse(urg.parseMarkup("[b]Hard[/b] [icon=star]"));
assert.equal(markup.pieces[0].style.bold, true);
assert.equal(markup.pieces[2].kind, "icon");
const lyrics = JSON.parse(urg.readLyrics("[00:01.00]<00:01.00>ab<00:02.00>cd<00:03.00>\n"));
assert.equal(lyrics.lyrics.lines.length, 1);
assert.deepEqual(JSON.parse(urg.lyricsAt(JSON.stringify(lyrics.lyrics), 2.5)), { line: 0, lit: 3, shown: 1 });
const both = JSON.parse(urg.readLyrics("[00:01.00]original\n[00:01.00]translation\n")).lyrics;
assert.equal(JSON.parse(urg.lyricsAt(JSON.stringify(both), 1.5)).shown, 2);
assert.equal(JSON.parse(urg.lyricsAt(JSON.stringify(lyrics.lyrics), 4)), null);
assert.throws(() => urg.lyricsAt("1", 0), /lyrics/);
const skinStep = JSON.stringify({ kind: "edit", edit: { kind: "theme", theme: null } });
assert.equal(JSON.parse(urg.skinEditorStep(undefined, JSON.stringify(hud), skinStep)).changed, false);
assert.equal(JSON.parse(urg.dropWidget(JSON.stringify({ anchor: "center" }), 90, 90, 100, 100)).anchor, "bottom_right");
const language = urg.chooseLanguage(undefined, JSON.stringify(["zh-CN"]), JSON.stringify(["en", "zh-Hans"]));
assert.deepEqual(JSON.parse(language), {
    language: "zh-Hans",
    fallbacks: ["en"],
});
const comfort = JSON.parse(urg.accessibility(JSON.stringify({ comfort: { reduce_stimulation: true } })));
assert.equal(comfort.effects.flashes, false);
assert.deepEqual(comfort.problems, []);
const aids = JSON.stringify({ operation: { hand: "left", repeat_interval_ms: 10 } });
const operation = JSON.parse(urg.accessibility(aids));
assert.deepEqual(operation.problems, [{ problem: "repeat_interval" }]);
const falling = urg.notePalette("falling");
assert.equal(JSON.parse(falling).flick, "#D55E00");
assert.deepEqual(JSON.parse(urg.checkNoteColors(falling, "#000000")), []);
assert.equal(JSON.parse(urg.checkNoteColors(falling, "#FFFFFF"))[0].problem, "low_contrast");
const shortcuts = JSON.parse(urg.defaultShortcuts());
assert.ok(shortcuts.some((shortcut) => shortcut.scene === "play" && shortcut.command === "pause"));
assert.deepEqual(JSON.parse(urg.checkShortcuts(undefined, "ring_letters")), []);
assert.equal(JSON.parse(urg.checkShortcuts("[]", "ring_letters"))[0].problem, "unreachable");
const controls = JSON.stringify([
    { id: "play", rect: { x: 0, y: 0, width: 100, height: 40 } },
    { id: "edit", rect: { x: 120, y: 0, width: 100, height: 40 } },
    { id: "help", rect: { x: 0, y: 60, width: 100, height: 40 }, is_enabled: false },
]);
assert.equal(urg.focusStep(controls, "play", "right"), "edit");
assert.equal(urg.focusStep(controls, "play", "down"), undefined);
assert.deepEqual(JSON.parse(urg.tabOrder(controls)), ["play", "edit"]);
assert.throws(() => urg.focusStep(controls, "play", "forward"), /invalid focus controls/);
const copied = urg.Chart.read(simai);
const copiedNotes = JSON.parse(copied.toUrcJson()).charts[0].ring.notes;
const clip = copied.copy(JSON.stringify({ ring_notes: [copiedNotes[0].id] }));
assert.equal(JSON.parse(clip).ring_notes.length, 1);
assert.equal(JSON.parse(copied.paste("Paste", clip, "400")).length, 1);
assert.equal(JSON.parse(copied.toUrcJson()).charts[0].ring.notes.length, copiedNotes.length + 1);
assert.throws(() => copied.paste("Paste", clip, "x"), /invalid paste offset/);
assert.throws(() => copied.copy(JSON.stringify({ lines: [999] })), /no judgment line/);
copied.free();
const overlaid = urg.Chart.read(simai);
const overlaidId = JSON.parse(overlaid.toUrcJson()).charts[0].id;
const layers = JSON.parse(overlaid.overlay([overlaidId], "0", "100000"));
assert.equal(layers[0].notes.length, JSON.parse(overlaid.toUrcJson()).charts[0].ring.notes.length);
assert.equal(layers[0].same_music, true);
assert.throws(() => overlaid.overlay([overlaidId], "x", "1"), /invalid overlay beat/);
assert.throws(() => overlaid.overlay(["none"], "0", "1"), /no chart has the ID/);
const benchView = JSON.stringify({ chart: overlaidId, selection: { ring_notes: [999] }, cursor: 8, zoom: 2 });
const benchPreview = overlaid.preview(benchView, "play");
assert.equal(JSON.parse(benchPreview).start, 8);
const benchBack = JSON.parse(overlaid.leavePreview(benchPreview));
assert.deepEqual(benchBack.dropped.ring_notes, [999]);
assert.equal(benchBack.view.zoom, 2);
assert.equal(JSON.parse(overlaid.preview(benchView, "playback", JSON.stringify({ from: "beginning" }))).start, 0);
assert.throws(() => overlaid.preview(benchView, "watch"), /invalid workbench view/);
assert.throws(() => overlaid.preview(benchView, "play", JSON.stringify({ from: "at", seconds: -1 })), /preview start/);
overlaid.free();
assert.equal(urg.snapBeat("0.3", 4), "1/4");
assert.equal(urg.nearestKey(0.38, 0.92), 1);
assert.equal(urg.touchAreaAt(0, 0), "C");
assert.equal(urg.touchAreaAt(0.9 * Math.SQRT1_2, 0.9 * Math.SQRT1_2), "D2");
const fits = JSON.parse(urg.fitSlide(1, "[[0.3827, 0.9239], [0, 0], [-0.3827, -0.9239]]"));
assert.equal(fits[0].segment.end, 5);
assert.throws(() => urg.fitSlide(9, "[]"), /key/);
assert.equal(urg.stepBeat("0.3", 4, -1), "1/4");
assert.equal(urg.dragBeat(JSON.stringify({ origin: "2", units_per_beat: 100, grid: 4 }), 60, true), "17/8");
assert.equal(urg.finestDivision(["1/2", "1/3"]), 6);
assert.equal(urg.finestDivision(["1/1921"]), undefined);
assert.deepEqual(Array.from(urg.commonDivisions()).slice(0, 4), [1, 2, 3, 4]);
assert.throws(() => urg.snapBeat("1", 0), /1 to 1920 divisions/);
assert.throws(() => urg.dragBeat("5", 1, false), /invalid drag/);
assert.equal(JSON.parse(chart.credits())[0].item, "charts");
assert.match(chart.creditsText(), /^Charts\n {2}License: unknown\n/);
assert.equal(JSON.parse(chart.checkRights("{}"))[0].concern, "charts_unlicensed");
assert.ok(Array.isArray(JSON.parse(chart.notDistributable())));
assert.deepEqual(JSON.parse(chart.timingSharedWith("no such chart")), []);
assert.deepEqual(JSON.parse(chart.beatsSharedWith("no such chart")), []);
assert.deepEqual(JSON.parse(chart.lineSharedWith("no such chart", 1)), []);
const simaiText = urg.Chart.read(new TextEncoder().encode("&inote_5=(120){4}1,2,E\n"));
assert.equal(JSON.parse(simaiText.simaiText()).text, "(120){4}1,2,E\n");
assert.deepEqual(JSON.parse(simaiText.editSimaiText("Edit the text", "(120){4}1,2,3,E\n")), []);
assert.equal(JSON.parse(simaiText.simaiText()).text, "(120){4}1,2,3,E\n");
assert.throws(() => simaiText.simaiText("nope"), /nope/);
simaiText.free();

// An ID that used to belong to a deleted note can still carry unknown URC fields in the original source.
const exampleIds = urg.Chart.read(new TextEncoder().encode("&inote_5=(120){4}1,2,E\n"));
const beforeIds = JSON.parse(exampleIds.toUrcJson());
exampleIds.free();
beforeIds.charts[0].ring.notes[1].futureFlag = "only the deleted note";
const historyIds = urg.Chart.read(new TextEncoder().encode(JSON.stringify(beforeIds)), "urc");
const readIds = () => JSON.parse(historyIds.toUrcJson()).charts[0].ring.notes;
historyIds.editSimaiText("Remove", "(120){4}1,E");
historyIds.editSimaiText("Insert", "(120){4}1,3,E");
assert.equal(readIds()[1].id, 3);
assert.equal(readIds()[1].futureFlag, undefined);
assert.equal(historyIds.undo(), "Insert");
historyIds.restoreHistory(historyIds.saveHistory());
historyIds.editSimaiText("Other", "(120){4}1,4,E");
assert.equal(readIds()[1].id, 4);
assert.equal(readIds()[1].futureFlag, undefined);
assert.equal(historyIds.undo(), "Other");
assert.equal(historyIds.undo(), "Remove");
assert.equal(readIds()[1].futureFlag, "only the deleted note");
historyIds.free();

// Keep the integer as source text so JavaScript does not round it to a different ID.
const lastIdChart = JSON.stringify(beforeIds).replace('"id":2', '"id":18446744073709551615');
const atLimit = urg.Chart.read(new TextEncoder().encode(lastIdChart), "urc");
const unchanged = atLimit.toUrcJson();
assert.throws(() => atLimit.editSimaiText("Too many", "(120){4}1,2,3,E"), /object ID/);
assert.throws(() => atLimit.convert("lines"), /object ID/);
assert.equal(atLimit.toUrcJson(), unchanged);
assert.equal(atLimit.position(), 0);
atLimit.free();

const sevenEight = urg.Chart.read(new TextEncoder().encode("&inote_5=(120){4}||s7/8\n1,1,1,1,1,1,1,E\n"));
assert.equal(sevenEight.snapBeatInBars("4.4", 1), "9/2");
assert.equal(sevenEight.stepBeatInBars("3", 1, 1), "7/2");
assert.deepEqual(JSON.parse(sevenEight.barAt("4")), { bar: 1, beat: "1/2", length: "7/2" });
assert.equal(sevenEight.barStart(2), "7");
assert.deepEqual(JSON.parse(sevenEight.barLines("1", "8")), ["7/2", "7"]);
assert.throws(() => sevenEight.snapBeatInBars("1", 1, "no such chart"), /no chart has the ID/);
sevenEight.free();
assert.throws(() => chart.checkRights("5"), /invalid use/);
const olderVersion = JSON.parse(chart.toUrcJson());
const newerVersion = structuredClone(olderVersion);
newerVersion.charts[0].ring.notes.shift();
const versionChanges = JSON.parse(urg.compareVersions(JSON.stringify(olderVersion), JSON.stringify(newerVersion)));
assert.deepEqual(versionChanges.counts, { added: 0, removed: 1, modified: 0 });
assert.equal(versionChanges.differences[0].item, "ring_note");
assert.throws(() => urg.compareVersions("5", "5"), /invalid URC document/);
const mappedNote = JSON.stringify({ attributes: { path: { synced: "arc", value: "custom" } } });
const syncedNote = JSON.parse(urg.syncNote(mappedNote, JSON.stringify({ path: "line" })));
assert.deepEqual(syncedNote.outcomes.path, { outcome: "conflict", manual: "custom", mapped: "line" });
const regenerated = JSON.parse(urg.resolveNote(JSON.stringify(syncedNote.link), "path", '"line"', "regenerate"));
assert.equal(regenerated.attributes.path.value, "line");
assert.throws(() => urg.syncNote("5", "{}"), /invalid synced note/);
assert.deepEqual(JSON.parse(urg.startPage("online", JSON.stringify({ is_offline: true }))), {
    start: "page",
    with: "library",
});
const referenced = JSON.stringify({ id: "a", mode: "referenced", path: "/songs/a" });
const removal = JSON.parse(urg.planRemoval(referenced, "unlist"));
assert.deepEqual(removal.keep, ["/songs/a"]);
assert.equal(removal.exclude_from_scans, true);
assert.throws(() => urg.planRemoval("{}", "delete"), /invalid library removal/);
const narrow = { x: 0, y: 0, width: 20, height: 40 };
const labeled = JSON.stringify([{ id: "play", rect: narrow, role: "button", label: "Play" }]);
assert.deepEqual(JSON.parse(urg.checkControls(labeled)), [{ problem: "too_small", id: "play" }]);
const attributes = JSON.stringify({ src: "song.urc", start: "30", rate: "fast", controls: "" });
const embed = JSON.parse(urg.embedOptions(attributes));
assert.equal(embed.options.start, 30);
assert.equal(embed.options.controls, true);
assert.deepEqual(embed.warnings, [{ attribute: "rate", reason: "not a rate from 0.25 to 4" }]);
const feedback = JSON.parse(urg.newFeedbackDraft("bug", 0));
assert.equal(feedback.visibility, "private");
assert.throws(() => urg.checkFeedback(JSON.stringify(feedback)));
feedback.title = "Holds end early";
feedback.visibility = "public";
feedback.attachments = [{ name: "urg.log", kind: "log", bytes: 1, has_personal_info: true, visibility: "private" }];
urg.checkFeedback(JSON.stringify(feedback));
assert.deepEqual(JSON.parse(urg.publicFeedback(JSON.stringify(feedback))).attachments, []);
assert.throws(() => urg.setFeedbackAttachmentVisibility(JSON.stringify(feedback), 0, "public", false));
const shared = urg.setFeedbackAttachmentVisibility(JSON.stringify(feedback), 0, "public", true);
assert.equal(JSON.parse(urg.publicFeedback(shared)).attachments.length, 1);
assert.equal(urg.publicFeedback(urg.newFeedbackDraft("other", 0)), undefined);

const offlineMode = JSON.stringify({ is_offline: true });
const syncDecision = JSON.parse(urg.networkDecision("cloud_sync", offlineMode));
assert.deepEqual(syncDecision, { decision: "blocked", reason: "offline_mode" });
assert.deepEqual(JSON.parse(urg.networkDecision("download", offlineMode)), { decision: "ask_to_go_online" });
assert.deepEqual(JSON.parse(urg.networkDecision("update_check")), { decision: "allowed" });
assert.throws(() => urg.networkDecision("telemetry"));

const lowQuality = JSON.parse(urg.qualityPreset("low"));
assert.equal(lowQuality.anti_aliasing, "off");
assert.equal(urg.matchQualityPreset(JSON.stringify(lowQuality)), "low");
assert.equal(urg.matchQualityPreset(JSON.stringify({ ...lowQuality, blur: true })), "custom");
const caps = JSON.stringify({ global: { limit: 60 }, play: "unlimited" });
assert.equal(urg.frameCap(caps, "menu"), 60);
assert.equal(urg.frameCap(caps, "play"), undefined);
assert.equal(urg.presentMode("adaptive", JSON.stringify(["fifo", "fifo_relaxed"])), "fifo_relaxed");
assert.throws(() => urg.qualityPreset("extreme"));

const editState = JSON.stringify({ last_saved_at: 0, first_unsaved_edit_at: 5 });
assert.equal(urg.autosaveDue(editState, 120000), true);
assert.equal(urg.autosaveDue(editState, 60000), false);
const savedVersions = JSON.stringify([
    { id: "m", saved_at: 10, kind: "manual", content_hash: "1" },
    { id: "a", saved_at: 20, kind: "auto", content_hash: "2" },
]);
assert.deepEqual(JSON.parse(urg.cleanupVersions(savedVersions, JSON.stringify({ keep_auto: 0 }))), ["a"]);
assert.equal(urg.isRepeatVersion(savedVersions, "2"), true);
assert.equal(urg.recoveryVersion(savedVersions), "a");
assert.throws(() => urg.recoveryVersion("{}"));

const redArt = new Uint8Array(64).map((_, index) => [220, 30, 40, 255][index % 4]);
assert.equal(urg.artworkColor(redArt), "#DC1E28");
assert.equal(urg.artworkColor(new Uint8Array(8)), undefined);
const themeView = JSON.parse(urg.resolveTheme("{}", "light", redArt));
assert.equal(themeView.shade, "light");
assert.deepEqual(JSON.parse(urg.resolveTheme(JSON.stringify({ blur: -1 }))).problems, ["blur"]);
assert.throws(() => urg.resolveTheme("{}", "dim"), /invalid theme/);

const drifting = Array.from({ length: 31 }, (_, second) => [second, second * 0.0001]);
const selfCheck = JSON.parse(urg.syncCheck(JSON.stringify({ visual: [0.05, 0.07], drift: drifting })));
assert.equal(selfCheck.summaries[0].measure, "visual");
assert.equal(selfCheck.summaries[0].is_estimate, true);
assert.ok(Math.abs(selfCheck.drift.per_minute - 0.006) < 1e-9);
assert.deepEqual(
    selfCheck.metrics.map((metric) => metric.name),
    ["visual_latency", "visual_latency_jitter", "clock_drift", "clock_wander"],
);
assert.throws(() => urg.syncCheck(JSON.stringify({ late: [1] })), /invalid self-check/);
const shareLink = urg.shareAddress("example.org", JSON.stringify({ kind: "play", chart: "c1", playfield: "ring" }));
assert.equal(shareLink, "https://example.org/s/play/c1?playfield=ring");
const openedLink = JSON.parse(urg.openShareLink(shareLink.replace("https", "urg")));
assert.deepEqual(
    [openedLink.server, openedLink.is_app, openedLink.link.kind, openedLink.link.chart],
    ["example.org", true, "play", "c1"],
);
assert.throws(() => urg.openShareLink("https://example.org/s/room/a"), /unknown kind/);
const spinTemplate = JSON.stringify({
    name: "Spin",
    params: [{ name: "color", kind: { type: "color", default: "#FFFFFF" } }],
    content: { line: { $param: "color" }, raw: { $literal: { $param: "x" } } },
});
assert.deepEqual(JSON.parse(urg.checkTemplate(spinTemplate)), []);
assert.deepEqual(JSON.parse(urg.instantiateTemplate(spinTemplate, JSON.stringify({ color: "#FF0000" }))), {
    line: "#FF0000",
    raw: { $param: "x" },
});
assert.throws(() => urg.instantiateTemplate(spinTemplate, JSON.stringify({ size: 1 })), /not a parameter/);
const librarySearch = JSON.stringify({ text: "sky", playfields: ["ring"], constant: { min: 13 } });
assert.equal(urg.catalogQueryString(librarySearch), "q=sky&playfield=ring&constant=13..");
assert.deepEqual(JSON.parse(urg.parseCatalogQuery("?q=sky&sort=random:5")).sort, { kind: "random", seed: 5 });
assert.deepEqual(JSON.parse(urg.catalogSupport(librarySearch, JSON.stringify({ filters: ["text"] }))), {
    unsupported: ["playfield", "constant"],
    is_sort_supported: true,
});
assert.throws(() => urg.parseCatalogQuery("page=0"), /page/);
const clientReleases = JSON.stringify([{ version: "0.2.0" }, { version: "0.3.0-rc.1" }]);
assert.deepEqual(JSON.parse(urg.checkUpdate("0.1.0", "stable", clientReleases)).status, {
    kind: "update",
    version: "0.2.0",
});
assert.deepEqual(JSON.parse(urg.checkUpdate("0.3.0-rc.1", "stable", clientReleases)).status, { kind: "ahead" });
assert.deepEqual(JSON.parse(urg.updateRollbacks("0.3.0-rc.1", "preview", clientReleases)), [
    { version: "0.2.0", is_breaking: true },
]);
assert.throws(() => urg.checkUpdate("0.1.0", "weekly", "[]"), /invalid update data/);
const keyHold = JSON.stringify({ time: 2, end: 3 });
assert.deepEqual(
    JSON.parse(urg.planKeySound(JSON.stringify({ length: "held" }), keyHold, JSON.stringify({ kind: "hit", at: 2.5 }))),
    { start: 2.5, stop: 3, fade_out: 0.05 },
);
assert.equal(JSON.parse(urg.planKeySound(undefined, keyHold, JSON.stringify({ kind: "miss" }))), null);
assert.throws(() => urg.planKeySound("[1]", keyHold, "{}"), /invalid key sound/);
const mix = JSON.stringify({ tracks: [{ name: "a", clips: [{ source: "a.ogg", at: 1, length: 2 }] }] });
assert.equal(JSON.parse(urg.mixVoices(mix, 1.5))[0].source_time, 0.5);
assert.deepEqual(JSON.parse(urg.checkMix(JSON.stringify({ tracks: [{ group: "drums" }] }))), [
    "track 0: there is no group called drums",
]);
assert.throws(() => urg.mixVoices("[1]", 0), /invalid mix/);
assert.deepEqual(JSON.parse(urg.nextJudgeUpdate(JSON.stringify({ kind: "events" }), 1, 1.5)), { wake: "at", at: 1.5 });
assert.equal(JSON.parse(urg.nextJudgeUpdate(JSON.stringify({ kind: "events" }), 1, undefined)).wake, "on_input");
assert.throws(() => urg.nextJudgeUpdate("{}", 0, undefined), /invalid judgment update mode/);
assert.equal(JSON.parse(urg.sniffMedia(new TextEncoder().encode("OggS"), "song.mp3")).category, "audio");
assert.equal(JSON.parse(urg.sniffMedia(new Uint8Array(4), "song.mp3")), null);
assert.equal(JSON.parse(urg.expressionValue("p * 2", 0.25, 1, 4)).value, 0.5);
{
    const rate = 8000;
    const samples = new Float32Array(rate).map((_, i) => 0.5 * Math.sin((2 * Math.PI * 1000 * i) / rate));
    const analysis = new urg.AudioAnalysis(samples, 1, rate);
    assert.equal(analysis.duration(), 1);
    const columns = JSON.parse(analysis.columns(0, 1, 4));
    assert.equal(columns.length, 4);
    assert.ok(columns[1].max > 0.49);
    const frame = JSON.parse(analysis.featuresAt(0.5));
    assert.ok(frame.mid > frame.low && frame.mid > frame.high);
    assert.equal(JSON.parse(analysis.tempo(0, 1, 100)), null);
    assert.equal(urg.audioLevel(-30, -60), 0.5);
    const heard = JSON.parse(analysis.hearAt('{"combo": 3}', 0.5));
    assert.equal(heard.combo, 3);
    assert.ok(heard.mid > heard.low && heard.level > 0);
    const effects = new urg.AudioEffects('[{"kind": "echo", "delay": 0.5, "feedback": 0.5, "mix": 1}]', 4, 1);
    const block = new Float32Array([1, 0, 0, 0]);
    effects.process(block);
    assert.deepEqual(Array.from(block), [0, 0, 1, 0]);
    effects.free();
    assert.throws(() => new urg.AudioEffects('[{"kind": "echo", "delay": 9, "feedback": 0, "mix": 1}]', 48000, 2));
    analysis.free();
    // A single frame after a full group of four waveform buckets.
    const tail = new Float32Array(1025);
    tail[1024] = -1;
    const short = new urg.AudioAnalysis(tail, 1, rate);
    const [last] = JSON.parse(short.columns(0, short.duration(), 1));
    assert.equal(last.min, -1);
    assert.equal(last.max, 0);
    assert.ok(Math.abs(last.rms - 1 / Math.sqrt(tail.length)) < 1e-7);
    assert.equal(JSON.parse(short.columns(0, 1024 / rate, 1))[0].min, 0);
    short.free();
    // A click every half second for ten seconds: 120 BPM, the first beat at 0.25 seconds.
    const clicks = new Float32Array(rate * 10).map((_, i) =>
        i >= rate / 4 && (i - rate / 4) % (rate / 2) < 64 ? 0.9 : 0,
    );
    const beat = new urg.AudioAnalysis(clicks, 1, rate);
    const onsets = beat.onsets(0.5);
    assert.ok(onsets instanceof Float64Array);
    assert.equal(onsets.length, 20);
    // Each detected start is quantized to a feature frame (512 samples at this rate).
    onsets.forEach((at, i) => assert.ok(Math.abs(at - (0.25 + 0.5 * i)) <= 512 / rate, String(at)));
    const quiet = new urg.AudioAnalysis(new Float32Array(rate), 1, rate);
    assert.equal(quiet.onsets(0).length, 0);
    quiet.free();
    const tempo = JSON.parse(beat.tempo(0, 10, 100));
    assert.ok(Math.abs(tempo.bpm - 120) < 0.1, JSON.stringify(tempo));
    assert.ok(Math.abs(tempo.offset - 0.25) < 0.01, JSON.stringify(tempo));
    beat.free();
}
assert.match(JSON.parse(urg.expressionValue("sin(", 0, 0, 1)).error, /the end/);
{
    const reactions = new urg.Reactions();
    reactions.hit(1);
    reactions.hit(2);
    reactions.miss(3);
    const inputs = JSON.parse(reactions.inputsAt(2.5));
    assert.deepEqual([inputs.b, inputs.combo, inputs.hit, inputs.miss], [2.5, 2, 0.5, 1000000]);
    const flash = JSON.parse(urg.expressionValue("exp(-hit * 2)", 0, 0, 1, reactions.inputsAt(2.5)));
    assert.ok(Math.abs(flash.value - Math.exp(-1)) < 1e-12);
    assert.equal(flash.reactive, true);
    reactions.forgetAfter(1);
    assert.equal(JSON.parse(reactions.inputsAt(5)).combo, 1);
    assert.throws(() => urg.expressionValue("p", 0, 0, 1, "{\"streak\": 1}"), /inputs are not/);
    reactions.free();
}
{
    const cues = JSON.stringify([
        { sound: "tick", trigger: { kind: "beats", every: 1, from: 0 } },
        { sound: "clap", trigger: { kind: "tags", tags: ["note"] } },
    ]);
    const plays = JSON.parse(urg.audioCues(cues, '[{"beat": 0.5, "tag": "note.tap"}]', 0, 2));
    assert.deepEqual(plays.map((play) => [play.beat, play.sound]), [[0, "tick"], [0.5, "clap"], [1, "tick"]]);
    assert.throws(() => urg.audioCues("[]", "{", 0, 1), /audioCues/);
}
assert.deepEqual(Array.from(urg.fontSubsets("Café 音楽")), [0, 0x69, 0x97]);
const syncSettings = JSON.stringify({ target: { kind: "official" }, categories: ["scores"], mode: "manual" });
assert.deepEqual(JSON.parse(urg.syncTiming(syncSettings, "wifi", true)), { timing: "now", problem: null });
assert.equal(JSON.parse(urg.syncTiming(syncSettings, "wifi", false)).timing, "idle");
assert.equal(urg.reconcileSync("library", "a", "a", "b"), "download");
assert.equal(urg.reconcileSync("scores", undefined, "b", "c"), "merge");
assert.throws(() => urg.reconcileSync("photos"), /invalid sync settings/);
const chartAccess = JSON.stringify({ owner: "rin", visibility: "users", granted: ["len"] });
assert.deepEqual(JSON.parse(urg.chartAccess(chartAccess, "len", true)), { can_open: true, is_listed: false });
assert.equal(JSON.parse(urg.chartAccess(chartAccess, undefined, true)).can_open, false);
assert.equal(urg.needsReview("on_public", "private", "public", false), true);
assert.throws(() => urg.needsReview("sometimes", "private", "public", false), /invalid chart access/);
const servers = JSON.stringify({ servers: [{ host: "a.example", allows_guests: true }], sync_targets: ["a.example"] });
assert.deepEqual(JSON.parse(urg.checkServers(servers)).sessions, [{ host: "a.example", session: { kind: "guest" } }]);
assert.deepEqual(
    JSON.parse(urg.uploadTargets(servers, "b.example")).map((upload) => upload.host),
    ["b.example", "a.example"],
);
assert.deepEqual(JSON.parse(urg.uploadTargets(servers)), []);
assert.throws(() => urg.checkServers("[1]"), /invalid server directory/);
const phiraInfo = new TextEncoder().encode("hitFx: [5, 6]\nholdAtlas: [50, 50]\nholdAtlasMH: [50, 110]\n");
const phiraPack = JSON.parse(urg.readPhiraPack(phiraInfo, JSON.stringify(["drag.png", "hit_fx.png"])));
assert.deepEqual(phiraPack.provides, ["notes", "effects"]);
assert.equal(phiraPack.info.hitFxDuration, 0.5);
assert.equal(phiraPack.perfect_color, "0xe1ffec9f");
assert.throws(() => urg.readPhiraPack(new TextEncoder().encode("name: x"), "[]"), /info.yml/);
assert.deepEqual(phiraPack.parts, ["drag", "hit_effect"]);
const skinReport = JSON.parse(urg.convertSkin(JSON.stringify(phiraPack.parts), "ring"));
assert.deepEqual(skinReport.converted, ["hit_effect"]);
assert.deepEqual(skinReport.filled.tap, { kind: "default" });
assert.deepEqual(skinReport.unused, ["drag"]);
assert.throws(() => urg.convertSkin("[]", "circle"), /invalid skin conversion/);
assert.deepEqual(JSON.parse(urg.packSheet(16, 64, 64, 4096)), { columns: 4, rows: 4, frame: [64, 64] });
assert.equal(JSON.parse(urg.packSheet(0, 64, 64, 4096)), null);

const presetView = JSON.parse(urg.readJudgePreset(JSON.stringify({ name: "Wide", ring: { windows: 1.5 } })));
assert.equal(presetView.preset.format, 1);
assert.equal(presetView.preset.ring.touch, "keys");
assert.equal(presetView.preset.ring.is_slide_skipping, true);
assert.deepEqual(presetView.problems, []);
assert.deepEqual(presetView.ring_mods, [{ mod: "windows", scale: 1.5 }]);
assert.deepEqual(presetView.lines_mods, []);
assert.equal(presetView.finger_radius, 0.05);
assert.ok(
    Math.abs(JSON.parse(urg.readJudgePreset(JSON.stringify({ touch_area: 1.5 }))).finger_radius - 0.075) < 1e-12,
);
assert.deepEqual(JSON.parse(urg.readJudgePreset(JSON.stringify({ touch_area: 1.5 }))).lines_mods, [
    { mod: "touch_area", scale: 1.5 },
]);
const presetRing = presetView.preset.ring;
checkRingOptions(
    1,
    presetRing.touch,
    presetRing.slide,
    undefined,
    presetRing.mode,
    presetRing.buttons,
    presetRing.strictness,
    presetRing.windows,
);
chart.free();
assert.deepEqual(JSON.parse(urg.readJudgePreset(JSON.stringify({ touch_area: 3 }))).problems, ["name", "touch_area"]);
assert.throws(() => urg.readJudgePreset(JSON.stringify({ format: 2 })), /newer/);

console.log("urg-wasm smoke test passed");
