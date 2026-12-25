// An exception may contain arbitrary text, URLs or data from a chart. Project the few permitted
// fields immediately, including for errors raised before a player worker is available.
const root = new URL(".", import.meta.url).href;
const renderers = new Map([["Canvas 2D", "Canvas2d"], ["WebGL 2", "WebGl2"]]);
const causes = new Set(["script", "rejection", "worker"]);
const maximum = 0xffffffff;

function frame(file, line, column, base) {
    if (typeof file !== "string" || file.length > 4096 || !file.startsWith(base)) return;
    const source = file.slice(base.length).split(/[?#]/, 1)[0];
    if (!/^[a-z][a-z0-9_-]{0,63}\.mjs$/.test(source)) return;
    if (!Number.isInteger(line) || line <= 0 || line > maximum ||
        !Number.isInteger(column) || column < 0 || column > maximum) return;
    return { source, line, column };
}

// Support V8's "at f (url:line:column)" and Gecko/WebKit's "f@url:line:column".
// Discard function names, raw error messages and any frame outside this application.
function fromStack(line, base) {
    const match = /:(\d{1,10}):(\d{1,10})\)?$/.exec(line);
    if (!match) return;
    const start = line.lastIndexOf(base, match.index);
    if (start < 0) return;
    const prefix = line.slice(0, start).trimStart();
    if (!(prefix === "at " || prefix.startsWith("at ") && prefix.endsWith("(") ||
        !prefix.includes(" ") && prefix.endsWith("@"))) return;
    return frame(line.slice(start, match.index), Number(match[1]), Number(match[2]), base);
}

export function capture(cause, event, renderer, at, base = root) {
    if (!causes.has(cause)) return;
    try {
        const frames = [];
        if (event.filename) {
            const first = frame(event.filename, event.lineno, event.colno ?? 0, base);
            if (!first) return;
            frames.push(first);
        }
        const stack = (cause === "rejection" ? event.reason : event.error)?.stack;
        if (typeof stack === "string") {
            for (const line of stack.slice(0, 32768).split(/\r?\n/, 96)) {
                const next = fromStack(line, base);
                const last = frames.at(-1);
                if (next && (next.source !== last?.source || next.line !== last.line || next.column !== last.column)) {
                    frames.push(next);
                }
            }
        }
        // Do not turn a missing resource, an extension error or a rejection of a plain string
        // into a player crash. A trap reported by our own WASM worker may lack JS frames.
        if (!frames.length && !(cause === "worker" && event.trap === true)) return;
        return { cause, at, frames, renderer: renderers.get(renderer) ?? "Unknown" };
    } catch {
        // Unhandled rejections can carry arbitrary objects, including throwing getters.
        return;
    }
}

export function encodeFault(fault, options) {
    const { cause, at, renderer } = fault;
    if (!causes.has(cause) || !Number.isSafeInteger(at) || at < 0 || at > options.latest) return;
    const frames = fault.frames.filter((f) => options.sources.includes(f.source)).slice(0, options.maxFrames);
    if (!frames.length && cause !== "worker") return;
    const text = JSON.stringify({
        at, cause, renderer, frames, version: options.version, platform: "web", target: "wasm32",
    });
    if (text.length <= options.crashBytes) return { at, text };
}
