// Compare the browser's serialized output against a separate CLI process, including all archive entries.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const pkg = resolve(process.argv[2]);
const cli = resolve(process.argv[3]);
const { default: init, WebDocument, WebArchive } = await import(pathToFileURL(resolve(pkg, "urg_client.js")));
await init({ module_or_path: await readFile(join(pkg, "urg_client_bg.wasm")) });

function compareFiles(actual, expected) {
    const browser = new WebArchive(actual);
    const native = new WebArchive(expected);
    try {
        const entries = native.names().sort();
        assert.deepEqual(browser.names().sort(), entries);
        for (const name of entries) {
            const left = browser.read(name);
            const right = native.read(name);
            const mismatch = left.findIndex((byte, index) => right[index] !== byte);
            assert.equal(mismatch, -1, `${name} differs at byte ${mismatch}`);
            assert.equal(left.length, right.length, name);
        }
        return entries.length;
    } finally {
        native.free();
        browser.free();
    }
}

// These codes are public host APIs. Check every warning, including severity and path, even though the CLI
// reads a filesystem and the WebAssembly library looks for attached bytes.
function compareDiagnostics(actual, expected, missing) {
    const unaffected = (items, code, message) => {
        const resources = items.filter(item => item.code === code);
        const warnings = missing.map(path => ({ severity: "warning", code, message: message(path) }));
        const byMessage = (a, b) => a.message.localeCompare(b.message);
        assert.deepEqual(resources.sort(byMessage), warnings.sort(byMessage));
        return items.filter(item => item.code !== code);
    };
    assert.deepEqual(
        unaffected(actual, "wasm.export.missing_resource",
            path => `resource \`${path}\` is not in the package: the chart holds no such file`),
        unaffected(expected, "cli.missing_resource", path => `resource \`${path}\` was not copied: not found`),
    );
}

function run(args, { accepted = [0], input } = {}) {
    const result = spawnSync(cli, args, { input, windowsHide: true, maxBuffer: 4 << 20, encoding: "utf8" });
    if (result.error) throw result.error;
    assert.ok(accepted.includes(result.status), `urg ${args.join(" ")} exited ${result.status}\n${result.stderr}`);
    return result.stdout;
}

// The reference is the converted playfield before the target encoder. Diffing against the input package
// would compare two different modes. Always inspect the bytes read by the player, even with a saved source.
function compareTiming(reference, file, check, encoding) {
    const { chart, written, field, timing } = check;
    // Bounds for these fixtures. PBC stores whole milliseconds, PEC and PGR round decimal positions.
    const tolerance = { pec: 0.0005, pgr: 0.00001, pbc: 0.5 }[encoding] ?? 0;
    const diff = JSON.parse(run([
        "diff", reference, file, "--json", "--as-written", "--timing", field,
        "--before-chart", chart, "--after-chart", written, "--tolerance-ms", String(tolerance),
    ], { accepted: [0, 1] }));
    assert.equal(diff.status, "matched", JSON.stringify(diff));
    assert.equal(diff.before_restored, false);
    assert.equal(diff.after_restored, false);
    assert.equal(diff.before_chart, chart);
    assert.equal(diff.after_chart, written);
    assert.equal(diff.field, field);
    for (const key of ["before", "after", "starts", "ends"]) assert.deepEqual(diff[key], timing[key], key);
    const { before, after, starts, ends } = timing;
    assert.ok(before.judged > 0);
    assert.equal(after.judged, before.judged);
    assert.equal(after.fake, encoding === "pgr" ? 0 : before.fake);
    const shift = Math.max(Math.abs(starts.delta_seconds), Math.abs(ends.delta_seconds));
    const ms = Number((shift * 1000).toPrecision(6));
    return `${after.judged} judged, ${before.fake} → ${after.fake} fake, max shift ${ms} ms`;
}

// Inspect each saved package both ways. The player sees the converted layout,
// while the opt-in reader should recover the original with its selected chart first.
function compareReaders(bytes, file, chart, field, expected = "restored") {
    for (const restore of [false, true]) {
        const copy = new WebDocument(bytes, undefined, undefined, restore);
        try {
            const { info, restoration } = JSON.parse(copy.inspect());
            const args = restore ? [] : ["--as-written"];
            assert.deepEqual(info, JSON.parse(run(["info", file, "--json", ...args])));
            assert.equal(restoration, restore ? expected : undefined);
            if (restoration === "restored") assert.equal(info.charts[0].id, chart);
            else assert.ok(info.charts[0][field]);
        } finally {
            copy.free();
        }
    }
}

