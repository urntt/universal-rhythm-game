// Test the actual deployed module and worker messages. The only available fetch is its packaged Wasm.
import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { isMainThread, parentPort, Worker, workerData } from "node:worker_threads";

if (!isMainThread) {
    const url = pathToFileURL(resolve(workerData.site, "pkg/urg_client_bg.wasm"));
    globalThis.fetch = async (request) => {
        assert.equal(request.href, url.href);
        if (workerData.offline) throw Error("disconnected");
        return new Response(await readFile(url), { headers: { "Content-Type": "application/wasm" } });
    };
    globalThis.self = new EventTarget();
    self.postMessage = (reply, transfer) => parentPort.postMessage(reply, transfer);
    await import(pathToFileURL(resolve(workerData.site, "worker.mjs")));
    if (workerData.checkDelivery) {
        // A failed structured clone never delivers a serial number to the receiver.
        self.dispatchEvent(new MessageEvent("messageerror"));
        const parse = JSON.parse;
        JSON.parse = (value, ...args) => {
            if (typeof value === "string" && value.includes('"maxAttached"')) throw Error("damaged log options");
            return parse(value, ...args);
        };
        await self.onmessage({ data: { serial: 1, type: "open", requestLogOptions: true } });
    } else {
        parentPort.on("message", (data) => self.onmessage({ data }));
    }
}

async function checkDelivery() {
    const workerData = { site: resolve(process.argv[2]), checkDelivery: true };
    const thread = new Worker(new URL(import.meta.url), { workerData });
    const replies = [];
    thread.on("message", (reply) => replies.push(reply));
    await new Promise((resolve, reject) => {
        thread.on("error", reject);
        thread.on("exit", (code) => code ? reject(Error("worker exited " + code)) : resolve());
    });
    assert.deepEqual(replies, [{ deliveryFailed: true }, { serial: 1, unavailable: true }]);
}

async function coverBlur(call) {
    const pixels = new Uint8Array(128 * 4);
    pixels.fill(255, 0, 64 * 4);
    const input = { width: 128, height: 1, pixels, mode: "light" };
    const filtered = await call("cover", input);
    assert.equal(filtered.length, pixels.length);
    assert.notDeepEqual(filtered, pixels);
    await assert.rejects(call("cover", { ...input, width: 192 }), /Invalid artwork preview/);
    await assert.rejects(call("cover", { ...input, mode: "broken" }), /Invalid artwork preview/);
}

