import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import test from "node:test";

import { sha256 } from "../web/sha256.mjs";

const hex = (bytes) => Buffer.from(bytes).toString("hex");

test("the fallback digest matches the standard vectors and node's for every padding length", () => {
    assert.equal(hex(sha256(new Uint8Array())), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert.equal(hex(sha256(new TextEncoder().encode("abc"))),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    for (let length = 0; length < 200; length++) {
        const bytes = randomBytes(length);
        assert.equal(hex(sha256(bytes)), createHash("sha256").update(bytes).digest("hex"), String(length));
    }
});

test("the fallback digest reads a view at an offset and an ArrayBuffer", () => {
    const whole = randomBytes(5000);
    const part = new Uint8Array(whole.buffer, whole.byteOffset + 7, 4321);
    assert.equal(hex(sha256(part)), createHash("sha256").update(part).digest("hex"));
    const copy = whole.buffer.slice(whole.byteOffset, whole.byteOffset + whole.byteLength);
    assert.equal(hex(sha256(copy)), createHash("sha256").update(whole).digest("hex"));
});
