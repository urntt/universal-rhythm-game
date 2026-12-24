import assert from "node:assert/strict";
import { test } from "node:test";
import { localFiles } from "../web/client.mjs";

globalThis.document = { documentElement: { lang: "en" } };

test("a loose chart precedes attachments sorted like Rust, including non-BMP names", async () => {
    const names = ["🌙.png", "é.ogg", "谱面.PGR", "\uE123.png", "a.wav", "a.wave"];
    const files = names.map((name, index) => new File([new Uint8Array([index])], name));
    const ordered = await localFiles(files);
    assert.deepEqual(ordered.map(({ name }) => name), ["谱面.PGR", "a.wav", "a.wave", "é.ogg", "\uE123.png", "🌙.png"]);
    assert.deepEqual(ordered.map(({ data }) => data[0]), [2, 4, 5, 1, 3, 0]);
    assert.deepEqual(await localFiles(files.toReversed()), ordered);
});

test("single unknown extensions remain eligible for content detection", async () => {
    const [item] = await localFiles([new File(["chart"], "unusual")]);
    assert.equal(item.name, "unusual");
    assert.equal(new TextDecoder().decode(item.data), "chart");
});

test("reject ambiguous, duplicate or oversized selections before reading any bytes", async () => {
    const file = (name, size = 1) => ({ name, size, arrayBuffer() { assert.fail("unexpected read"); } });
    for (const files of [[], [file("a.png"), file("b.ogg")], [file("a.zip"), file("b.txt")]]) {
        await assert.rejects(localFiles(files), /one chart/);
    }
    await assert.rejects(localFiles([file("a.rpe"), file("bg.png"), file("bg.png")]), /duplicate/);
    await assert.rejects(localFiles([file("song.adx"), file("bg.png", 512 * 1024 * 1024)]), /512 MiB/);
});