async function exercise(offline = false, compiled) {
    const site = resolve(process.argv[2]);
    const thread = new Worker(new URL(import.meta.url), { workerData: { site, offline } });
    const pending = new Map();
    let serial = 0;
    thread.on("message", (data) => {
        if (data.compiled) {
            compiled = data.compiled;
            return;
        }
        const handler = pending.get(data.serial);
        pending.delete(data.serial);
        if (data.error || data.unavailable) {
            handler.reject(Object.assign(Error(data.error ?? "offline"), { strictCode: data.strictCode }));
        } else handler.resolve(data.value);
    });
    thread.on("error", (error) => {
        for (const handler of pending.values()) handler.reject(error);
    });
    const call = (type, args = {}) => new Promise((resolve, reject) => {
        pending.set(++serial, { resolve, reject });
        thread.postMessage({ serial, type, ...args });
    });
    const source = { name: "Unary.adx", data: await readFile(resolve(site, "samples/Unary.adx")) };
    const files = [source];
    try {
        if (compiled) {
            const left = new Float32Array([0.5, 0.25, 0, 0]);
            const { samples, wasmBytes } = await call("stretchLoop", { compiled, left, rate: 2 });
            assert.deepEqual([...samples], [0.5, 0.25]);
            assert.ok(wasmBytes > 0 && wasmBytes % 65536 === 0);
            return;
        }
        if (offline) {
            await assert.rejects(call("open", { files }), /offline/);
            return;
        }
        await diagnostics(call);
        await calibration(call);
        await syncReport(call);
        await loopAudio(call);
        await coverBlur(call);
        const { info, media } = await call("open", { files, id: "remaster", requestModule: true });
        assert.ok(compiled instanceof WebAssembly.Module);
        await exercise(true, compiled);
        assert.equal(info.sounds.length, 1111);
        assert.ok(info.fireworkTimes.length > 0);
        assert.equal(info.firework.pcm.length, info.firework.rate / 5);
        assert.ok(info.firework.pcm.some(x => Math.abs(x) > 0.2));
        const official = JSON.parse(await readFile(new URL("../official.json", import.meta.url)))[0];
        const entry = info.record;
        assert.equal(entry.selected, "remaster");
        assert.deepEqual(entry.package, official.package);
        assert.deepEqual(entry.ids, official.ids);
        assert.equal(entry.card.id, official.card.id);
        assert.deepEqual(entry.card.levels, official.card.levels);
        await backup(call, entry, source.data);
        if (process.argv[3]) await exchange(call, process.argv[3], source.data);
        assert.ok(media.music.byteLength > 1_000_000);
        const bytes = await call("musicSource", { name: info.media.music });
        assert.deepEqual(bytes, media.music);
        assert.equal(await call("musicSource", { name: info.media.illustration }), null);
        assert.equal(await call("musicSource", { name: "not-the-current-track" }), null);
        const level = await call("musicLevel", { bytes });
        assert.ok(Math.abs(level.lufs + 13.9) < 0.1);
        assert.ok(Math.abs(level.peak - 0.868) < 0.001);
        assert.ok(Math.abs(level.gain * level.peak - 1) < 1e-6);
        assert.equal(await call("musicLevel", { bytes: media.music.subarray(0, 7) }), null);
        assert.equal(await call("musicLevel", {}), null);
        const vorbis = await call("decodeVorbis", { bytes: media.music });
        assert.equal(vorbis.channels, 2);
        assert.equal(vorbis.duration, 7_841_637 / 48_000);
        assert.equal(vorbis.samples.length, 7_841_637 * 4);
        assert.ok(vorbis.peaks.some(peak => peak > 0.2));
        assert.ok(vorbis.peaks.every(peak => peak >= 0 && peak <= 1));
        const broken = media.music.slice();
        broken[broken.length - 1] ^= 1;
        await assert.rejects(call("decodeVorbis", { bytes: broken }), /Invalid Vorbis preview/);
        const draw = () => call("draw", { now: 5.2, size: [900, 540] });
        await call("control", { command: "play", now: 0 });
        const before = await draw();
        assert.equal(before.hud.at, 5.2);
        assert.ok(before.data.length > 0);
        await assert.rejects(call("open", { files: [{ data: new Uint8Array(2) }] }));
        await assert.rejects(call("open", { files: [...files, { name: "../bad", data: new Uint8Array() }] }));
        assert.deepEqual(await draw(), before);
        const orient = ring => call("layout", { field: "ring", settings: { ring } });
        await orient({ mirror: "horizontal", rotation: 2 });
        const turned = await draw();
        assert.notDeepEqual(turned.data, before.data);
        const { labels: oldLabels, ...oldHud } = before.hud;
        const { labels: newLabels, ...newHud } = turned.hud;
        assert.deepEqual(newHud, oldHud);
        assert.notDeepEqual(newLabels, oldLabels);
        const style = ({ x, y, ...rest }) => rest;
        assert.deepEqual(newLabels.map(style), oldLabels.map(style));
        await assert.rejects(orient({ rotation: 8 }));
        assert.deepEqual(await draw(), turned);
        await orient({});
        assert.deepEqual(await draw(), before);
        const mods = { all_touch: true, all_ex: true, all_break: true };
        await call("layout", { field: "ring", settings: { mods } });
        const changed = await draw();
        assert.notDeepEqual(changed.data, before.data);
        assert.equal(changed.hud.at, before.hud.at);
        await assert.rejects(call("layout", { field: "ring", settings: { mods: { all_touch: 42 } } }));
        assert.deepEqual(await draw(), changed);
        await call("layout", { field: "ring", settings: {} });
        assert.deepEqual(await draw(), before);
        const consecutive = await Promise.all(Array.from({ length: 12 }, draw));
        for (const frame of consecutive) assert.deepEqual(frame, before);

        const sample = (args) => call("draw", { now: 5.25, size: [900, 540], laps: 0, ...args });
        assert.equal((await sample({ frame: [0, 7] })).timing, undefined);
        assert.equal((await sample({})).timing, undefined);
        const timed = await sample({ frame: [500, 8] });
        assert.equal(timed.timing.workMs, 8);
        assert.equal(timed.timing.samples, 1);
        assert.ok(Number.isFinite(timed.timing.workerMs) && timed.timing.workerMs >= 0);
        assert.equal(timed.timing.cpuMs, undefined);
        // A Wasm page is exactly 64 KiB. Report the worker's current capacity, not the transfer size.
        assert.ok(Number.isSafeInteger(timed.timing.wasmBytes) && timed.timing.wasmBytes > timed.data.byteLength);
        assert.equal(timed.timing.wasmBytes % 65536, 0);
        assert.equal((await sample({ frame: null })).timing, undefined);
        assert.equal((await sample({ frame: [1000, 9] })).timing, undefined);
        assert.equal((await sample({ frame: [1000, 9] })).timing, undefined);
        const coarse = await sample({ frame: [1500, 9] });
        assert.equal(coarse.timing.workMs, null);
        assert.equal(coarse.timing.workerMs, undefined);
        assert.equal((await sample({ frame: null })).timing, undefined);
        const { visibleNotes, visualClipped, ...unchanged } = timed.hud;
        assert.equal(visualClipped, false);
        assert.ok(Number.isInteger(visibleNotes) && visibleNotes > 0);
        assert.deepEqual(unchanged, (await sample({})).hud);
        const shifted = await sample({ audible: 5.2, offset: 0.2 });
        assert.equal(shifted.hud.at, 5.2);
        assert.equal(shifted.hud.position, 5.25);
        assert.equal(shifted.hud.visual, 5.4);
        assert.deepEqual(shifted.data, (await sample({ now: 5.4 })).data);
        await call("control", { command: "loop", a: 5, b: 5.5, now: 5.25 });
        const looped = await sample({ now: 5.51, audible: 5.49 });
        assert.equal(looped.hud.laps, 1);
        assert.equal(looped.hud.at, 5.01);
        assert.equal(looped.hud.resync, true);
        const same = await sample({ now: 5.51, audible: 5.02, laps: 1, offset: -0.1 });
        assert.equal(same.hud.at, 5.02);
        assert.equal(same.hud.visual, 5);
        assert.ok(Math.abs(same.hud.visualWait - 0.08) < 1e-9);
        assert.ok(same.hud.visualEnd < 5.5 && same.hud.visualEnd > 5.499);
        assert.equal(same.hud.resync, false);
        const clipped = { now: 5.51, audible: 5.02, laps: 1, offset: -0.1 };
        await sample({ ...clipped, frame: [2000, 8] });
        const boundary = await sample({ ...clipped, frame: [2500, 8] });
        assert.equal(boundary.hud.visualClipped, true);
        const back = await call("control", { command: "beginLoop", a: 6.75, b: 6.25, now: 5.6 });
        assert.deepEqual(back.loop, [6.25, 6.75]);
        assert.equal(back.position, 6.25);
        assert.equal(back.playing, true);
        const moved = await call("control", { command: "seek", a: 6.5, now: 5.6 });
        assert.equal(moved.position, 6.5);
        const converted = await call("layout", { field: "lines", settings: { strategy: "presentation" } });
        assert.equal(converted.info.sounds.length, 1770);
        assert.deepEqual(converted.info.fireworkTimes, info.fireworkTimes);
        assert.deepEqual(converted.info.firework, info.firework);
        assert.deepEqual(converted.info.touchHolds, info.touchHolds);
        assert.deepEqual(converted.info.riser, info.riser);
        const reusable = info.media;
        const first = await call("select", { id: "basic", reusable });
        assert.equal(first.info.id, "basic");
        assert.equal(first.info.field, "ring");
        assert.deepEqual(first.retained.sort(), ["illustration", "music"]);
        assert.deepEqual(first.media, {});
        const next = await call("select", { id: "expert", reusable: { ...reusable, music: "other.ogg" } });
        assert.deepEqual(next.retained, ["illustration"]);
        assert.equal(next.media.music.byteLength, media.music.byteLength);
        const reopened = await call("open", { files, id: "basic", reusable });
        assert.equal(reopened.media.music.byteLength, media.music.byteLength);
        assert.deepEqual(reopened.retained, []);
        const input = await call("inspect", { files });
        assert.equal(input.info.charts.length, 5);
        const settings = { chart: "remaster", to: "pez", options: { strategy: "strict" } };
        await assert.rejects(call("write", { settings }), (error) => {
            assert.match(error.message, /strict/);
            assert.ok(error.strictCode && error.message.includes("[" + error.strictCode + "]"));
            return true;
        });
        settings.options.strategy = "presentation";
        const output = await call("write", { settings });
        const timing = output.check.charts[0].timing;
        assert.equal(timing.after.fake, 234);
        assert.equal(timing.before.offset_seconds, 2.361);
        assert.equal(timing.after.offset_seconds, 0);
        assert.equal(timing.after.first_start_seconds, 2.361);
        assert.equal(timing.starts.delta_seconds, 0);
        assert.equal(timing.ends.delta_seconds, 0);
        const unpacked = await call("unpack", output);
        assert.ok(unpacked.files.some(({ name }) => name === "chart.json"));
        assert.ok(unpacked.files.every((file) => !("data" in file) && Number.isSafeInteger(file.size)));
        const audio = unpacked.files.find((file) => file.size === media.music.byteLength);
        const pick = { archive: unpacked.archive, name: audio.name };
        const saved = await call("archiveFile", pick);
        assert.ok(saved instanceof Blob);
        assert.deepEqual(new Uint8Array(await saved.arrayBuffer()), media.music);
        await call("closeArchive", { archive: unpacked.archive });
        await assert.rejects(call("archiveFile", pick), /Stale archive/);
        const actual = await call("open", { files: [{ name: "test.pez", data: output.data }] });
        assert.equal(actual.info.sounds.length, converted.info.sounds.length);
        assert.equal(actual.info.mapping, null);
        await independentEffects(call);
        assert.equal(pending.size, 0);
    } finally {
        await thread.terminate();
    }
}

