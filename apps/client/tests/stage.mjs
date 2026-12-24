// Compare the native stage output to the compiled player Worker bindings, before rasterization.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const pkg = resolve(process.argv[2]);
const { default: init, WebDocument } = await import(pathToFileURL(resolve(pkg, "urg_client.js")));
await init({ module_or_path: await readFile(resolve(pkg, "urg_client_bg.wasm")) });
const cases = (await readFile(process.argv[3], "utf8")).trim().split(/\r?\n/).map((line) => JSON.parse(line));
let key;
let player;
let count = 0;
const groups = new Set();
function compare(actual, expected, where) {
    assert.equal(actual.length, expected.length, where);
    for (let index = 0; index < expected.length; index++) {
        const value = expected[index];
        if (Array.isArray(value)) compare(actual[index], value, where + "/" + index);
        else if (typeof value === "number") {
            // The native fixture serializes f32 positions as decimal text. Allow platform math and rounding.
            const delta = Math.abs(actual[index] - value);
            if (!(delta <= 0.0001 + Math.abs(value) * 1e-6)) {
                assert.fail(`${where} [${index}] expected ${value}, received ${actual[index]}`);
            }
        } else assert.equal(actual[index], value, where);
    }
}

try {
    for (const frame of cases) {
        const { file, id, at, size, rate, scroll, field } = frame;
        const source = file + "/" + id;
        if (key !== source) {
            player?.free();
            const data = await readFile(new URL("../../../assets/songs/unary/" + file, import.meta.url));
            player = new WebDocument(data).preview(id);
            key = source;
        }
        player.layout(field, "{}");
        player.control("rate", 0, rate, 0);
        player.control("scroll", 0, scroll, 0);
        player.control("seek", 0, at, 0);
        const data = player.draw(0, undefined, ...size);
        const hud = JSON.parse(player.hud());
        const name = [source, field, size.join("x"), rate, scroll].join(" ");
        groups.add(name);
        const where = name + " at " + at;
        assert.equal(hud.combo, frame.combo, where);
        assert.equal(hud.truncated, false, where);
        assert.equal(frame.truncated, false, where);
        compare([hud.score], [frame.score], where);
        compare(data, frame.data, where);
        compare(hud.labels.map((l) => [l.text, l.x, l.y, l.angle, l.size, l.scale, l.color, l.opacity]),
            frame.labels, where);
        count += data.length / 12;
    }
} finally {
    player?.free();
}
assert.equal(groups.size, 8);
assert.equal(cases.length, 48);
assert.ok(count > 0);
console.log(`${cases.length} frames, ${count} shape instances and both layouts match across native and Wasm`);
