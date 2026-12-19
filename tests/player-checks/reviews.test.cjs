"use strict";

const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const api = require("./viewer/reviews.js");

const cases = api.order.map((id, i) => ({ id, fingerprint: (i + 1).toString(16).padStart(64, "0") }));

function review(item, extra = {}) {
    return {
        ...item,
        player: "Example",
        version: "1.0",
        device: "",
        memo: "A · B\n2.183 s",
        answers: { time: "acceptable", notes: "same", motion: "same", media: "same" },
        ...extra,
    };
}

function merge(rows, store) {
    const file = JSON.parse(api.encode("urg test", rows));
    return api.merge(file, cases, store, (item, record) => store.set(item.id, record));
}

test("the menu lists every generated file exactly once", () => {
    const manifest = process.env.URG_CHECKS_JSON;
    assert.equal(api.order.length, 11);
    assert.equal(new Set(api.order).size, api.order.length);
    if (manifest) {
        const data = JSON.parse(fs.readFileSync(manifest, "utf8"));
        assert.deepEqual(data.cases.map(item => item.id).sort(), [...api.order].sort());
    }
    const html = fs.readFileSync(path.join(__dirname, "viewer", "index.html"), "utf8");
    const ids = [...html.matchAll(/\bid="([^"]+)"/g)].map(match => match[1]);
    assert.equal(ids.length, new Set(ids).size);
    const app = fs.readFileSync(path.join(__dirname, "viewer", "app.js"), "utf8");
    for (const [, id] of app.matchAll(/\bel\("([^"]+)"\)/g)) assert.ok(ids.includes(id), id);
});

test("completion requires the player, version, and all four observations", () => {
    const record = review(cases[0]);
    assert.equal(api.status(undefined).done, false);
    assert.equal(api.status(record).className, "done");
    for (const field of ["player", "version"]) {
        assert.equal(api.status({ ...record, [field]: "  " }).done, false);
    }
    for (const topic of api.topics) {
        const answers = { ...record.answers, [topic]: "pending" };
        assert.equal(api.status({ ...record, answers }).done, false);
        answers[topic] = "issue";
        assert.equal(api.status({ ...record, answers }).className, "issue");
        assert.equal(api.status({ ...record, answers }).done, true);
        assert.equal(api.status({ ...record, version: "", answers }).className, "issue");
    }
});

test("round trips keep drafts and strip unrelated fields", () => {
    const store = new Map();
    const rows = cases.map(item => review(item));
    rows[3].memo = "<example> & 音符";
    const draft = review(cases[0], { version: "", memo: "unsaved changes" });
    store.set(draft.id, draft);
    const decorated = rows.map(record => ({ ...record, file: "/ignored", answers: { ...record.answers, extra: 1 } }));
    assert.deepEqual(merge(decorated, store), { added: 10, kept: 1 });
    assert.deepEqual([...store.values()], [draft, ...rows.slice(1)]);
    assert.deepEqual(merge(rows, store), { added: 0, kept: 11 });
    assert.equal(store.get(draft.id), draft);
    const restored = new Map();
    merge(store, restored);
    assert.deepEqual(restored, store);
});

test("a malformed or mismatched import never changes another row", () => {
    const item = cases[1];
    const valid = review(item);
    const store = new Map();
    const invalid = [
        null, {}, { ...valid, id: "other" }, { ...valid, fingerprint: "stale" }, review(cases[0]),
        { ...valid, device: null }, { ...valid, memo: "a".repeat(api.limits.memo + 1) },
        { ...valid, answers: { ...valid.answers, time: "true" } }, { ...valid, answers: {} },
    ];
    for (const row of invalid) {
        assert.throws(() => merge([review(cases[0]), row], store));
        assert.equal(store.size, 0);
    }
    assert.throws(() => api.merge({ schema: "other", records: [valid] }, cases, store, assert.fail));
    assert.throws(() => merge(Array(cases.length + 1).fill(valid), store));
    assert.notEqual(api.reviewKey(item), api.reviewKey({ ...item, fingerprint: "stale" }));
});

test("even the longest escaped notes fit within the import limit", () => {
    const fields = Object.fromEntries(Object.entries(api.limits).map(([key, n]) => [key, "\0".repeat(n)]));
    const rows = cases.map(item => review(item, fields));
    const text = api.encode("urg test", rows);
    assert.ok(Buffer.byteLength(text) < api.maxBytes);
    const store = new Map();
    merge(rows, store);
    assert.deepEqual([...store.values()], rows);
});
