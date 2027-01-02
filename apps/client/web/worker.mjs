import init, {
    LoosePackage, WebDocument, WebLogs, WebSkinFolder, WebSkins, assessCalibration, bookmarkTolerance, logEnvironment,
    decodeVorbis, fireworkSample, logOptions, musicLevel, playerModule, riserSample, softenCover, stretchLoop,
    summarizeSync,
} from "./pkg/urg_client.js";
import { ArchiveDownloads, Archives } from "./archives.mjs";
import { fitsLoop, RATE, vorbisPreview } from "./pcm.mjs";
import options from "./options.mjs";

const MAX_FRAMES = 131_072; // At most 1 MiB of timestamps sent to the player.
const archives = new Archives();
const downloads = new ArchiveDownloads();

let logs;
let player;
let skinLibrary;
let skinBook = "{}";

async function skinFolder(entries) {
    const label = entries[0]?.[0]?.split("/")[0];
    if (!label || entries.some(([name]) => !name.startsWith(label + "/"))) throw Error("skin-folder");
    const names = entries.map(([name, file]) => [name.slice(label.length + 1), file.size]);
    const folder = new WebSkinFolder(label, JSON.stringify(names));
    try {
        for (let i = folder.next_file(); i !== undefined; i = folder.next_file()) {
            const file = entries[i][1];
            folder.append(new Uint8Array(await file.arrayBuffer().catch(() => { throw Error("skin-folder"); })));
        }
    } catch (error) {
        folder.free();
        throw error;
    }
    const bytes = folder.finish();
    skinLibrary ??= new WebSkins();
    const installed = JSON.parse(skinLibrary.install(bytes));
    return [{ installed, bytes }, [bytes.buffer]];
}

function playSkin(current, transfer, { book, edit } = {}) {
    skinLibrary ??= new WebSkins();
    const saved = book ? JSON.stringify(book) : skinBook;
    const status = JSON.parse(current.playSkin(skinLibrary, saved, edit && JSON.stringify(edit)));
    if (!status.conflict) {
        skinBook = JSON.stringify(status.book);
        if (status.changed) {
            for (const sound of status.sounds) {
                if (!sound.id || sound.problem) continue;
                sound.bytes = current.skinSound(sound.code);
                if (sound.bytes) transfer.push(sound.bytes.buffer);
            }
        }
        if (status.changed && status.size) {
            const [width, height] = status.size;
            const pixels = current.skinPixels();
            status.sheet = { width, height, pixels };
            transfer.push(pixels.buffer);
        }
    }
    return status;
}
let source;
let ready;
const buffers = (media) => Object.values(media).filter(Boolean).map((bytes) => bytes.buffer);

function videoTiming(current, bytes, name) {
    if (!bytes) return;
    const timing = current.videoTiming(name, MAX_FRAMES);
    if (!timing) return;
    const { period, offset, vp9, end, delay, at } = timing;
    // resource() returns a disposable copy. Exports still read the original.
    if (at) bytes.set(timing.replacement(), at);
    return { period, offset, vp9, end, delay, frames: timing.frames() };
}

function describe(includeMedia, current = player, reusable) {
    const info = JSON.parse(current.describe());
    const media = {};
    const retained = [];
    if (includeMedia) {
        for (const [key, name] of Object.entries(info.media)) {
            if (!name) continue;
            if (reusable?.[key] === name) retained.push(key);
            else media[key] = current.resource(name);
        }
    }
    const transfer = buffers(media);
    if (info.fireworkTimes.length) {
        const pcm = fireworkSample();
        info.firework = { pcm, rate: info.fireworkRate };
        transfer.push(pcm.buffer);
    }
    if (info.touchHolds.length) {
        const pcm = riserSample();
        info.riser = { pcm, rate: info.riserRate, sustain: info.sustain, release: info.release };
        transfer.push(pcm.buffer);
    }
    if (info.lineTextureSize) {
        const [width, height] = info.lineTextureSize;
        const pixels = current.linePixels();
        info.chartSheet = { width, height, pixels };
        transfer.push(pixels.buffer);
    }
    if (skinLibrary) info.skin = playSkin(current, transfer);
    // The package's videos come with every chart it opens, by their place in `extra.json` (D810).
    const extras = includeMedia ? (info.videos ?? []).map((name) => current.resource(name) ?? null) : [];
    for (const bytes of extras) if (bytes) transfer.push(bytes.buffer);
    // The chart's own hit sounds, by their place in `info.hitsounds` (D816).
    const hitsounds = includeMedia ? (info.hitsounds ?? []).map((name) => current.resource(name) ?? null) : [];
    for (const bytes of hitsounds) if (bytes) transfer.push(bytes.buffer);
    const timing = videoTiming(current, media.video, info.media.video);
    if (timing) {
        info.videoTiming = timing;
        transfer.push(timing.frames.buffer);
    }
    return [{ info, media, retained, extras, hitsounds }, transfer];
}

