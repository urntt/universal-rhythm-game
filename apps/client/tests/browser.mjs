// Exercise the actual browser bindings in Node without a server, audio device or GPU.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { checkWebm } from "./webm-cases.mjs";

const pkg = resolve(process.argv[2]);
const { loopEnd, MediaClock } = await import(pathToFileURL(resolve(pkg, "../media-clock.mjs")));
const { ArchiveDownloads } = await import(pathToFileURL(resolve(pkg, "../archives.mjs")));
const bindings = await import(pathToFileURL(resolve(pkg, "urg_client.js")));
const { default: init, WebDocument, WebArchive, WebBackupFiles, WebBackupWriter } = bindings;
await init({ module_or_path: await readFile(resolve(pkg, "urg_client_bg.wasm")) });
const song = (file) => readFile(new URL("../../../assets/songs/unary/" + file, import.meta.url));
await backupVector();
checkWebm(WebDocument);

async function backupVector() {
    const vector = JSON.parse(await readFile(new URL("./backup-vector.json", import.meta.url)));
    const chart = new TextEncoder().encode(vector.chart);
    const music = new TextEncoder().encode(vector.music);
    const document = new WebDocument(chart, "simai", undefined, false, "maidata.txt");
    document.attach("track.ogg", music);
    const preview = document.preview();
    assert.throws(() => preview.record(NaN));
    const entry = JSON.parse(preview.record(10));
    preview.free();
    entry.card.favorite = entry.managed = true;
    entry.selected = entry.ids[0];
    const selected = { settings: true, library: true, originals: true };
    const request = JSON.stringify({ now: 12, preferences: vector.preferences, selected, entries: [entry] });
    const bytes = new Uint8Array(16384);
    const writer = new WebBackupWriter({ writeAt: (at, data) => bytes.set(data, at) }, request);
    for (let i = 0; i < 2; ++i) {
        const file = JSON.parse(writer.next_file());
        writer.append(file.bytes === music.length ? music : chart);
    }
    assert.equal(writer.next_file(), undefined);
    const length = writer.finish();
    assert.ok(length < bytes.length);
    const input = new WebBackupFiles();
    input.add({
        readAt(at, size) {
            assert.ok(at >= 0 && at + size <= length);
            return bytes.subarray(at, at + size);
        },
    }, length);
    const backup = input.inspect();
    try {
        const description = JSON.parse(backup.describe());
        assert.deepEqual(description.ids, [vector.manifest]);
        assert.deepEqual(description.snapshot.preferences, vector.preferences);
        assert.deepEqual(description.snapshot.entries, [entry]);
        assert.deepEqual(backup.original(entry.package.files[0].hash), chart);
    } finally {
        backup.free();
    }
    for (const readAt of [() => new Uint8Array(), () => { throw Error("unavailable"); }]) {
        const files = new WebBackupFiles();
        files.add({ readAt }, length);
        assert.throws(() => files.inspect());
    }
    assert.throws(() => new WebBackupWriter({ writeAt() { throw Error("full"); } }, request));
}

const chart = new WebDocument(await song("Unary.adx")).preview("remaster");
for (let frame = 0; frame < 100; frame++) {
    const timing = chart.record_frame(frame * 10, 4);
    if (frame === 50) assert.equal(JSON.parse(timing).low, null);
    else assert.equal(timing, undefined);
}
const measured = JSON.parse(chart.record_frame(1200, 4));
assert.equal(measured.samples, 100);
assert.equal(measured.stutters, 1);
assert.equal(measured.graph.length, 60);
assert.equal(measured.graph.at(-1).stutter, true);
assert.equal(Math.round(measured.graph.at(-1).ms), 210);
assert.equal(Math.round(measured.workMs), 4);
assert.ok(measured.low > 98 && measured.low <= 100);
let origin = 2000;
for (const invalid of [[], [1], [NaN, 1], [1, -1], [Infinity, 2]]) {
    assert.equal(chart.record_frame(...invalid), undefined);
    assert.equal(chart.record_frame(origin, 1), undefined);
    assert.equal(chart.record_frame(origin, 1), undefined);
    const report = JSON.parse(chart.record_frame(origin + 500, 2));
    origin += 1000;
    assert.equal(report.samples, 2);
    assert.equal(report.fps, 4);
    assert.equal(report.stutters, null);
    assert.deepEqual(report.graph, []);
}
chart.record_frame();
const info = () => JSON.parse(chart.describe());
const state = (cmd, now, a = 0, b = 0) => JSON.parse(chart.control(cmd, now, a, b));
const render = (now, at) => {
    const data = chart.draw(now, at, 1000, 700);
    const hud = JSON.parse(chart.hud());
    assert.equal(data.length % 12, 0);
    assert.ok(data.every(Number.isFinite));
    assert.equal(hud.truncated, false);
    return { data, hud };
};

