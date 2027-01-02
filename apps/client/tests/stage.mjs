// Compare the native stage output to the compiled player Worker bindings, before rasterization.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { isDeepStrictEqual } from "node:util";

const pkg = resolve(process.argv[2]);
const { default: init, WebDocument } = await import(pathToFileURL(resolve(pkg, "urg_client.js")));
await init({ module_or_path: await readFile(resolve(pkg, "urg_client_bg.wasm")) });
const cases = (await readFile(process.argv[3], "utf8")).trim().split(/\r?\n/).map((line) => JSON.parse(line));

function compare(actual, expected, where) {
    assert.equal(actual.length, expected.length, where);
    for (let index = 0; index < expected.length; index++) {
        const value = expected[index];
        if (Array.isArray(value)) compare(actual[index], value, where + "/" + index);
        // The native fixture serializes f32 positions as decimal text. Allow platform math and rounding.
        else if (typeof value === "number") {
            const delta = Math.abs(actual[index] - value);
            if (!(delta <= 0.0001 + Math.abs(value) * 1e-6)) {
                assert.fail(`${where} [${index}] expected ${value}, received ${actual[index]}`);
            }
        } else assert.equal(actual[index], value, where);
    }
}

async function open({ file, id, to }) {
    const data = await readFile(new URL("../../../" + file, import.meta.url));
    const original = new WebDocument(data);
    if (!to) return original.preview(id);
    try {
        const output = original.write(JSON.stringify({ to }));
        assert.ok(JSON.parse(output.details()).check.charts.length > 0);
        return new WebDocument(output.take()).preview(id);
    } finally {
        original.free();
    }
}

function checkView(player, view, name) {
    player.layout(view.field, JSON.stringify(view.options));
    const actual = JSON.parse(player.describe());
    for (const key of ["title", "artist", "format", "id", "field", "mapping"]) {
        assert.deepEqual(actual[key], view[key], name + " " + key);
    }
    assert.ok(actual.sounds.length > 0, name);
    for (const key of ["start", "end", "tempo", "bars"]) assert.deepEqual(actual[key], view[key], name + " " + key);
    assert.equal(actual.sounds.length, view.sounds.length, name);
    assert.deepEqual(actual.fireworkTimes, view.fireworkTimes, name + " firework times");
    assert.deepEqual(actual.touchHolds, view.touchHolds, name + " touch hold intervals");
    view.sounds.forEach((cue, i) => assert.deepEqual(actual.sounds[i], cue, name + " sound " + i));
}

let looped = 0;
let changedLabels = 0;
function checkLoop(player, view, frame, direct, data, where) {
    // Form B with the same operation used by the transport. The first return is exact
    // even for a hit whose chart time cannot be expressed in binary fractions.
    const { size, rate, at, loopSeconds: dt } = frame;
    if (dt === null) return;
    assert.ok(Number.isFinite(dt) && dt > 0, where);
    const end = at + dt * rate;
    assert.ok(at < end && end <= view.end, where);
    const expected = [at, end];
    const checkReturn = (when, speed, audible, reference, step) => {
        const returned = player.draw(when, audible, ...size, 0, 0);
        const result = JSON.parse(player.hud());
        const atStep = where + " " + step;
        assert.deepEqual(result.loop, expected, atStep);
        assert.equal(result.laps, 1, atStep);
        assert.equal(result.rate, speed, atStep);
        assert.equal(result.playing, true, atStep);
        assert.equal(result.ended, false, atStep);
        assert.equal(result.resync, audible !== undefined, atStep);
        const keys = ["at", "visual", "measure", "beat", "combo", "last", "score", "fixed", "truncated"];
        for (const key of keys) {
            assert.deepEqual(result[key], direct[key], atStep + " " + key);
        }
        assert.equal(reference.hud.rate, speed, atStep);
        assert.deepEqual(result.labels, reference.hud.labels, atStep + " labels");
        assert.deepEqual(result.grade, reference.hud.grade, atStep + " combo grade");
        assert.ok(isDeepStrictEqual(returned, reference.data), atStep + " geometry");
    };

    // Labels, flashes and trails use real-time durations. Keep the whole frame at each reference speed.
    player.control("rate", 0, 2 * rate, 0);
    const faster = { data: player.draw(0, undefined, ...size), hud: JSON.parse(player.hud()) };
    if (!isDeepStrictEqual(faster.hud.labels, direct.labels)) changedLabels++;
    player.control("rate", 0, rate, 0);
    // Set B first. An output cursor from the preceding lap must not advance the demo.
    player.control("beginLoop", 0, end, at);
    player.control("play", 0, 0, 0);
    player.draw(dt / 2, undefined, ...size);
    const middle = (at + end) / 2;
    checkReturn(dt, rate, middle, { data, hud: direct }, "after wrapping");
    // The same cursor tagged with the current lap can drive playback once audio has started.
    player.draw(dt, middle, ...size, 1, 0);
    const current = JSON.parse(player.hud());
    assert.equal(current.resync, at < 0, where);
    assert.equal(current.at, at < 0 ? at : middle, where);
    assert.equal(current.visual, current.at, where);
    assert.equal(current.position, at, where);
    // Seek forward, then back to the start. Double the rate and make another pass.
    player.control("seek", dt, middle, 0);
    player.draw(dt, undefined, ...size);
    player.control("seek", dt, at, 0);
    player.control("rate", dt, 2 * rate, 0);
    const next = dt + dt / 2;
    checkReturn(next, 2 * rate, undefined, faster, "after rewinding and changing rate");
    player.control("pause", next, 0, 0);
    player.control("clearLoop", next, 0, 0);
    player.control("rate", next, rate, 0);
    looped++;
}

