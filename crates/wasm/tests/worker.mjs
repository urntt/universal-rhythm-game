// Session requests use the real wasm-bindgen objects. The same bytes may be converted many times in the browser.
import assert from "node:assert/strict";

import { createSession } from "../examples/worker/convert.mjs";

export function checkWorker(urg, simai, rpe) {
    const session = createSession(urg);
    function run(request) {
        const result = session.run(request);
        assert.equal(result.ok, true, result.error);
        return result;
    }
    function fails(request, match) {
        const result = session.run(request);
        assert.equal(result.ok, false);
        assert.match(result.error, match);
    }

    const encode = (text) => new TextEncoder().encode(text);
    const frame = { op: "frame", at: 6.33 };
    const convert = { op: "convert", target: "lines", to: "pez", chart: "expert", pezFormat: "rpe" };
    const file = { name: "Track.OGG", bytes: encode("test") };
    fails(frame, /Open a chart/);
    fails({ op: "open", bytes: simai, files: [file, file] }, /Duplicate resource/);
    const opened = run({ op: "open", bytes: simai, files: [file] });
    assert.deepEqual(opened.validation, []);
    assert.deepEqual(opened.files, [file.name]);
    assert.equal(opened.info.resources[0].path, file.name);
    const stats = run({ op: "inspect", chart: "expert" });
    assert.equal(stats.duration, 13.4);
    assert.equal(stats.count, 32);
    assert.deepEqual(stats.media, { music: file.name, illustration: null, video: null });
    const song = run({ op: "music", chart: "expert" });
    assert.equal(song.path, file.name);
    assert.deepEqual(song.bytes, file.bytes);
    song.bytes.fill(0);
    assert.deepEqual(run({ op: "music" }).bytes, file.bytes, "the caller receives an independent copy");
    assert.equal(stats.density.reduce((total, value) => total + value, 0), stats.count);
    assert.ok(stats.density.length <= 101);
    fails({ op: "inspect", chart: "missing" }, /no chart/);
    const first = run(frame);
    assert.equal(first.left.field, "ring");
    assert.match(first.left.svg, /^<svg/);
    assert.equal(first.right, undefined);
    assert.match(run({ ...frame, from: "lines" }).left.error, /no judgment lines/);
    fails({ ...frame, from: "typo" }, /playfield/);
    fails({ ...frame, at: Infinity }, /finite/);
    fails({ ...frame, chart: "missing" }, /matching chart/);
    const result = run({ ...convert, name: "test@example.com", options: { strategy: "presentation" } });
    assert.ok(result.report.summary.approximated > 0);
    assert.doesNotMatch(result.reportHtml, /test@example\.com/);
    const pair = run(frame);
    assert.deepEqual(pair.left, first.left);
    assert.equal(pair.right.field, "lines");
    assert.match(pair.right.svg, /^<svg/);
    assert.notEqual(pair.right.svg, run({ ...frame, at: 4.5 }).right.svg);
    assert.deepEqual(run(frame), pair, "seeking restores both scenes");
    fails({ ...convert, options: { strategy: "strict" } }, /strict conversion stopped/);
    assert.deepEqual(run(frame), first);
    fails({ ...convert, chart: "absent" }, /absent/);
    assert.deepEqual(run(frame), first);
    run({ op: "convert", to: "urc-archive" });
    assert.deepEqual(run(frame).right, first.left);
    run({ op: "discard" });
    assert.deepEqual(run(frame), first);

    const two = "&title=Two\n&first=0\n&inote_4=(120){4}1,2,E\n&inote_5=(120){4}1,2,3,4,E\n";
    run({ op: "open", bytes: encode(two) });
    assert.equal(run({ op: "inspect", chart: "master" }).count, 4);
    fails({ op: "music" }, /No music/);
    const selected = run({ ...convert, chart: "master", pezFormat: "pec" });
    assert.equal(selected.report.summary.source_objects, 4);
    assert.equal(run(frame).right, undefined);
    assert.equal(run({ ...frame, chart: "master" }).right.field, "lines");
    assert.equal(run({ op: "open", bytes: selected.bytes }).info.charts[0].lines.taps, 4);
    assert.equal(run(frame).left.field, "lines");
    assert.equal(run(frame).right, undefined);
    const packaged = run({ op: "convert", target: "ring", to: "adx", keepSource: true });
    assert.equal(run(frame).right.field, "ring");
    const restored = run({ op: "open", bytes: packaged.bytes });
    assert.ok(restored.readDiagnostics.some((item) => item.code === "urc.source.restored"));
    assert.ok(restored.info.package_levels.includes(restored.info.package_level));
    const damagedSource = Buffer.from(packaged.bytes);
    const header = damagedSource.lastIndexOf("PK\x01\x02", damagedSource.lastIndexOf("urg-source.json"));
    assert.ok(header > 0);
    damagedSource[header + 16] ^= 1;
    const written = run({ op: "open", bytes: damagedSource, asWritten: true });
    assert.ok(written.readDiagnostics.every((item) => !item.code.startsWith("urc.source.")));
    const fallback = run({ op: "open", bytes: damagedSource });
    assert.deepEqual(fallback.info, written.info);
    const invalid = fallback.readDiagnostics.find((item) => item.code === "urc.source.invalid");
    assert.equal(invalid?.location.path, "urg-source.json");
    assert.equal(run(frame).left.field, "ring");

    // The first chart loses its break flag. The second can be converted exactly on its own.
    const pairBytes = encode("&inote_2=(120){4}1b,E\n&inote_6=(120){4}3,4,E\n");
    run({ op: "open", bytes: pairBytes });
    const strict = { strategy: "strict" };
    const single = { op: "convert", to: "rpe", target: "lines" };
    fails({ ...single, options: strict }, /strict conversion stopped/);
    const basic = run(single);
    assert.equal(basic.report.summary.source_objects, 1);
    assert.equal(basic.report.by_code["convert.break_lost"].lost, 1);
    assert.equal(run({ ...frame, chart: "remaster" }).right, undefined);
    const exact = run({ ...single, chart: "remaster", options: strict, readback: true });
    assert.equal(exact.report.summary.source_objects, 2);
    assert.equal(exact.readback.timing.after.judged, 2);
    fails({ ...single, chart: "unknown", options: strict }, /unknown/);
    for (const to of ["urc", "urc-archive"]) {
        const all = run({ ...single, to, readback: { chart: "remaster" } });
        assert.equal(all.report.summary.source_objects, 3, "readback alone never restricts export");
        const picked = run({ ...single, to, chart: "remaster", options: strict });
        assert.equal(picked.report.summary.source_objects, 2);
        assert.deepEqual(run({ op: "open", bytes: picked.bytes }).info.charts.map((c) => c.id), ["remaster"]);
        run({ op: "open", bytes: pairBytes });
        fails({ op: "convert", to, chart: "missing" }, /missing/);
    }

    const lines = urg.Chart.read(rpe);
    const doc = JSON.parse(lines.toUrcJson());
    lines.free();
    const nested = { op: "open", files: [{ ...file, name: "music.ogg" }] };
    doc.resources[0].path = "audio/music.ogg";
    const resolved = run({ ...nested, bytes: encode(JSON.stringify(doc)) });
    assert.deepEqual(resolved.files, ["audio/music.ogg"]);
    assert.equal(run({ op: "music" }).path, "audio/music.ogg");
    const archive = run({ op: "convert", to: "urc-archive" });
    run({ op: "open", bytes: archive.bytes });
    assert.deepEqual(run({ op: "music" }).bytes, file.bytes, "reopen the packaged audio");
    // Change the expected CRC of the referenced entry in the ZIP central directory.
    const corrupt = Buffer.from(archive.bytes);
    const entry = corrupt.lastIndexOf("audio/music.ogg") - 46;
    assert.equal(corrupt.readUInt32LE(entry), 0x02014b50);
    corrupt[entry + 16] ^= 1;
    const broken = run({ op: "open", bytes: corrupt });
    const issue = broken.readDiagnostics.find((item) => item.code === "wasm.unreadable_resource");
    assert.equal(issue.location.path, "audio/music.ogg");
    assert.equal(issue.severity, "error");
    assert.match(run(frame).left.svg, /^<svg/);
    fails({ op: "convert", to: "urc-archive" }, /audio\/music\.ogg/);
    fails({ bytes: corrupt, to: "adx", target: "ring" }, /audio\/music\.ogg/);
    assert.equal(run(frame).right, undefined);
    const text = run({ op: "convert", to: "urc", readback: true });
    assert.ok(text.readback.ok);
    assert.ok(text.readDiagnostics.some((item) => item.code === issue.code));
    assert.equal(JSON.parse(new TextDecoder().decode(text.bytes)).resources[0].path, "audio/music.ogg");
    const repaired = run({ ...nested, bytes: corrupt });
    assert.ok(repaired.readDiagnostics.every((item) => item.code !== issue.code));
    assert.ok(repaired.readDiagnostics.some((item) => item.code === "wasm.missing_resource"));
    const fixed = run({ op: "convert", to: "urc-archive" });
    run({ op: "open", bytes: fixed.bytes });
    assert.deepEqual(run({ op: "music" }).bytes, file.bytes);
    run({ op: "open", bytes: encode(JSON.stringify(doc)) });
    const emptyPez = run({ op: "convert", to: "pez" }).bytes;
    // Rename the metadata in both ZIP headers without changing the compressed files or their CRCs.
    const bare = Buffer.from(emptyPez);
    const local = bare.indexOf("info.yml");
    const central = bare.lastIndexOf("info.yml");
    assert.ok(local > 0 && central > local);
    for (const offset of [local, central]) bare.write("meta.bin", offset);
    assert.equal(urg.detectFormat(bare), "urc");
    assert.equal(urg.detectFormat(bare, "song.PEZ"), "pez");
    for (const asWritten of [false, true]) {
        const request = { op: "open", bytes: bare, name: "song.PEZ", asWritten };
        assert.equal(run(request).info.source_format, "pez");
        fails({ ...request, format: "urc" }, /urc\.json/);
        fails({ ...request, name: "song.zip" }, /urc\.json/);
    }
    const incomplete = run({ op: "open", bytes: emptyPez });
    assert.deepEqual(incomplete.info.resources, []);
    assert.equal(incomplete.readDiagnostics.filter((issue) => issue.code === "pez.missing_resource").length, 2);
    const restoredAudio = run({ ...nested, bytes: emptyPez });
    assert.deepEqual(restoredAudio.files, ["audio/music.ogg"]);
    assert.equal(run({ op: "music" }).path, "audio/music.ogg");
    assert.deepEqual(run({ op: "music" }).bytes, file.bytes);
    const remaining = restoredAudio.readDiagnostics.filter((issue) => issue.code === "pez.missing_resource");
    assert.equal(remaining.length, 1);
    assert.equal(remaining[0].location.path, doc.resources[1].path);
    doc.resources[1].path = "alt/music.ogg";
    fails({ ...nested, bytes: encode(JSON.stringify(doc)) }, /Ambiguous resource/);
    fails(frame, /Open a chart/);

    run({ op: "open", bytes: simai });
    assert.equal(run({ bytes: rpe, to: "urc" }).info.source_format, "rpe");
    assert.deepEqual(run(frame), first, "a one-off request does not replace the session");
    fails({ op: "other" }, /Unknown operation/);
    fails({ op: "open", bytes: encode("invalid") }, /cannot tell/);
    fails(convert, /Open a chart/);
    run({ op: "close" });
    session.close();
}