async function independentEffects(call) {
    const json = (name, value) => ({ name, data: new TextEncoder().encode(JSON.stringify(value)) });
    const hit = { type: 1, startTime: [2, 0, 1], endTime: [2, 0, 1], positionX: 0, above: 1 };
    const filter = { start: [1, 0, 1], end: [3, 0, 1], shader: "grayscale", vars: { factor: 0.25 } };
    await call("open", { files: [
        json("info.yml", { chart: "chart.json", name: "Layer test" }),
        json("chart.json", {
            BPMList: [{ bpm: 60, startTime: [0, 0, 1] }], META: { RPEVersion: 150, offset: 0 },
            judgeLineList: [{ notes: [hit] }],
        }),
        json("extra.json", { bpm: 60, effects: [filter] }),
    ] });
    const set = (command, a) => call("control", { command, a, now: 0 });
    const draw = () => call("draw", { now: 0, size: [900, 540] });
    await set("seek", 2.025);
    const both = await draw();
    assert.ok(both.hud.screen);
    await set("effects", 0);
    const screen = await draw();
    assert.deepEqual(screen.hud.screen, both.hud.screen);
    assert.ok(screen.data.length < both.data.length);
    await set("screenEffects", 0);
    const neither = await draw();
    assert.equal(neither.hud.screen, null);
    assert.deepEqual(neither.data, screen.data);
    await set("effects", 1);
    const lights = await draw();
    assert.equal(lights.hud.screen, null);
    assert.deepEqual(lights.data, both.data);
    assert.equal(lights.hud.combo, 1);
    assert.equal(lights.hud.score, neither.hud.score);
}