try {
    const adx = info();
    assert.equal(adx.title, "Unary");
    assert.equal(adx.charts.length, 5);
    assert.equal(adx.sounds.length, 1111);
    assert.equal(adx.mapping, null);
    assert.ok(chart.resource(adx.media.music).byteLength > 1_000_000);
    assert.equal(chart.resource("outside.ogg"), undefined);
    state("rate", 0, 0.75);
    state("loop", 0, 10, 12);
    state("play", 0);
    const before = render(15);
    assert.equal(before.hud.at, 11.25);
    // A time-only wake needs the same lap and corrected video time as a draw,
    // including clamping at an edge or skipping more than one entire lap.
    for (const [now, offset] of [[15, 0.1], [15.99, 0.2], [16.0, -0.2], [22.25, 0.03]]) {
        const head = JSON.parse(chart.control("state", now, 0, 0, offset));
        chart.draw(now, undefined, 1000, 700, undefined, offset);
        const hud = JSON.parse(chart.hud());
        for (const key of ["position", "visual", "visualWait", "visualEnd", "laps"]) {
            assert.equal(head[key], hud[key]);
        }
        assert.ok(head.visualEnd > 11.999 && head.visualEnd < 12);
        assert.ok(Math.abs(head.visualWait - (now === 16 ? 0.15 : 0)) < 1e-9);
        if (now === 15.99) assert.equal(head.visual, head.visualEnd);
    }
    // The music has crossed B, but the request is still in lap 0. When the
    // reply arrives after B, the next state must take us straight to lap 1.
    chart.draw(15.999, 12.0005, 1000, 700, 0, 0);
    const rejected = JSON.parse(chart.hud());
    assert.equal(rejected.resync, true);
    assert.equal(rejected.laps, 0);
    assert.equal(rejected.at, rejected.position);
    const stop = 15.999 + (loopEnd(rejected) - rejected.position) / rejected.rate;
    assert.ok(Math.abs(stop - 16) < 1e-9);
    const wrapped = state("state", stop + 0.005);
    assert.equal(wrapped.laps, 1);
    assert.ok(Math.abs(wrapped.position - 10.00375) < 1e-9);
    assert.ok(before.data.length > 0);
    chart.layout("lines", "{}");
    assert.equal(info().mapping.source_objects, 1022);
    assert.equal(render(15).hud.playing, true);
    chart.layout("ring", "{}");
    assert.deepEqual(render(15), before);
    state("pause", 15);
    assert.equal(render(25).hud.at, 11.25);
    assert.equal(render(26, 11.3).hud.at, 11.25);
    assert.equal(state("auto", 27, 0).auto, false);
    assert.equal(render(27).hud.score, null);
    assert.throws(() => chart.select("unknown"));
    assert.equal(info().id, "remaster");
    chart.select("basic");
    assert.equal(info().id, "basic");
    assert.equal(state("state", 28).playing, false);
    followMusic();
} finally {
    chart.free();
}

// Use the shipped host clock and the actual Rust guard with delayed worker replies.
function followMusic() {
    const clock = new MediaClock();
    const start = 30;
    const rate = 1.5;
    state("rate", start, rate);
    state("seek", start, 0);
    state("play", start);
    function sample(elapsed, played) {
        const wall = start + elapsed;
        const now = clock.read(wall);
        const audible = played * rate * 0.98;
        chart.draw(now, audible, 390, 740, 0, 0.2);
        const hud = JSON.parse(chart.hud());
        clock.follow(hud, { now, wall, audible }, wall + 0.03);
        return hud;
    }
    for (let tick = 1; tick <= 120; ++tick) {
        const elapsed = tick / 4;
        const hud = sample(elapsed, elapsed);
        assert.equal(hud.resync, false);
        assert.equal(hud.at, elapsed * rate * 0.98);
        assert.ok(Math.abs(hud.at - hud.position) / rate < 0.04);
        assert.equal(hud.visual, hud.at + rate * 0.2);
    }
    assert.equal(sample(30.05, 30).resync, false);
    assert.equal(sample(30.25, 30).resync, true);
    const stopped = state("pause", clock.read(start + 30.5));
    assert.equal(render(clock.read(start + 33), 0).hud.at, stopped.position);
}

