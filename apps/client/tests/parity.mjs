// Compare the browser's serialized output against a separate CLI process, including all archive entries.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtemp, readFile, rm } from "node:fs/promises";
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

async function compare(directory, from, chart, to, strategy) {
    const input = fileURLToPath(new URL(`../../../assets/songs/unary/Unary.${from}`, import.meta.url));
    const file = join(directory, `converted.${to}`);
    const reportFile = join(directory, `${to}.json`);
    execFileSync(cli, [
        "convert", input, "--to", to, "--chart", chart, "--strategy", strategy,
        "--keep-source", "-o", file, "--report", reportFile,
    ], { windowsHide: true, maxBuffer: 4 << 20, stdio: "pipe" });
    const doc = new WebDocument(await readFile(input));
    try {
        const result = doc.write(JSON.stringify({ chart, to, keep_source: true, options: { strategy } }));
        const { report, check } = JSON.parse(result.details());
        const expected = JSON.parse(await readFile(reportFile, "utf8"));
        assert.equal(check.error, undefined);
        assert.equal(check.charts.length, 1);
        assert.deepEqual(report.summary, expected.summary);
        assert.deepEqual(report.by_code, expected.by_code);
        assert.equal(report.entries.length, expected.entries.length);
        for (const [index, entry] of expected.entries.entries()) assert.deepEqual(report.entries[index], entry);
        assert.deepEqual(report.diagnostics, expected.diagnostics);
        const count = compareFiles(result.take(), await readFile(file));
        console.log(`Unary ${from} → ${to}, ${strategy}: ${count} files, ${expected.entries.length} changes match`);
    } finally {
        doc.free();
    }
}

const directory = await mkdtemp(join(tmpdir(), "urg-player-parity-"));
try {
    await compare(directory, "adx", "remaster", "pez", "presentation");
    await compare(directory, "pez", "chart", "adx", "gameplay");
} finally {
    await rm(directory, { recursive: true, force: true });
}