async function loopAudio(call) {
    const left = Float32Array.from({ length: 48000 }, (_, i) => Math.sin(2 * Math.PI * 450 * i / 48000));
    const right = left.map((sample) => -sample);
    // A typed rate can fall between the listed ones (D814).
    for (const rate of [0.25, 0.75, 0.83, 1.37, 1.5, 2, 4]) {
        const { samples: output, wasmBytes } = await call("stretchLoop", { left, right, rate });
        assert.ok(wasmBytes >= output.byteLength);
        const length = Math.round(left.length / rate);
        assert.equal(output.length, 2 * length);
        let cycles = 0;
        for (let i = 1; i < length; ++i) {
            assert.ok(output[i] === -output[i + length]);
            if (output[i - 1] <= 0 && output[i] > 0) ++cycles;
        }
        assert.ok(Math.abs(cycles * rate - 450) < 12, `pitch at ${rate}×: ${cycles * rate} Hz`);
    }
    const { samples: mono } = await call("stretchLoop", { left, rate: 1.5 });
    assert.equal(mono.length, 32000);
    assert.ok(mono.some((sample) => sample > 0.9));
    for (const bad of [
        { left, rate: 0 }, { left, rate: 5 }, { left, rate: NaN }, { left, right: right.slice(1), rate: 2 },
        { left: new Float32Array(), rate: 1 }, { left: new Float32Array(48000 * 8), rate: 0.25 },
    ]) await assert.rejects(call("stretchLoop", bad));
}

