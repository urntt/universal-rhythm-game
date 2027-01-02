import { t } from "./ui.mjs";
import options from "./options.mjs";
import { journal } from "./journal.mjs";

let compiled;

function unavailable() {
    return Error(t("无法启动谱面引擎，请在设置中下载离线模块后重试。",
        "Could not start the engine. Download the offline modules in Settings and retry."));
}

function stopped() {
    return Error(t("播放器模块意外停止，请重新打开谱面或刷新页面。",
        "A player module stopped unexpectedly. Reopen the chart or reload the page."));
}

function workerError(message, strictCode) {
    if (strictCode) return Object.assign(Error(message), { strictCode });
    const ambiguous = "ambiguous resource name: ";
    if (message.startsWith(ambiguous)) {
        const hint = t(
            "这个文件名对应多个路径。请移除同名文件，或先在谱包内按路径补齐。",
            "This name matches more than one path. Remove the extra file or add it inside the package.",
        );
        return Error(message.slice(ambiguous.length) + " · " + hint);
    }
    return Error(message);
}

// One worker owns the entire live preview. A failed message never leaves its caller waiting.
export class Client {
    #worker;
    #serial = 0;
    #waiting = new Map();
    #failure;

    #start() {
        this.#worker = new Worker(new URL("./worker.mjs", import.meta.url), { type: "module" });
        this.#worker.onmessage = ({ data }) => {
            if (data.deliveryFailed) {
                this.dispose(stopped());
                return;
            }
            if (data.compiled) {
                compiled = data.compiled;
                return;
            }
            if (data.recording) journal.configure(data.recording);
            if (data.trap) {
                journal.fault("worker", { trap: true });
                this.dispose(stopped());
                return;
            }
            const request = this.#waiting.get(data.serial);
            if (!request) return;
            this.#waiting.delete(data.serial);
            if (data.unavailable) request.reject(unavailable());
            else if (data.error) request.reject(workerError(data.error, data.strictCode));
            else request.resolve(data.value);
        };
        this.#worker.onerror = (event) => {
            journal.fault("worker", event);
            this.dispose(event.filename ? stopped() : unavailable());
        };
        // Some Worker implementations dispatch this event without exposing the handler attribute.
        this.#worker.addEventListener("messageerror", () => this.dispose(stopped()));
    }

    call(type, params = {}, transfer = []) {
        if (this.#failure) return Promise.reject(this.#failure);
        return new Promise((resolve, reject) => {
            if (!this.#worker) this.#start();
            const serial = ++this.#serial;
            const message = { ...params, type, serial, requestLogOptions: !journal.options };
            if (type === "open" && !compiled) message.requestModule = true;
            if (serial === 1 && compiled && ["stretchLoop", "decodeVorbis", "musicLevel"].includes(type)) {
                message.compiled = compiled;
            }
            try {
                this.#worker.postMessage(message, transfer);
            } catch (error) {
                if (!message.compiled || error?.name !== "DataCloneError") throw error;
                delete message.compiled;
                this.#worker.postMessage(message, transfer);
            }
            this.#waiting.set(serial, { resolve, reject });
        });
    }

    dispose(error = Error("Worker terminated")) {
        this.#failure = error;
        this.#worker?.terminate();
        for (const request of this.#waiting.values()) request.reject(error);
        this.#waiting.clear();
    }
}

// Compare by Unicode scalar value, the order of Rust UTF-8 strings. Locale order and UTF-16 code units can
// disagree between hosts, changing resource order when a loose chart is reopened from a collection.
function compareName(a, b) {
    const left = Array.from(a.name);
    const right = Array.from(b.name);
    for (let i = 0; i < Math.min(left.length, right.length); i++) {
        const difference = left[i].codePointAt(0) - right[i].codePointAt(0);
        if (difference) return difference;
    }
    return left.length - right.length;
}

export async function localFiles(files) {
    const list = [...files];
    const charts = list.filter(({ name }) => {
        const dot = name.lastIndexOf(".");
        return dot > 0 && options.extensions.includes(name.slice(dot + 1).toLowerCase());
    });
    // An unpacked Phira package has several chart-like files, and the worker packs them (D804).
    const loose = list.length > 1 && list.some(({ name }) => ["info.yml", "info.txt", "info.csv"]
        .includes(name.toLowerCase()));
    if (list.length !== 1 && charts.length !== 1 && !loose) {
        throw Error(t("请选择一张谱面及其媒体文件", "Choose one chart and its media files."));
    }
    if (new Set(list.map((file) => file.name)).size !== list.length) {
        throw Error(t("选择的文件有重名，请去掉重复项", "Remove duplicate file names and try again."));
    }
    const limit = options.maxOpenMiB;
    if (list.reduce((sum, file) => sum + file.size, 0) > limit * 1024 * 1024) {
        throw Error(t(`所选文件超过 ${limit} MiB`, `Selected files exceed ${limit} MiB.`));
    }
    const chart = (loose ? list.find(({ name }) => /\.json$/i.test(name)) : charts[0]) ?? list[0];
    const ordered = [chart, ...list.filter((file) => file !== chart).sort(compareName)];
    return Promise.all(ordered.map(async (file) => ({
        name: file.name,
        data: new Uint8Array(await file.arrayBuffer()),
    })));
}

// A drop's FileList is only live during the event. Keep the original attachment order for v1 library IDs.
export async function localChart(selection) {
    const list = [...selection];
    const files = await localFiles(list);
    const name = files[0].name;
    const names = [name, ...list.map((file) => file.name).filter((file) => file !== name)];
    return { name, names, files };
}

let selection;
let picker;

// A file dialog may return after Back, a second picker, or a drop. Do not cancel the live read just for opening it.
export function trackPicker() {
    const from = location.hash;
    const current = () => picker === current && location.hash === from;
    picker = current;
    return current;
}

export function cancelSelection() {
    picker = undefined;
    selection?.abort();
    selection = undefined;
}

// A local read, library lookup or sample fetch can finish after the page or the intended chart has changed.
// Start the request at the user's selection, before awaiting any of those operations.
export async function selectChart(input, apply) {
    cancelSelection();
    const current = new AbortController();
    selection = current;
    const { signal } = current;
    try {
        const source = typeof input === "function" ? await input(signal) : input;
        if (!signal.aborted) await apply(source, signal);
    } catch (error) {
        if (!signal.aborted) throw error;
    } finally {
        if (selection === current) selection = undefined;
    }
}
