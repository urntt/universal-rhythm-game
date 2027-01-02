// Exercise the module worker and the *web* bindings in an isolated Node.js thread. Serve only the Wasm bytes
// that the browser would load from next to the bindings. No network requests or chart API mocks.
import { readFile } from "node:fs/promises";
import { parentPort } from "node:worker_threads";

const wasm = new URL("../examples/worker/pkg/urg_wasm_bg.wasm", import.meta.url);
globalThis.fetch = async (source) => {
    if (source.href !== wasm.href) throw new Error("unexpected asset");
    return new Response(await readFile(wasm), { headers: { "Content-Type": "application/wasm" } });
};
globalThis.self = new EventTarget();
self.postMessage = (answer, transfer) => parentPort.postMessage(answer, transfer);
await import("../examples/worker/worker.mjs");
parentPort.on("message", (data) => self.onmessage({ data }));