async function diagnostics(call) {
    const rules = await call("logOptions");
    assert.equal(rules.defaults.level, "info");
    assert.equal(rules.defaults.days, 14);
    assert.ok(rules.events.some((e) => e.name === "mediaSkipped" && e.level === "warn"));
    const sources = [
        "aac.mjs", "loop-audio.mjs", "loop-pictures.mjs", "media-clock.mjs", "mp3.mjs", "pcm.mjs", "vorbis.mjs",
        "video-sync.mjs", "webm.mjs",
    ];
    for (const source of sources) {
        assert.ok(rules.sources.includes(source), source);
    }
    assert.ok(rules.events.some((e) => e.name === "musicRecovered" && e.level === "warn"));
    assert.ok(rules.events.some((e) => e.name === "musicShort" && e.level === "warn"));
    assert.ok(rules.events.some((e) => e.name === "musicSeekCopy" && e.level === "info"));
    assert.ok(rules.events.some((e) => e.name === "musicSeekFallback" && e.level === "warn"));
    assert.ok(rules.events.some((e) => e.name === "videoRateLimited" && e.level === "warn"));
    await call("logStart");
    const count = rules.maxAttached + 1;
    const records = Array.from({ length: count }, (_, index) => ({ at: index, event: "loaded" }));
    await call("logBatch", { records: [...records, { at: 50, event: "actionFailed" }] });
    for (const bad of [{ event: "custom" }, { event: "loaded", text: "private" }, { event: "loaded", at: -1 }]) {
        await assert.rejects(call("logBatch", { records: [{ at: 22, ...bad }] }));
    }
    const filter = { modules: ["player"], text: "PREVIEW", level: "info" };
    const page = await call("logSearch", { filter });
    assert.equal(page.count, count);
    assert.equal(page.total, count + 1);
    assert.equal(page.text.trim().split("\n").length, rules.page);
    const next = await call("logPage", { offset: rules.page });
    assert.equal(next.offset, rules.page);
    assert.notEqual(next.text, page.text);
    assert.doesNotMatch(await call("logText"), /Action failed/);
    assert.match(await call("logText", { all: true }), /Action failed/);
    const draft = { description: "mail test@example.com", steps: "token='demo value'", log: true, environment: true };
    const details = { now: 1000, renderer: "WebGL 2", draft };
    const result = await call("logReport", details);
    assert.match(result, /platform: web/);
    assert.match(result, /renderer: WebGl2/);
    assert.doesNotMatch(result, /example.com|demo value|Action failed/);
    assert.equal(result.match(/Preview loaded/g).length, rules.maxAttached);
    const trimmed = await call("logReport", { ...details, draft: {} });
    assert.doesNotMatch(trimmed, /\[log\]|\[environment\]|\[description\]|\[steps\]/);
    await assert.rejects(call("logReport", { ...details, draft: { steps: "a".repeat(rules.maxText + 1) } }));
    const current = await call("logEnvironment", { renderer: "Canvas 2D · Private" });
    assert.match(current, /renderer: Canvas2d/);
    assert.doesNotMatch(current, /Private|Preview loaded/);
    assert.ok(rules.sources.includes("app.mjs") && rules.crashPage > 1 && rules.maxFrames > 0);
    const raw = {
        at: 7, platform: "web", target: "wasm32", renderer: "WebGl2", cause: "script", version: "0.0.9",
        frames: [{ source: "app.mjs", line: 8, column: 9 }],
    };
    const saved = { at: 7, text: JSON.stringify(raw), stack: true, environment: true };
    const review = await call("crashPreview", saved);
    assert.ok(review.hasStack && review.count === 8);
    assert.match(review.text, /app\.mjs:8:9/);
    assert.match(review.text, /version: 0\.0\.9/);
    const reduced = await call("crashPreview", { ...saved, stack: false, environment: false });
    assert.doesNotMatch(reduced.text, /app\.mjs|WebGl2/);
    const related = await call("crashReport", { ...saved, ...details });
    assert.equal(related.match(/Preview loaded/g).length, 8);
    assert.doesNotMatch(related, /example.com|demo value/);
    for (const bad of [
        { at: 8 }, { text: " ".repeat(rules.crashBytes) + saved.text },
        { text: JSON.stringify({ ...raw, email: "private" }) },
        { text: JSON.stringify({ ...raw, frames: [{ source: "/private/app.mjs", line: 1, column: 0 }] }) },
    ]) {
        await assert.rejects(call("crashPreview", { ...saved, ...bad }));
        await assert.rejects(call("crashReport", { ...saved, ...details, ...bad }));
    }
    await call("logStart");
    assert.equal((await call("logSearch", { filter: {} })).count, 0);
}

