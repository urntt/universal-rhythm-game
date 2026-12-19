import type { InitOutput } from "./urg_wasm.js";
export * from "./urg_wasm.js";

/** Initialize the bundled module from disk. Calls in the same module share a promise. */
export default function initNode(): Promise<InitOutput>;
