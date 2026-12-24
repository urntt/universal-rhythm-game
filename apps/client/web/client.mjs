import { t } from "./ui.mjs";

function unavailable() {
    return Error(t("无法启动谱面引擎，请在设置中下载离线模块后重试。",
        "Could not start the engine. Download the offline modules in Settings and retry."));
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
            const request = this.#waiting.get(data.serial);
            if (!request) return;
            this.#waiting.delete(data.serial);
            if (data.unavailable) request.reject(unavailable());
            else if (data.error) request.reject(Error(data.error));
            else request.resolve(data.value);
        };
        this.#worker.onerror = (event) => this.dispose(event.message ? Error(event.message) : unavailable());
        this.#worker.onmessageerror = () => this.dispose(Error("Worker message"));
    }

    call(type, params = {}, transfer = []) {
        if (this.#failure) return Promise.reject(this.#failure);
        return new Promise((resolve, reject) => {
            if (!this.#worker) this.#start();
            const serial = ++this.#serial;
            this.#worker.postMessage({ ...params, type, serial }, transfer);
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

export async function localFiles(files) {
    const list = [...files];
    const chart = list.find((file) => /\.(?:urc|adx|pez|pbc|ma2|pec|json|rpe|simai|txt)$/i.test(file.name));
    if (chart) list.unshift(...list.splice(list.indexOf(chart), 1));
    if (!list.length) throw Error("No file selected");
    return Promise.all(list.map(async (file) => ({
        name: file.name,
        data: new Uint8Array(await file.arrayBuffer()),
    })));
}