function read({ files, format, level, restore = false }, catalog = false) {
    files = gathered(files);
    const chart = new WebDocument(files[0].data, format, level, restore, files[0].name, catalog);
    try {
        for (const file of files.slice(1)) chart.attach(file.name, file.data);
        return chart;
    } catch (error) {
        chart.free();
        throw error;
    }
}

const gradeStyles = new WeakMap();

// Opening Skins can beat the first redraw after changing a filter or label.
function applyGrades(player, grades) {
    if (grades && gradeStyles.get(player) !== grades) {
        player.gradeStyle(grades);
        gradeStyles.set(player, grades);
    }
}

// The files of an unpacked Phira package open as the package itself (D804).
function gathered(files) {
    if (files.length < 2 || !LoosePackage.isLoose(files.map((file) => file.name).join("\n"))) return files;
    const loose = new LoosePackage();
    try {
        for (const file of files) loose.add(file.name, file.data);
        const stem = files.find((file) => /\.json$/i.test(file.name))?.name.replace(/\.json$/i, "") ?? "package";
        return [{ name: `${stem}.pez`, data: loose.pack() }];
    } finally {
        loose.free();
    }
}

function run(request, memory) {
    const { type, field, id, settings, now, size, audible, command, a, b } = request;
    switch (type) {
        case "skinFolder":
            return skinFolder(request.entries);
        case "skinInstall":
            skinLibrary ??= new WebSkins();
            return [JSON.parse(skinLibrary.install(request.bytes))];
        case "skinRemove":
            skinLibrary?.remove(id);
            return [null];
        case "skin": {
            applyGrades(player, request.grades);
            const transfer = [];
            return [playSkin(player, transfer, request), transfer];
        }
        case "logOptions":
            return [JSON.parse(logOptions())];
        case "logStart":
            logs?.free();
            logs = WebLogs.empty();
            return [null];
        case "logBatch":
            logs.append(JSON.stringify(request.records));
            return [null];
        case "logSearch":
            return [JSON.parse(logs.search(JSON.stringify(request.filter)))];
        case "logPage":
            return [JSON.parse(logs.page(request.offset))];
        case "logText":
            return [logs.text(request.all)];
        case "logReport":
            return [logs.report(now, request.renderer, JSON.stringify(request.draft))];
        case "logEnvironment":
            return [logEnvironment(request.renderer)];
        case "crashPreview":
            return [JSON.parse(logs.crashPreview(request.at, request.text, request.environment, request.stack))];
        case "crashReport":
            return [logs.crashReport(request.at, request.text, now, JSON.stringify(request.draft), request.stack)];
        case "syncReport": {
            const { samples, rate, offsetMs } = request;
            if (!(samples instanceof Float64Array) || samples.length > options.syncSamples * 2 ||
                !Number.isFinite(rate) || (offsetMs | 0) !== offsetMs) throw Error("Invalid sync history");
            return [JSON.parse(summarizeSync(samples, rate, offsetMs))];
        }
        case "calibrate":
            return [JSON.parse(assessCalibration(
                JSON.stringify(request.sound ?? {}), JSON.stringify(request.sight ?? {}),
            ))];
        case "backup":
            return archives.run(request);
        case "cover": {
            const pixels = softenCover(request.width, request.height, request.pixels, request.mode);
            if (!pixels) throw Error("Invalid artwork preview");
            return [pixels, [pixels.buffer]];
        }
        case "musicSource": {
            const bytes = player?.musicSource(request.name);
            return bytes ? [bytes, [bytes.buffer]] : [null];
        }
        case "musicLevel": {
            if (!(request.bytes instanceof Uint8Array) || request.bytes.byteLength > options.previewAudioBytes) {
                return [null];
            }
            const level = musicLevel(request.bytes);
            if (!level) return [null];
            const [lufs, peak, gain] = level;
            return [{ lufs, peak, gain }];
        }
        case "decodeVorbis": {
            const result = vorbisPreview(request.bytes, decodeVorbis);
            if (!result) throw Error("Invalid Vorbis preview");
            return [result, [result.samples.buffer, result.peaks.buffer]];
        }
        case "stretchLoop": {
            const { left, right = new Float32Array(), rate } = request;
            if (!fitsLoop(left.length, rate) || (right.length && right.length !== left.length)) {
                throw Error("Invalid loop length");
            }
            const result = stretchLoop(left, right, RATE, rate);
            // A worker's linear memory can grow but not shrink. Let the owner
            // decide whether to keep this instance for the next tempo change.
            return [{ samples: result, wasmBytes: memory.buffer.byteLength }, [result.buffer]];
        }
        case "catalog": {
            if (!request.files) return [{ tolerance: bookmarkTolerance() }];
            const preview = read({ ...request, restore: false }, true).preview(id);
            try {
                return [{
                    record: JSON.parse(preview.record(Date.now())),
                    tolerance: bookmarkTolerance(),
                }];
            } finally {
                preview.free();
            }
        }
        case "open": {
            const candidate = read({ ...request, restore: false }, true).preview(id);
            try {
                // A timing row selects a specific native layout of a dual-playfield URC.
                if (field) candidate.layout(field, "{}");
                const result = describe(true, candidate);
                // An invalid catalog filename must not prevent a temporary preview.
                try {
                    result[0].info.record = JSON.parse(candidate.record(Date.now()));
                } catch (error) {
                    result[0].info.libraryError = error.message;
                }
                player?.free();
                player = candidate;
                return result;
            } catch (error) {
                candidate.free();
                throw error;
            }
        }
        case "inspect": {
            let next;
            try {
                next = read(request);
            } catch (error) {
                if (!request.recoverLevels || error instanceof WebAssembly.RuntimeError) throw error;
                const { data, name } = request.files[0];
                // Keep the original failure. Only copy a possible ZIP back into Wasm for folder recovery.
                if (data[0] !== 80 || data[1] !== 75) throw error;
                const folders = WebDocument.retryLevels(data, name, request.format, request.level);
                if (!folders) throw error;
                return [{ failedLevel: JSON.parse(folders), message: error.message }];
            }
            try {
                const info = JSON.parse(next.inspect());
                source?.free();
                source = next;
                return [info];
            } catch (error) {
                next.free();
                throw error;
            }
        }
        case "write": {
            const file = source.write(JSON.stringify(settings));
            const result = { ...JSON.parse(file.details()), html: file.html(), data: file.take() };
            return [result, [result.data.buffer]];
        }
        case "unpack":
            return [downloads.open(request.serial, request.data)];
        case "archiveFile":
            return [downloads.file(request.archive, request.name)];
        case "closeArchive":
            downloads.close(request.archive);
            return [null];
        case "select":
            player.select(id);
            // Only this operation stays inside the same immutable package. An open
            // always supplies its own resources, even with identical path names.
            return describe(true, player, request.reusable);
        case "layout":
            player.layout(field, JSON.stringify(settings));
            return describe(false);
        case "control":
            return [JSON.parse(player.control(command, now, a, b, request.offset))];
        case "draw": {
            applyGrades(player, request.grades);
            // The previous successful frame decides whether to sample this draw.
            let timing;
            if (request.frame !== undefined) {
                timing = request.frame ? player.record_frame(...request.frame) : player.record_frame();
            }
            const report = timing && JSON.parse(timing);
            const start = report && report.workMs !== null ? performance.now() : undefined;
            if (request.clips) player.videoClips(JSON.stringify(request.clips));
            const data = player.draw(now, audible, ...size, request.laps, request.offset);
            const hud = JSON.parse(player.hud());
            const result = { data, hud, size };
            if (report && hud.playing) {
                if (start !== undefined) report.workerMs = performance.now() - start;
                // Growth can replace the buffer. Read it after this draw and only transfer the size.
                report.wasmBytes = memory.buffer.byteLength;
                result.timing = report;
            }
            if (!hud.playing && request.frame) player.record_frame();
            return [result, [data.buffer]];
        }
        default:
            throw Error("Unknown player operation");
    }
}

