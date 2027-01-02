// Loading inside the worker makes errors observable on the first request, including in the standalone page.
// Dynamic imports work in both the site's module worker and the standalone page's classic worker.
const compressedWasm = "";

async function load() {
    const [urg, { createSession }, { bytesFromBase64 }] = await Promise.all([
        import("./pkg/urg_wasm.js"),
        import("./convert.mjs"),
        import("./model.mjs"),
    ]);
    if (compressedWasm) {
        if (typeof DecompressionStream === "undefined") {
            throw new Error("This browser cannot decompress the offline module");
        }
        // Reading a worker-owned Blob may go through a blob:null URL under file: in WebKit.
        const data = new Response(bytesFromBase64(compressedWasm));
        const stream = data.body.pipeThrough(new DecompressionStream("gzip"));
        const module = new Response(stream, { headers: { "Content-Type": "application/wasm" } });
        await urg.default({ module_or_path: module });
    } else {
        await urg.default();
    }
    return createSession(urg);
}

const ready = load().then(
    (session) => ({ session }),
    (error) => ({ error: String(error?.message ?? error).replace(/data:[^\s]+/g, "embedded module") }),
);

// Deserialization failure has no request ID. Tell the host to invalidate the entire session.
self.addEventListener("messageerror", () => self.postMessage({ deliveryFailed: true }));

self.onmessage = async ({ data }) => {
    const { session, error } = await ready;
    const answer = session ? session.run(data) : { ok: false, error };
    if (data?.id != null) answer.id = data.id;
    self.postMessage(answer, answer.bytes ? [answer.bytes.buffer] : []);
};
