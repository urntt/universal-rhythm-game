import init, { WebArchive, WebDocument, assessCalibration, bookmarkTolerance } from "./pkg/urg_client.js";
import { Archives } from "./archives.mjs";

const archives = new Archives();

let player;
let source;
let ready;
const buffers = (media) => Object.values(media).filter(Boolean).map((bytes) => bytes.buffer);

function describe(includeMedia, current = player) {
    const info = JSON.parse(current.describe());
    const media = {};
    if (includeMedia) {
        for (const [key, name] of Object.entries(info.media)) {
            if (name) media[key] = current.resource(name);
        }
    }
    return [{ info, media }, buffers(media)];
}

function read({ files, format, level, restore = false }, catalog = false) {
    const chart = new WebDocument(files[0].data, format, level, restore, catalog ? files[0].name : undefined);
    try {
        for (const file of files.slice(1)) chart.attach(file.name, file.data);
        return chart;
    } catch (error) {
        chart.free();
        throw error;
    }
}

function run(request) {
    const { type, field, id, settings, now, size, audible, command, a, b } = request;
    switch (type) {
        case "calibrate":
            return [JSON.parse(assessCalibration(
                JSON.stringify(request.sound ?? {}), JSON.stringify(request.sight ?? {}),
            ))];
        case "backup":
            return archives.run(request);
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
            const next = read(request);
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
        case "unpack": {
            const archive = new WebArchive(request.data);
            try {
                const files = archive.names().map((name) => ({ name, data: archive.read(name) }));
                return [files, files.map((file) => file.data.buffer)];
            } finally {
                archive.free();
            }
        }
        case "select":
            player.select(id);
            return describe(true);
        case "layout":
            player.layout(field, JSON.stringify(settings));
            return describe(false);
        case "control":
            return [JSON.parse(player.control(command, now, a, b))];
        case "draw": {
            const data = player.draw(now, audible, ...size, request.laps, request.offset);
            return [{ data, hud: JSON.parse(player.hud()), size }, [data.buffer]];
        }
        default:
            throw Error("Unknown player operation");
    }
}

self.onmessage = async ({ data }) => {
    const { serial } = data;
    try {
        ready ??= init();
        await ready;
    } catch {
        self.postMessage({ serial, unavailable: true });
        return;
    }
    try {
        const [value, transfer = []] = await run(data);
        self.postMessage({ serial, value }, transfer);
    } catch (error) {
        self.postMessage({ serial, error: error.message || String(error) });
    }
};
