import assert from "node:assert/strict";
import test from "node:test";

import "./media-fixture.mjs";
import { loopSamples, previewLayout, RATE, verifiedLayout, vorbisPcm, vorbisPreview } from "../web/pcm.mjs";
import { vorbisCut } from "../web/vorbis.mjs";

const { waveform } = await import("../web/media.mjs");
const always = () => true;
const previewPages = (bytes, decoded) => verifiedLayout(previewLayout(bytes), decoded)?.vorbis;
const total = 507;
const decoded = { duration: total / RATE, numberOfChannels: 1, sampleRate: 12000 };
const packet = (kind) => [kind, ...new TextEncoder().encode("vorbis")];
const exact = new Uint8Array(255).fill(36);
const split = new Uint8Array(260).fill(6);

// Build the expected output independently, including the zero terminator
// on a packet of exactly 255 bytes. Use a bitwise CRC instead of a lookup.
function page(sequence, frame, flags, ...packets) {
    const sizes = [];
    for (const packet of packets) {
        for (let left = packet.length; left >= 255; left -= 255) sizes.push(255);
        sizes.push(packet.length % 255);
    }
    const out = new Uint8Array(27 + sizes.length + packets.reduce((sum, packet) => sum + packet.length, 0));
    const view = new DataView(out.buffer);
    out.set(new TextEncoder().encode("OggS"));
    out[5] = flags;
    view.setUint32(6, frame, true);
    view.setUint32(14, 0xf234abcd, true);
    view.setUint32(18, sequence, true);
    out[26] = sizes.length;
    out.set(sizes, 27);
    let at = 27 + sizes.length;
    for (const packet of packets) {
        out.set(packet, at);
        at += packet.length;
    }
    let crc = 0;
    for (const byte of out) {
        crc ^= byte << 24;
        for (let i = 0; i < 8; ++i) crc = (crc << 1) ^ (crc & 0x80000000 ? 0x04c11db7 : 0);
    }
    view.setUint32(22, crc, true);
    return out;
}

function source() {
    const id = new Uint8Array(30);
    id.set(packet(1));
    id[11] = 1;
    new DataView(id.buffer).setUint32(12, RATE, true);
    id.set([0x86, 1], 28);
    return [
        page(0, 0, 2, id),
        page(1, 0, 0, packet(3), packet(5)),
        page(2, 192, 0, [0], [2, 1], exact),
        page(3, 320, 0, [4], split),
        page(4, 448, 0, [10, 11], [12, 13]),
        page(5, total, 4, [14]),
    ];
}

const assemble = async (parts) => new Uint8Array(await new Blob(parts).arrayBuffer());
const original = source();
const bytes = await assemble(original);
const blob = new Blob(original);
const pages = previewPages(bytes, decoded);

test("rebase complete Vorbis pages and keep only the preceding overlap packet", async () => {
    const cut = (start, end) => vorbisCut(blob, pages, [start, end], always);
    const headers = original.slice(0, 2);
    const cases = [
        [0, 1, 0, 320, [original[2], page(3, 320, 4, [4], split)]],
        [191, 193, 0, 320, [original[2], page(3, 320, 4, [4], split)]],
        [192, 320, 192, 128, [page(2, 0, 0, exact), page(3, 128, 4, [4], split)]],
        [327, 450, 320, 187, [
            page(2, 0, 0, split), page(3, 128, 0, [10, 11], [12, 13]), page(4, 187, 4, [14]),
        ]],
        [506, 507, 448, 59, [page(2, 0, 0, [12, 13]), page(3, 59, 4, [14])]],
    ];
    for (const [start, end, base, frames, data] of cases) {
        const section = await cut(start, end);
        assert.deepEqual([section.base, section.frames], [base, frames]);
        assert.deepEqual(new Uint8Array(section.buffer), await assemble([...headers, ...data]));
    }
    for (const [a, b] of [[-1, 42], [1.5, 2], [20, 20], [24, 22], [0, total], [total, total + 1]]) {
        assert.equal(await cut(a, b), undefined);
    }
    assert.deepEqual(new Uint8Array(await blob.arrayBuffer()), bytes);
});

test("skip ambiguous, interleaved, truncated or inconsistent Vorbis streams", async () => {
    const padded = await assemble([Uint8Array.of(1, 2, 3), bytes]);
    assert.deepEqual(previewPages(padded.subarray(3), decoded), pages);
    assert.deepEqual(pages.map((p) => p.frame), [0, 0, 192, 320, 448, 507]);
    for (const length of [0, 57, 58, pages[3].at + 24, bytes.length - 1]) {
        assert.equal(previewPages(bytes.subarray(0, length), decoded), undefined);
    }
    for (const [index, offset] of [
        [0, 28], [0, 56], [1, 22], [1, 30], [2, 0], [2, 4], [2, 5], [2, 10], [2, 14], [2, 18], [2, 31], [5, 5],
    ]) {
        const invalid = bytes.slice();
        invalid[pages[index].at + offset] ^= 1;
        assert.equal(previewPages(invalid, decoded), undefined, index + "/" + offset);
    }
    for (const invalid of [
        page(3, 192, 0, [0]), page(3, 194, 0, [0]), page(3, 500, 0, [0]), page(3, 320, 0, []),
        page(3, 320, 0, [1]), page(3, 320, 1, [0]), page(3, 320, 0, [0]).fill(255, 27, 28),
    ]) {
        assert.equal(previewPages(await assemble(original.with(3, invalid)), decoded), undefined);
    }
    assert.equal(previewPages(await assemble([...original, ...original]), decoded), undefined);
    for (const mismatch of [{ duration: 2 }, { numberOfChannels: 2 }, { duration: 900 }]) {
        assert.equal(previewPages(bytes, { ...decoded, ...mismatch }), undefined);
    }
});