async function compare(directory, { path, chart, to, strategy, encoding, missing = [] }) {
    const input = fileURLToPath(new URL(`../../../${path}`, import.meta.url));
    const bytes = await readFile(input);
    // A loose chart is supplied as bytes in both clients. Otherwise the CLI also searches sibling files.
    const archive = /\.(adx|pez)$/.test(path);
    const source = archive ? [input] : ["-"];
    const stdin = archive ? {} : { input: bytes };
    const file = join(directory, `converted.${to}`);
    const reportFile = join(directory, "report.json");
    const reference = join(directory, "reference.urc");
    const base = ["convert", ...source, "--chart", chart, "--strategy", strategy.replace("_", "-")];
    const field = to === "pez" ? "lines" : "ring";
    run([...base, "--to", "urc", "--playfield", field, "-o", reference], stdin);
    run([
        ...base, "--to", to, "--keep-source", "-o", file, "--report", reportFile,
        ...(encoding ? ["--pez-format", encoding] : []),
    ], stdin);
    const doc = new WebDocument(bytes);
    try {
        const result = doc.write(JSON.stringify({
            chart, to, keep_source: true, options: { strategy }, pez_format: encoding,
        }));
        const { report, check } = JSON.parse(result.details());
        const expected = JSON.parse(await readFile(reportFile, "utf8"));
        assert.equal(check.error, undefined);
        assert.equal(check.charts.length, 1);
        assert.equal(check.charts[0].chart, chart);
        assert.equal(check.charts[0].field, field);
        assert.deepEqual(report.summary, expected.summary);
        assert.deepEqual(report.by_code, expected.by_code);
        assert.equal(report.entries.length, expected.entries.length);
        for (const [index, entry] of expected.entries.entries()) assert.deepEqual(report.entries[index], entry);
        compareDiagnostics(report.diagnostics, expected.diagnostics, missing);
        const data = result.take();
        const count = compareFiles(data, await readFile(file));
        compareReaders(data, file, chart, field);
        if (["simai/features/maidata.txt", "rpe/features/chart.json"].some(name => path.endsWith("/" + name))) {
            // Only the optional original is unreadable. Both readers must still agree on the exported layout.
            const bad = Buffer.from(data);
            const central = bad.lastIndexOf("PK\x01\x02", bad.lastIndexOf("urg-source.json"));
            assert.ok(central > 0);
            bad[central + 16] ^= 1;
            const damaged = join(directory, `broken-source.${to}`);
            await writeFile(damaged, bad);
            compareReaders(bad, damaged, chart, field, "invalid");
        }
        const timing = compareTiming(reference, file, check.charts[0], encoding);
        console.log(`${count} files, ${expected.entries.length} changes, ${timing}`);
    } finally {
        doc.free();
    }
}

// Corrupt the music's expected checksum, then give the damaged entry an unreferenced name.
// Both hosts must preserve a recoverable chart and agree about which files belong in the new package.
async function compareRepacking(directory) {
    const chart = await readFile(new URL("../../../tests/samples/rpe/features/chart.json", import.meta.url));
    const source = new WebDocument(chart);
    const pack = JSON.stringify({ to: "urc-archive" });
    let intact;
    try {
        source.attach("music.ogg", new Uint8Array([1, 2, 3]));
        source.attach("illustration.png", new Uint8Array([4, 5, 6]));
        intact = Buffer.from(source.write(pack).take());
    } finally {
        source.free();
    }
    const damaged = Buffer.from(intact);
    const central = damaged.lastIndexOf("music.ogg") - 46;
    assert.equal(damaged.readUInt32LE(central), 0x02014b50);
    damaged[central + 16] ^= 1;
    const extra = Buffer.from(damaged);
    const local = extra.lastIndexOf("music.ogg", central - 1) - 30;
    assert.equal(extra.readUInt32LE(local), 0x04034b50);
    extra.write("extra.ogg", central + 46);
    extra.write("extra.ogg", local + 30);
    for (const [label, input] of Object.entries({ intact, damaged, extra })) {
        const doc = new WebDocument(input);
        try {
            const file = join(directory, label + ".urc");
            const args = ["convert", "-", "--to", "urc", "-o"];
            run([...args, file + ".json"], { input });
            const bare = doc.write(JSON.stringify({ to: "urc" })).take();
            assert.deepEqual(Buffer.from(bare), await readFile(file + ".json"));
            if (label === "damaged") {
                run([...args, file], { input, accepted: [1] });
                await assert.rejects(readFile(file), { code: "ENOENT" });
                assert.throws(() => doc.write(pack), /music\.ogg/);
            } else {
                run([...args, file], { input });
                const count = compareFiles(doc.write(pack).take(), await readFile(file));
                assert.equal(count, label === "extra" ? 2 : 3);
            }
        } finally {
            doc.free();
        }
    }
    console.log("Verified plain URC and repacking with intact, damaged and unrelated entries.");
}