async function calibration(call) {
    const { pattern, result, minimumDriftSeconds } = await call("calibrate");
    assert.equal(minimumDriftSeconds, 10);
    const { beats, warmup, required } = pattern;
    assert.equal(result.suggestedMs, null);
    const sound = { taps: beats.map((at) => at + 0.075) };
    const frames = beats.map((at) => Math.ceil(at * 59.94) / 59.94);
    const sight = { frames, taps: frames.map((at) => at + 0.043) };
    const measured = (await call("calibrate", { sound, sight })).result;
    assert.equal(measured.suggestedMs, -32);
    assert.equal(measured.sound.count, beats.length - warmup);
    assert.equal(measured.sight.spreadMs, 0);
    sight.taps.length = required + warmup - 1;
    assert.equal((await call("calibrate", { sound, sight })).result.suggestedMs, null);
    await assert.rejects(call("calibrate", { sound: { path: "bad" } }));
}

async function syncReport(call) {
    const ask = (samples, rate = 2) => call("syncReport", { samples: new Float64Array(samples), rate, offsetMs: 30 });
    const first = 4_200_000_000;
    const inputs = [first, -3, first + 5000, 1];
    const short = await ask(inputs);
    assert.equal(short.driftMsPerMinute, null);
    assert.equal(short.residualMs, null);
    assert.equal(short.jitterMs, 2);
    const full = await ask([...inputs, first + 10000, 5]);
    assert.equal(full.format, "urg-playback-sync-1");
    assert.equal(full.estimated, true);
    assert.equal(full.count, 3);
    assert.equal(full.rate, 2);
    assert.equal(full.offsetMs, 30);
    assert.equal(full.medianLeadMs, 1);
    assert.ok(Math.abs(full.driftMsPerMinute - 48) < 1e-7);
    assert.ok(full.residualMs < 1e-7);
    assert.equal(Object.keys(full).length, 15);
    for (const bad of [[], [0], [100, 1, 100, 2], [90, 1, 10, 2], [NaN, 5], [0, Infinity]]) {
        await assert.rejects(ask(bad));
    }
    await assert.rejects(ask(inputs, 0));
    await assert.rejects(ask(new Float64Array(2 * (full.sampleLimit + 1))));
    await assert.rejects(call("syncReport", { samples: inputs, rate: 1, offsetMs: 0 }));
    await assert.rejects(call("syncReport", { samples: new Float64Array(inputs), rate: 1, offsetMs: NaN }));
}