const pez = new WebDocument(await song("Unary.pez")).preview();
try {
    const meta = JSON.parse(pez.describe());
    assert.equal(meta.field, "lines");
    assert.equal(meta.sounds.length, 1024);
    assert.equal(meta.bars.length, 70);
    for (const direction of [1, -1]) {
        for (let i = 0; i < meta.bars.length; i++) {
            const bar = direction === 1 ? i : meta.bars.length - 1 - i;
            if (!i) pez.control("seek", 0, meta.bars[bar], 0);
            else pez.control("measures", 0, direction, 0);
            pez.draw(0, undefined, 960, 640);
            const { at, measure, beat } = JSON.parse(pez.hud());
            assert.deepEqual([at, measure, beat], [meta.bars[bar], bar, 0], "stepping to bar " + bar);
            pez.control("beats", 0, 1, 0);
            pez.draw(0, undefined, 960, 640);
            const next = JSON.parse(pez.hud());
            assert.deepEqual([next.measure, next.beat], [bar, 1]);
            pez.control("beats", 0, -1, 0);
        }
    }
    pez.control("seek", 0, meta.end, 0);
    pez.draw(0, undefined, 390, 740);
    assert.equal(JSON.parse(pez.hud()).score, 1_000_000);
} finally {
    pez.free();
}

const doc = new WebDocument(await song("Unary.adx"));
try {
    const input = JSON.parse(doc.inspect());
    assert.equal(input.info.charts.length, 5);
    assert.deepEqual(input.missing, []);
    assert.throws(() => doc.write('{"to":"rpe"}'), /select one difficulty/);
    const file = doc.write(JSON.stringify({
        to: "pez", keep_source: true, chart: "remaster", options: { strategy: "presentation" },
    }));
    const { format, report, check } = JSON.parse(file.details());
    assert.equal(format, "pez");
    assert.equal(report.summary.source_objects, 1022);
    assert.equal(check.charts[0].timing.after.judged, 1770);
    assert.equal(check.charts[0].timing.after.fake, 234);
    assert.ok(file.html().includes("html"));
    const written = file.take();
    const preview = new WebDocument(written, format).preview();
    assert.equal(JSON.parse(preview.describe()).sounds.length, 1770);
    preview.free();
    const restore = new WebDocument(written, format, undefined, true);
    assert.ok(JSON.parse(restore.inspect()).info.charts.some((c) => c.id === "remaster" && c.ring));
    restore.free();
    const archive = new WebArchive(written);
    assert.ok(archive.names().includes("urg-source.json"));
    assert.ok(archive.read("urg-source.json").length > 1000);
    assert.throws(() => archive.read("missing"));
    const entries = JSON.parse(archive.verify());
    assert.deepEqual(entries.map(([name]) => name), archive.names());
    let attempts = 0;
    assert.throws(() => archive.copyTo("urg-source.json", { writeAt() { ++attempts; throw Error("full"); } }));
    assert.equal(attempts, 1);
    for (const [name, size] of entries) {
        let position = 0;
        let largest = 0;
        const bytes = new Uint8Array(size);
        archive.copyTo(name, { writeAt(at, block) {
            assert.equal(at, position);
            bytes.set(block, at);
            position += block.length;
            largest = Math.max(largest, block.length);
        } });
        assert.equal(position, size);
        assert.ok(largest <= 1024 * 1024);
        assert.deepEqual(bytes, archive.read(name));
    }
    const downloads = new ArchiveDownloads();
    const first = downloads.open(10, written);
    assert.deepEqual(first.files, entries.map(([name, size]) => ({ name, size })));
    const original = "urg-source.json";
    const blob = downloads.file(10, original);
    assert.deepEqual(new Uint8Array(await blob.arrayBuffer()), archive.read(original));
    downloads.open(11, written);
    downloads.close(10);
    assert.throws(() => downloads.file(10, original));
    assert.equal(downloads.file(11, original).size, blob.size);
    assert.throws(() => downloads.file(11, "missing"));
    const damaged = Buffer.from(written);
    const header = damaged.lastIndexOf(original) - 46;
    assert.equal(damaged.readUInt32LE(header), 0x02014b50);
    damaged[header + 16] ^= 1;
    assert.throws(() => downloads.open(12, damaged), /urg-source\.json/);
    assert.throws(() => downloads.file(11, original));
    downloads.open(13, written);
    downloads.close(13);
    assert.throws(() => downloads.file(13, original));
    archive.free();
    const packed = new WebArchive(doc.write('{"to":"urc-archive"}').take());
    const urc = new WebDocument(packed.read("urc.json"));
    assert.equal(JSON.parse(urc.inspect()).info.charts.length, 5);
    for (const path of packed.names().filter((name) => name !== "urc.json")) {
        urc.attach(path, packed.read(path));
    }
    assert.deepEqual(JSON.parse(urc.inspect()).missing, []);
    urc.free();
    packed.free();
} finally {
    doc.free();
}
console.log("Browser playback, conversion and package checks passed for Unary");

