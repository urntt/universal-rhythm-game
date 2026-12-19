// Initialize once. Keep the rejection observable until the first request, including on a failed Wasm fetch.
import init, * as urg from "./pkg/urg_wasm.js";
import { createSession } from "./convert.mjs";

const ready = init().then(
    () => ({ session: createSession(urg) }),
    (error) => ({ error: String(error?.message ?? error) }),
);

self.onmessage = async ({ data }) => {
    const { session, error } = await ready;
    const answer = session ? session.run(data) : { ok: false, error };
    if (data?.id != null) answer.id = data.id;
    self.postMessage(answer, answer.bytes ? [answer.bytes.buffer] : []);
};