async function backup(call, entry, original) {
    const op = (action, params) => call("backup", { ...params, action });
    const selected = { settings: false, library: true, originals: true };
    const current = structuredClone(entry);
    current.card.favorite = true;
    current.managed = true;
    const hash = current.package.files[0].hash;
    const request = { entries: [current], selected };
    const start = await op("save", request);
    assert.deepEqual(start.next, { hash, bytes: original.byteLength });
    await assert.rejects(op("append", { bytes: original.subarray(1) }));
    const { blob } = await op("append", { bytes: original });
    assert.ok(blob.size > original.byteLength);
    const info = await op("inspect", { files: [blob] });
    assert.equal(info.depth, 1);
    assert.deepEqual(info.available, selected);
    assert.deepEqual(info.candidates, [start.next]);
    current.marks[current.selected] = [{ position: 1.25, label: "Bridge" }];
    const change = await op("save", { ...request, incremental: true });
    assert.ok(change.blob.size < 32768);
    await assert.rejects(op("inspect", { files: [change.blob] }));
    const review = await op("inspect", { files: [change.blob, blob] });
    assert.equal(review.depth, 2);
    const partial = await op("preview", {
        local: [], retained: [], selected: { ...selected, originals: false },
    });
    assert.equal(partial.missing, 1);
    assert.equal(partial.added, 1);
    assert.equal(partial.bookmarks, 1);
    await assert.rejects(op("preview", { selected: { ...selected, settings: true } }));
    await assert.rejects(op("restore", { selected: { settings: false, library: false, originals: false } }));
    const indexOnly = await op("restore", { selected: { ...selected, originals: false } });
    assert.equal(indexOnly.entries[0].managed, false);
    await assert.rejects(op("original", { hash }));
    const complete = await op("restore", { selected });
    assert.deepEqual(complete.entries, [current]);
    assert.equal(complete.summary.missing, 0);
    const bytes = await op("original", { hash });
    assert.deepEqual(bytes, new Uint8Array(original));
    await assert.rejects(op("original", { hash: "../not-a-digest" }));
    const duplicate = await op("preview", { local: [current], selected });
    assert.equal(duplicate.added, 0);
    assert.equal(duplicate.matched, 1);
    assert.equal(duplicate.bookmarks, 0);
    const withoutFiles = { ...selected, originals: false };
    const damaged = await op("preview", { local: [current], retained: [], selected: withoutFiles });
    assert.equal(damaged.missing, 1);
    const matched = await op("restore", { selected: withoutFiles });
    assert.equal(matched.summary.missing, 1);
    assert.deepEqual(matched.entries, [{ ...current, managed: false }]);
    const intact = await op("preview", { local: [current], retained: [start.next], selected: withoutFiles });
    assert.equal(intact.missing, 0);
    const loose = [
        { name: "maidata.txt", data: new TextEncoder().encode("&title=Test\n&inote_5=(120){4}1,2,E\n") },
        { name: "track.mp3", data: new Uint8Array([3, 1]) },
        { name: "bg.png", data: new Uint8Array([4, 2]) },
    ];
    const { record: index, tolerance } = await call("catalog", { files: loose });
    assert.equal(tolerance, 0.001);
    assert.deepEqual(index.package.files.map((file) => file.name), ["maidata.txt", "bg.png", "track.mp3"]);
}