test("verify the source checksum before rewriting a page or extracting its last packet", async () => {
    for (const index of [2, 3]) {
        const invalid = bytes.slice();
        invalid[pages[index].end - 1] ^= 2;
        const result = await vorbisCut(new Blob([invalid]), pages, [200, 280], always);
        assert.equal(result, undefined);
    }
    assert.equal(await vorbisCut(blob.slice(0, -1), pages, [200, 280], always), undefined);
    for (const budget of [0, 1, 2]) {
        let calls = 0;
        assert.equal(await vorbisCut(blob, pages, [200, 280], () => ++calls <= budget), undefined);
    }
});

function decoder(test, readSection) {
    const read = test.mock.fn(async (buffer) => {
        if (buffer.byteLength !== bytes.length) return readSection();
        return samples(0, total);
    });
    globalThis.OfflineAudioContext = class {
        decodeAudioData = read;
    };
    test.after(() => { delete globalThis.OfflineAudioContext; });
    return read;
}

function samples(offset, length) {
    const data = Float32Array.from({ length }, (_, i) => i + offset);
    return { sampleRate: RATE, numberOfChannels: 1, length, duration: length / RATE, getChannelData: () => data };
}

test("waveform metadata selects a local excerpt without re-decoding the whole track", async (test) => {
    const read = decoder(test, () => samples(320, 128));
    const analysis = await waveform(bytes);
    assert.deepEqual(analysis.layout.vorbis, pages);
    const [track] = await loopSamples(blob, analysis, [330, 333], always);
    assert.deepEqual([...track], [330, 331, 332]);
    assert.equal(read.mock.callCount(), 2);
    assert.ok(read.mock.calls[1].arguments[0].byteLength < bytes.byteLength);
    assert.equal((await waveform(bytes, 0.004)).layout, undefined);
    assert.equal((await waveform(bytes, Infinity, 64, () => false)).layout, undefined);
});

test("fall back on a rejected excerpt or even a one-sample discrepancy, unless superseded", async (test) => {
    let active = true;
    const warn = test.mock.method(console, "warn", () => {});
    const attempts = [
        () => samples(1, 129),
        () => samples(1, 127),
        () => ({ ...samples(1, 128), numberOfChannels: 2 }),
        () => ({ ...samples(1, 128), sampleRate: 44100 }),
        () => { throw new Error("private file"); },
    ];
    let attempt;
    const read = decoder(test, () => attempt());
    const analysis = await waveform(bytes);
    for (attempt of attempts) {
        const [track] = await loopSamples(blob, analysis, [330, 333], () => active);
        assert.deepEqual([...track], [330, 331, 332]);
    }
    assert.equal(warn.mock.callCount(), 1);
    assert.doesNotMatch(JSON.stringify(warn.mock.calls[0].arguments), /private file/);
    attempt = () => { active = false; return samples(1, 127); };
    assert.equal(await loopSamples(blob, analysis, [330, 333], () => active), undefined);
    assert.equal(read.mock.callCount(), 1 + 2 * attempts.length + 1);
});

test("keep the page index and excerpt limits independent of the full-track budget", async (test) => {
    function stream(count, size) {
        const more = [];
        const packet = new Uint8Array(size);
        for (let i = 0; i < count; ++i) {
            more.push(page(3 + i, 192 + (i + 1) * 64, i === count - 1 ? 4 : 0, packet));
        }
        return { parts: [...original.slice(0, 3), ...more], duration: (192 + count * 64) / RATE };
    }
    const small = stream(4094, 1);
    assert.equal(previewPages(await assemble(small.parts), { ...decoded, duration: small.duration }), undefined);
    const large = stream(36, 60000);
    const index = previewPages(await assemble(large.parts), { ...decoded, duration: large.duration });
    assert.equal(index.length, 39);
    const media = new Blob(large.parts);
    const read = test.mock.method(media, "slice");
    assert.equal(await vorbisCut(media, index, [256, 2480], always), undefined);
    assert.equal(read.mock.callCount(), 0);
    const cut = await vorbisCut(media, index, [256, 258], always);
    assert.equal(cut.frames, 64);
    assert.equal(cut.base, 256);
    assert.equal(read.mock.callCount(), 2);
});

test("Vorbis recovery checks every page before decode and packages exactly the accepted frames", async () => {
    const pcm = new Uint8Array(total * 2);
    const samples = new DataView(pcm.buffer);
    samples.setInt16(0, -32768, true);
    samples.setInt16(2 * (total - 1), 8192, true);
    const decoded = vorbisPreview(bytes, (input, rate, channels, frames) => {
        assert.equal(input, bytes);
        assert.deepEqual([rate, channels, frames], [RATE, 1, total]);
        return pcm;
    });
    assert.equal(decoded.duration, total / RATE);
    assert.equal(decoded.peaks.length, total);
    assert.equal(decoded.peaks[0], 1);
    assert.equal(decoded.peaks.at(-1), 0.25);
    const wave = vorbisPcm(decoded);
    assert.equal(wave.type, "audio/wav");
    const result = new Uint8Array(await wave.arrayBuffer());
    assert.equal(previewLayout(result).frames, total);
    assert.deepEqual(result.slice(44), pcm);
    assert.throws(() => vorbisPcm({ ...decoded, channels: 2 }));
    assert.equal(vorbisPreview(bytes, () => pcm.subarray(2)), undefined);
    assert.equal(vorbisPreview(bytes, () => undefined), undefined);
    for (const page of pages) {
        const changed = bytes.slice();
        changed[page.at + 22] ^= 4;
        assert.equal(vorbisPreview(changed, () => assert.fail("did not check CRC")), undefined);
    }
});
