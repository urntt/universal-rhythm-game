// Loading inside the worker makes errors observable on the first request, including in the standalone page.
// In some browsers a module worker started from a blob cannot start with static imports of embedded data URLs.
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
        const data = new Blob([bytesFromBase64(compressedWasm)]);
        const stream = data.stream().pipeThrough(new DecompressionStream("gzip"));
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

self.onmessage = async ({ data }) => {
    const { session, error } = await ready;
    const answer = session ? session.run(data) : { ok: false, error };
    if (data?.id != null) answer.id = data.id;
    self.postMessage(answer, answer.bytes ? [answer.bytes.buffer] : []);
};
