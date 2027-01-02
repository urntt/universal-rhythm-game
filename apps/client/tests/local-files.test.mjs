import assert from "node:assert/strict";
import { test } from "node:test";
import { Client, cancelSelection, localChart, localFiles, selectChart, trackPicker } from "../web/client.mjs";

globalThis.document = { documentElement: { lang: "en" } };

test("failed delivery in either direction releases every pending chart request", async (t) => {
    let worker;
    globalThis.Worker = class extends EventTarget {
        constructor() {
            super();
            worker = this;
        }
        postMessage() {}
        terminate() { this.terminated = true; }
    };
    t.after(() => { delete globalThis.Worker; });
    for (const direction of ["input", "reply"]) {
        const client = new Client();
        const stopped = /Reopen the chart/;
        const open = assert.rejects(client.call("open"), stopped);
        const pending = assert.rejects(client.call("control"), stopped);
        if (direction === "input") worker.onmessage({ data: { deliveryFailed: true } });
        else worker.dispatchEvent(new MessageEvent("messageerror"));
        assert.equal(worker.terminated, true);
        await Promise.all([open, pending, assert.rejects(client.call("draw"), stopped)]);
    }
});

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

test("dropping files captures the original order before the browser clears the drag data", async () => {
    const dropped = ["c.png", "song.txt", "a.ogg"].map((name) => new File([name], name));
    const loading = localChart(dropped);
    dropped.length = 0;
    const result = await loading;
    assert.equal(result.name, "song.txt");
    assert.deepEqual(result.names, ["song.txt", "c.png", "a.ogg"]);
    assert.deepEqual(result.files.map((f) => f.name), ["song.txt", "a.ogg", "c.png"]);
});

test("only the latest input can finish loading, even when an earlier file cannot be cancelled", async () => {
    const loaded = [];
    const accept = (source) => loaded.push(source);
    const first = Promise.withResolvers();
    const later = Promise.withResolvers();
    let request;
    const slow = selectChart((signal) => { request = signal; return first.promise; }, accept);
    const current = selectChart(() => later.promise, accept);
    assert.ok(request.aborted);
    first.resolve("old");
    await slow;
    later.resolve("new");
    await current;
    assert.deepEqual(loaded, ["new"]);
});

test("navigation cancels pending reads and old failures do not mask current errors", async () => {
    const stop = () => assert.fail("unexpected selection");
    const read = Promise.withResolvers();
    const opening = selectChart(() => read.promise, stop);
    cancelSelection();
    read.reject(Error("gone"));
    await opening;
    await assert.rejects(selectChart(() => Promise.reject(Error("invalid")), stop), /invalid/);
    await assert.rejects(selectChart({}, async () => { throw Error("cannot open"); }), /cannot open/);
    const picks = [];
    await selectChart("retry", (name) => picks.push(name));
    assert.deepEqual(picks, ["retry"]);
});

test("picker results expire on another dialog, navigation or drop without preempting a pending read", async () => {
    globalThis.location = { hash: "#library" };
    try {
        const pending = Promise.withResolvers();
        const accepted = [];
        const opening = selectChart(() => pending.promise, (chart) => accepted.push(chart));
        const first = trackPicker();
        const second = trackPicker();
        assert.equal(first(), false);
        assert.equal(second(), true);
        pending.resolve("preview");
        await opening;
        assert.deepEqual(accepted, ["preview"]);
        globalThis.location.hash = "#convert";
        assert.equal(second(), false);
        cancelSelection();
        globalThis.location.hash = "#library";
        assert.equal(second(), false);
        const third = trackPicker();
        await selectChart("drop", (chart) => accepted.push(chart));
        assert.equal(third(), false);
        assert.deepEqual(accepted, ["preview", "drop"]);
    } finally {
        delete globalThis.location;
    }
});

test("reject ambiguous, duplicate or oversized selections before reading any bytes", async () => {
    const file = (name, size = 1) => ({ name, size, arrayBuffer() { assert.fail("unexpected read"); } });
    for (const files of [[], [file("a.png"), file("b.ogg")], [file("a.zip"), file("b.txt")]]) {
        await assert.rejects(localFiles(files), /one chart/);
    }
    await assert.rejects(localFiles([file("a.rpe"), file("bg.png"), file("bg.png")]), /duplicate/);
    await assert.rejects(localFiles([file("song.adx"), file("bg.png", 512 * 1024 * 1024)]), /512 MiB/);
});
