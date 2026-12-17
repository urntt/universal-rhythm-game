// The Web Worker of the example converter. Converting a large chart takes a while, and doing it here keeps the page
// responsive. The page posts requests described in convert.mjs and gets the answers back.
import init, * as urg from "./pkg/urg_wasm.js";
import { handle } from "./convert.mjs";

const ready = init();

self.onmessage = async (event) => {
    await ready;
    const answer = handle(urg, event.data);
    // The written file is moved to the page rather than copied.
    self.postMessage(answer, answer.ok ? [answer.bytes.buffer] : []);
};