// The Rust example creates the base archive and checks both outputs with the native reader.
async function exchange(call, directory, original) {
    const op = (action, params) => call("backup", { ...params, action });
    const selected = { settings: true, library: true, originals: true };
    const file = new Blob([await readFile(resolve(directory, "native.zip"))]);
    const info = await op("inspect", { files: [file] });
    assert.deepEqual(info.available, selected);
    const preview = await op("preview", { local: [], retained: [], selected });
    assert.equal(preview.bookmarks, 1);
    assert.equal(preview.offsets, 1);
    const { entries, preferences, originals } = await op("restore", { selected });
    const blank = structuredClone(entries[0]);
    blank.marks.remaster[0].label = "";
    const same = await op("preview", { selected, local: [blank], retained: originals });
    assert.equal(same.bookmarks, 0);
    assert.equal(same.offsets, 0);
    const filled = await op("restore", { selected });
    assert.deepEqual(filled.entries, entries);
    const marks = entries[0].marks.remaster;
    assert.deepEqual(marks, [{ position: 68.25, label: "副歌" }]);
    assert.equal(preferences.vsync, false);
    assert.equal(preferences.offset, -31);
    assert.deepEqual(entries[0].visual_offsets_ms, { remaster: -18 });
    assert.deepEqual(entries[0].view_overrides, {
        remaster: {
            touch_line: false, ring_flicks: "break_ex", path_flick: "end", ring_grade: "hidden", hold_label: "both",
            note_filter: "below_cp", fast_late: "off", outer_distance: 0,
            appear_rate: 0.337, slide_fade_ms: -149,
            brightness: 31.5, skip_video: true, music_offset: -16, normalize_music: false,
            hit_levels: { break: 0 },
        },
    });
    assert.deepEqual(await op("original", { hash: originals[0].hash }), new Uint8Array(original));
    marks.push({ position: 72, label: "Bridge" });
    entries[0].visual_offsets_ms = { remaster: 33, advanced: -5 };
    entries[0].view_overrides.remaster.scroll = 1.5;
    entries[0].view_overrides.remaster.appear_rate = 0.001;
    entries[0].view_overrides.remaster.slide_fade_ms = 5000;
    entries[0].view_overrides.remaster.brightness = 0;
    entries[0].view_overrides.remaster.music_offset = 25;
    entries[0].view_overrides.remaster.normalize_music = true;
    entries[0].view_overrides.remaster.hit_levels.tap = 125;
    entries[0].view_overrides.remaster.skip_video = false;
    entries[0].view_overrides.remaster.ring_drags = "tap";
    entries[0].view_overrides.remaster.slide_style = "original";
    entries[0].view_overrides.remaster.drag_flick = "head";
    entries[0].view_overrides.remaster.line_grade = "combo";
    entries[0].view_overrides.remaster.break_label = "grade";
    entries[0].view_overrides.remaster.line_filter = "below_good";
    entries[0].view_overrides.remaster.line_fade = "fade_out";
    entries[0].view_overrides.remaster.area_feedback = "all";
    entries[0].view_overrides.remaster.touch_radius = "all";
    entries[0].view_overrides.remaster.sensor_style = "brightness";
    entries[0].view_overrides.remaster.ring_primary = "from_base";
    entries[0].view_overrides.remaster.ring_secondary = "sss_border";
    entries[0].view_overrides.remaster.ring_center = "dx_loss";
    entries[0].view_overrides.remaster.slide_spacing = "continuous";
    entries[0].view_overrides.remaster.line_indicator = "judgment";
    entries[0].view_overrides.remaster.ring_rotation = -5;
    entries[0].view_overrides.remaster.ring_mirror = "horizontal";
    entries[0].view_overrides.remaster.break_flick = false;
    entries[0].view_overrides.remaster.all_break = false;
    entries[0].view_overrides.remaster.all_ex = false;
    entries[0].view_overrides.remaster.all_touch = false;
    entries[0].view_overrides.remaster.line_mirror = "both";
    entries[0].view_overrides.remaster.line_aspect = "4:3";
    entries[0].view_overrides.remaster.cover_blur = "strong";
    entries[0].view_overrides.remaster.break_filter = "miss";
    entries[0].view_overrides.remaster.inner_distance = 37;
    entries[0].view_overrides.remaster.ring_feedback = { hit_duration: 100 };
    entries[0].view_overrides.remaster.line_feedback = { particles: false };
    entries[0].view_overrides.remaster.perfect_label = "critical";
    delete preferences.vsync;
    preferences.compatibility = true;
    preferences.offset = 22;
    const request = { entries, selected, preferences };
    const delta = await op("save", { ...request, incremental: true });
    assert.ok(delta.blob.size < 32_768);
    assert.deepEqual((await op("save", request)).next, originals[0]);
    const complete = await op("append", { bytes: original });
    for (const [name, { blob }] of [["delta.zip", delta], ["web.zip", complete]]) {
        await writeFile(resolve(directory, name), new Uint8Array(await blob.arrayBuffer()), { flag: "wx" });
    }
    console.log("Verified native ZIP in the deployed browser worker");
    const skinSelection = { library: false, originals: false, settings: false, presets: true, packs: true };
    const skinFile = new Blob([await readFile(resolve(directory, "skin-native.zip"))]);
    assert.deepEqual((await op("inspect", { files: [skinFile] })).available, skinSelection);
    const skinPreview = await op("preview", { selected: skinSelection, local: [] });
    assert.equal(skinPreview.presets, 1);
    assert.equal(skinPreview.packs, 1);
    const { presets, packs } = await op("restore", { selected: skinSelection });
    const bytes = await op("pack", { hash: packs[0].hash });
    assert.equal(bytes.length, skinPreview.packBytes);
    assert.equal(presets.presets.Ice.note_size, 115);
    presets.presets.Ice.note_size = 135;
    const skinDelta = await op("save", {
        selected: { ...skinSelection, packs: false }, incremental: true, skins: { presets }, entries: [],
    });
    const full = await op("save", { selected: skinSelection, skins: { presets, packs }, entries: [] });
    assert.deepEqual(full.next, { ...packs[0], skin: true });
    const skinWeb = await op("append", { bytes });
    for (const [name, { blob }] of [["skin-delta.zip", skinDelta], ["skin-web.zip", skinWeb]]) {
        await writeFile(resolve(directory, name), new Uint8Array(await blob.arrayBuffer()), { flag: "wx" });
    }
    console.log("Verified independent presets and play-skin files in native and web ZIPs");
}

if (isMainThread) {
    await checkDelivery();
    await exercise(true);
    await exercise();
    console.log("Worker failure, transfer and readback checks passed");
}