// The URG readback can be exact even when the destination player merges two tempo keys.
const closeKeys = new TextEncoder().encode("150\nbp 0 120\nbp 64 0.00012\nbp 64.000001 120\nn1 0 65 0 1 0\n");
const precise = new WebDocument(closeKeys, "pec");
try {
    for (const settings of [{ to: "pec" }, { to: "pez", pez_format: "pec", keep_source: true }]) {
        const strict = { ...settings, options: { strategy: "strict" } };
        assert.throws(() => precise.write(JSON.stringify(strict)), (error) => {
            assert.equal(error.strictCode, "pec.export.phira_beat_collision");
            assert.match(error.message, /pec\.export\.phira_beat_collision.*64.*64\.000001/);
            return true;
        });
        const output = precise.write(JSON.stringify(settings));
        const { report, check } = JSON.parse(output.details());
        assert.ok(report.diagnostics.some(item => item.code === "pec.export.phira_beat_collision"));
        const { after, starts } = check.charts[0].timing;
        assert.equal(starts.delta_seconds, 0);
        assert.equal(after.first_start_seconds, 32.9999995);
        const bytes = output.take();
        const archive = settings.to === "pez" ? new WebArchive(bytes) : undefined;
        try {
            const text = new TextDecoder().decode(archive ? archive.read("chart.pec") : bytes);
            assert.ok(text.includes("bp 64 0.00012\nbp 64.000001 120\n"));
        } finally {
            archive?.free();
        }
    }
} finally {
    precise.free();
}

const inputs = [
    ["simai", "maidata.txt"], ["ma2", "chart.ma2"], ["rpe", "chart.json"],
    ["pec", "chart.pec"], ["pgr", "chart.json"], ["pbc", "chart.pbc"],
];
for (const [format, file] of inputs) {
    const path = new URL("../".repeat(3) + "tests/samples/" + format + "/features/" + file, import.meta.url);
    const input = new WebDocument(await readFile(path));
    const meta = JSON.parse(input.inspect());
    assert.equal(meta.info.source_format, format);
    const packed = input.write('{"to":"urc-archive"}').take();
    for (const test of [input, new WebDocument(packed)]) {
        const preview = test.preview();
        try {
            const native = JSON.parse(preview.describe());
            assert.ok(native.sounds.length > 0);
            preview.control("seek", 0, native.sounds[0][0], 0);
            const draw = () => preview.draw(0, undefined, 720, 405);
            const original = draw();
            assert.ok(original.every(Number.isFinite) && original.length > 0, format);
            preview.layout(native.field === "lines" ? "ring" : "lines", "{}");
            assert.ok(draw().every(Number.isFinite));
            preview.layout(native.field, "{}");
            assert.deepEqual(draw(), original);
        } finally {
            preview.free();
        }
    }
}

const maj = new URL("../../../tests/samples/majsimai/features/maidata.txt", import.meta.url);
const input = new WebDocument(await readFile(maj));
assert.equal(JSON.parse(input.inspect()).info.charts[0].meters.length, 2);
const meter = input.preview();
const paths = JSON.parse(meter.describe());
assert.equal(paths.start, -0.25);
assert.deepEqual(paths.tempo, [[-0.25, 120], [5.75, 150]]);
assert.deepEqual(paths.bars, [-0.25, 1.25, 2.75, 4.25, 5.75, 7.35, 8.95, 10.55, 12.15]);
// A longer track can arrive after describe(). A shorter replacement must remove its extra measures.
assert.equal(paths.end, 12.55);
const longer = JSON.parse(meter.control("audio", 0, 16, 0));
assert.equal(longer.end, 16);
assert.deepEqual(longer.grid, { bars: [...paths.bars, 13.75, 15.35], tempo: paths.tempo });
assert.equal(JSON.parse(meter.control("state", 0, 0, 0)).grid, undefined);
assert.equal(JSON.parse(meter.control("audio", 0, 16, 0)).grid, undefined);
const shorter = JSON.parse(meter.control("audio", 0, 4, 0));
assert.equal(shorter.end, paths.end);
assert.deepEqual(shorter.grid, { bars: paths.bars, tempo: paths.tempo });
assert.equal(paths.sounds.length, 23);
assert.equal(paths.sounds.filter((cue) => cue[2] === 1).length, 7);
assert.deepEqual(paths.sounds.at(-1), [9.35, 10.55, 1, -1, 1]);
for (const [at, combo] of [[6.55, 16], [7.35, 18]]) {
    assert.equal(paths.sounds.filter((cue) => cue[1] === at).length, 2);
    meter.control("seek", 0, at, 0);
    meter.draw(0, undefined, 720, 405);
    assert.equal(JSON.parse(meter.hud()).combo, combo);
}
meter.free();
console.log("Both views passed for the hand-written samples, packed URC and MajSimai paths");
