// Keep the browser entry free of Node built-ins. Both entries share the generated classes and Wasm instance.
import { readFile } from "node:fs/promises";
import init from "./urg_wasm.js";
export * from "./urg_wasm.js";

let ready;

/** Initialize the bundled module from disk, sharing concurrent calls and allowing a retry after an I/O error. */
export default function initNode() {
    if (!ready) {
        ready = readFile(new URL("./urg_wasm_bg.wasm", import.meta.url))
            .then((bytes) => init({ module_or_path: bytes }))
            .catch((error) => {
                ready = undefined;
                throw error;
            });
    }
    return ready;
}