let frames = 0;
let moving = 0;
let shapes = 0;
function checkFrame(player, view, frame, name) {
    const { size, rate, scroll, at } = frame;
    const where = [name, size.join("x"), rate, scroll, "at", at].join(" ");
    player.control("rate", 0, rate, 0);
    player.control("scroll", 0, scroll, 0);
    player.control("seek", 0, at, 0);
    // Request one measured frame. The later unsampled draw must have identical geometry.
    player.record_frame();
    player.record_frame(0, 0);
    assert.ok(player.record_frame(500, 0), where);
    const data = player.draw(0, undefined, ...size);
    const hud = JSON.parse(player.hud());
    assert.equal(hud.at, at, where);
    assert.ok(Number.isInteger(hud.visibleNotes) && hud.visibleNotes <= data.length / 12, where);
    assert.equal(hud.visibleNotes, frame.visibleNotes, where);
    compare(hud.inset, frame.inset, where + " viewport");
    assert.ok(Number.isInteger(hud.fixed) && hud.fixed >= 0 && hud.fixed * 12 <= data.length, where);
    assert.equal(hud.fixed > 0, view.field === "ring", where);
    assert.equal(hud.measure, frame.measure, where);
    assert.equal(hud.combo, frame.combo, where);
    assert.equal(hud.truncated, false, where);
    assert.equal(frame.truncated, false, where);
    assert.equal(hud.last, frame.last, where);
    assert.equal(hud.beat, frame.beat, where);
    assert.equal(hud.score, frame.score, where);
    compare(data, frame.data, where);
    compare(hud.labels.map((l) => [l.text, l.x, l.y, l.angle, l.size, l.scale, l.color, l.opacity]),
        frame.labels, where);
    shapes += data.length / 12;
    frames++;
    checkLoop(player, view, frame, hud, data, where);

    // Advance in real time from an earlier position, switching away and back mid-playback.
    // Use an exactly representable interval so the two samples land on the same side of a hit.
    const dt = 0.125;
    const before = at - dt * rate;
    if (before < view.start || before + dt * rate !== at) return;
    player.control("seek", 0, before, 0);
    player.control("play", 0, 0, 0);
    player.layout(view.field === "ring" ? "lines" : "ring", "{}");
    player.draw(dt / 2, undefined, ...size);
    player.layout(view.field, JSON.stringify(view.options));
    const later = player.draw(dt, undefined, ...size);
    const playing = JSON.parse(player.hud());
    assert.ok(!("visibleNotes" in playing), where);
    assert.equal(playing.at, at, where);
    assert.equal(playing.combo, hud.combo, where);
    assert.equal(playing.score, hud.score, where);
    assert.deepEqual(playing.labels, hud.labels, where);
    assert.deepEqual(playing.grade, hud.grade, where);
    assert.ok(isDeepStrictEqual(later, data), where + " after advancing");
    player.control("pause", dt, 0, 0);
    moving++;
}

let key;
let player;
const views = new Map();
const sources = new Set();
const variants = new Set();
try {
    for (const { to, format, ...view } of cases) {
        const { file, id, field } = view;
        const source = [file, to ?? "original"].join(" ");
        const settings = JSON.stringify(view.options);
        const variant = [source, id, field, settings].join(" ");
        assert.ok(!variants.has(variant), "duplicate " + variant);
        variants.add(variant);
        if (key !== source) {
            player?.free();
            player = undefined;
            player = await open({ file, id, to });
            key = source;
        } else player.select(id);
        checkView(player, { ...view, format }, variant);
        const rates = new Set(view.frames.map((frame) => frame.rate));
        const checked = view.frames.filter((frame) => frame.loopSeconds !== null);
        assert.deepEqual(new Set(checked.map((frame) => frame.rate)), rates, variant + " missing loop coverage");
        for (const frame of view.frames) checkFrame(player, view, frame, variant);
        // A URC should retain the complete result, including negative time, paths and line events.
        const group = [file, id, field, settings].join(" ");
        if (views.has(group)) assert.ok(isDeepStrictEqual(view, views.get(group)), variant + " after URC round trip");
        views.set(group, view);
        sources.add(source);
    }
} finally {
    player?.free();
}
assert.equal(sources.size, 10 * 3);
assert.equal(views.size, 14 * 2 + 2);
assert.equal(cases.filter((view) => view.options.flicks === "line" && view.options.drags === "key").length, 3);
assert.equal(cases.filter((view) => view.options.flicks === "key" && view.options.drags === "line").length, 3);
assert.equal(cases.length, views.size * 3);
assert.ok(cases.every((view) => view.frames.length >= 20));
for (const sample of ["majsimai", "ma2"]) {
    const connected = cases.filter((view) => view.file.includes("/" + sample + "/"));
    assert.equal(connected.length, 6);
    assert.ok(connected.every((view) => view.frames.length >= 26), sample + " joint missing");
}
const tempoCases = cases.filter((view) => view.file.includes("/simai/tempo/"));
assert.equal(tempoCases.length, 6);
for (const view of tempoCases) {
    assert.deepEqual(view.tempo, [[0, 120], [1, 480], [3, 120], [5, 480]]);
    for (const boundary of [1, 3, 5]) {
        for (const at of [boundary - 0.001, boundary, boundary + 0.001]) {
            assert.equal(view.frames.filter((frame) => frame.at === at).length, 2);
        }
    }
}
assert.ok(changedLabels > 0, "need a loop with rate-dependent judgment labels");
assert.ok(moving > frames / 2 && looped > frames / 2 && shapes > 0);
console.log(looped + " frames match after looping, seeking back and changing rate");
console.log(`${frames} frames and ${shapes} shapes match across native and Wasm, ${moving} also after live switching`);
