// Match worker replies by ID, and reject outstanding calls if a busy worker is terminated.
export function client(start) {
    const waiting = new Map();
    let worker;
    let sequence = 0;
    function close(error = new DOMException("Cancelled", "AbortError")) {
        worker?.terminate();
        worker = undefined;
        for (const promise of waiting.values()) promise.reject(error);
        waiting.clear();
    }
    function connect() {
        const current = start();
        current.onmessage = ({ data }) => {
            const promise = waiting.get(data.id);
            if (!promise) return;
            waiting.delete(data.id);
            if (data.ok) promise.resolve(data);
            else {
                const error = new Error(data.error);
                if (data.strictCode) error.strictCode = data.strictCode;
                if (data.failedLevel) error.failedLevel = data.failedLevel;
                promise.reject(error);
            }
        };
        current.onerror = current.onmessageerror = (event) => {
            if (worker === current) close(new Error(event.message || "Worker stopped"));
        };
        return current;
    }
    function run(op, fields = {}, transfer = []) {
        return new Promise((resolve, reject) => {
            worker ??= connect();
            const id = ++sequence;
            waiting.set(id, { resolve, reject });
            try {
                worker.postMessage({ ...fields, op, id }, transfer);
            } catch (error) {
                waiting.delete(id);
                reject(error);
            }
        });
    }
    return { run, close };
}

// At most one request in flight and one pending seek. Playback still paints the completed frames if rendering
// is slower than the clock. Resetting a chart invalidates even an already completed task's pending callback.
export function frameQueue(render, paint, failed) {
    let busy = false;
    let queued;
    let epoch = 0;
    function reset() {
        epoch++;
        queued = undefined;
    }
    async function seek(frame) {
        queued = frame;
        if (busy) return;
        busy = true;
        while (queued !== undefined) {
            const next = queued;
            const generation = epoch;
            queued = undefined;
            try {
                const result = await render(next);
                if (generation === epoch) paint(result, next);
            } catch (error) {
                if (generation === epoch) failed(error);
            }
        }
        busy = false;
    }
    return { seek, reset };
}