async function comparePezWithoutInfo(directory) {
    const chart = await readFile(new URL("../../../tests/samples/rpe/features/chart.json", import.meta.url));
    const source = new WebDocument(chart);
    const name = "song.PEZ";
    const file = join(directory, name);
    let bytes;
    try {
        bytes = Buffer.from(source.write(JSON.stringify({ to: "pez" })).take());
    } finally {
        source.free();
    }
    const local = bytes.indexOf("info.yml");
    const central = bytes.lastIndexOf("info.yml");
    assert.ok(local > 0 && central > local);
    for (const offset of [local, central]) bytes.write("meta.bin", offset);
    await writeFile(file, bytes);
    const doc = new WebDocument(bytes, undefined, undefined, false, name, false);
    try {
        const { info } = JSON.parse(doc.inspect());
        assert.equal(info.source_format, "pez");
        assert.deepEqual(info, JSON.parse(run(["info", file, "--json", "--as-written"])));
        const archive = join(directory, "song.urc");
        run(["convert", file, "--as-written", "--to", "urc", "-o", archive]);
        compareFiles(doc.write(JSON.stringify({ to: "urc-archive" })).take(), await readFile(archive));
    } finally {
        doc.free();
    }
    console.log("Verified PEZ without metadata against the CLI, including the repacked URC.");
}

const directory = await mkdtemp(join(tmpdir(), "urg-repack-parity-"));
try {
    await compareRepacking(directory);
    await comparePezWithoutInfo(directory);
} finally {
    await rm(directory, { recursive: true, force: true });
}

const adx = "assets/songs/unary/Unary.adx";
const ring = { to: "pez", strategy: "best_effort" };
const lines = { to: "adx", chart: "chart", strategy: "gameplay" };
const cases = [
    ...["basic", "advanced", "expert", "master"].map(chart => ({ ...ring, path: adx, chart, encoding: "rpe" })),
    ...[undefined, "pec", "pgr", "pbc"].map(encoding => ({
        path: adx, to: "pez", chart: "remaster", strategy: "presentation", encoding,
    })),
    { ...lines, path: "assets/songs/unary/Unary.pez" },
    { ...ring, path: "tests/samples/simai/features/maidata.txt", chart: "expert" },
    { ...ring, path: "tests/samples/simai/tempo/maidata.txt", chart: "master", strategy: "presentation" },
    { ...ring, path: "tests/samples/majsimai/features/maidata.txt", chart: "master", strategy: "presentation" },
    { ...ring, path: "tests/samples/ma2/features/chart.ma2", chart: "chart" },
    { ...lines, path: "tests/samples/rpe/features/chart.json", missing: ["music.ogg", "illustration.png"] },
    { ...lines, path: "tests/samples/pgr/features/chart.json" },
    { ...lines, path: "tests/samples/pec/features/chart.pec" },
    { ...lines, path: "tests/samples/pbc/features/chart.pbc", missing: ["line2.png"] },
];

for (const entry of cases) {
    const { path, chart, to, strategy, encoding } = entry;
    console.log(`${path} (${chart}) → ${to}${encoding ? "/" + encoding : ""}, ${strategy}`);
    const directory = await mkdtemp(join(tmpdir(), "urg-player-parity-"));
    try {
        await compare(directory, entry);
    } finally {
        await rm(directory, { recursive: true, force: true });
    }
}