// A receiver-side clone failure has no serial. The host must release all callers on this channel.
self.addEventListener("messageerror", () => self.postMessage({ deliveryFailed: true }));

self.onmessage = async ({ data }) => {
    const { serial } = data;
    let memory;
    let recording;
    try {
        ready ??= data.compiled ? init({ module_or_path: data.compiled }) : init();
        memory = (await ready).memory;
        // Recording configuration is part of startup. A failed read must still settle the first call.
        if (data.requestLogOptions) recording = JSON.parse(logOptions());
    } catch {
        self.postMessage({ serial, unavailable: true });
        return;
    }
    if (data.requestModule) {
        try {
            self.postMessage({ compiled: playerModule() });
        } catch (error) {
            // Structured cloning of modules is optional. Keep the normal loader.
            console.warn("Using separate compilation for loop audio", error?.name);
        }
    }
    try {
        const [value, transfer = []] = await run(data, memory);
        self.postMessage({ serial, value, recording }, transfer);
    } catch (error) {
        if (error instanceof WebAssembly.RuntimeError) {
            self.postMessage({ serial, trap: true, recording });
        } else {
            const strictCode = data.type === "write" ? error?.strictCode : undefined;
            self.postMessage({ serial, error: error?.message || String(error), strictCode, recording });
        }
    }
};
