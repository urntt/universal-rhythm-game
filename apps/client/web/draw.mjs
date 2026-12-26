import { BOX_MARGIN, fixedLayer } from "./fixed-layer.mjs";
import { gpuTimer } from "./gpu-timer.mjs";

// Each instance has the exact three vec4s documented on urg_renderer::batch::Batch.
const STRIDE = 12;
const QUAD_VERTICES = 4;
const VERTEX = `#version 300 es
layout(location = 0) in vec4 pose;
layout(location = 1) in vec4 style;
layout(location = 2) in vec4 tint;
uniform vec2 viewport;
out vec2 local;
out vec4 shape;
out vec4 color;

void main() {
    vec2 corner = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2.0 - 1.0;
    local = corner * (style.xy + float(${BOX_MARGIN}));
    vec2 point = pose.xy + mat2(pose.z, pose.w, -pose.w, pose.z) * local;
    gl_Position = vec4(point / viewport * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
    shape = style;
    color = tint;
}`;

const FRAGMENT = `#version 300 es
precision highp float;
in vec2 local;
in vec4 shape;
in vec4 color;
out vec4 outputColor;

void main() {
    vec2 q = abs(local) - shape.xy + shape.z;
    float d = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - shape.z;
    if (shape.w > 0.0) d = max(d, -d - shape.w);
    float alpha = 1.0 - smoothstep(-0.75, 0.75, d);
    if (shape.w < 0.0) alpha = pow(clamp(-d / max(0.01, min(shape.x, shape.y)), 0.0, 1.0), 2.2);
    float a = alpha * color.a;
    outputColor = vec4(color.rgb * a, a);
}`;

function program(gl) {
    const pipeline = gl.createProgram();
    for (const [kind, code] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]]) {
        const shader = gl.createShader(kind);
        gl.shaderSource(shader, code);
        gl.compileShader(shader);
        if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(shader));
        gl.attachShader(pipeline, shader);
        gl.deleteShader(shader);
    }
    gl.linkProgram(pipeline);
    if (!gl.getProgramParameter(pipeline, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(pipeline));
    return pipeline;
}

// Changing the canvas size can synchronously wait for earlier WebGL commands.
// Poll at most once per animation frame so audio timers and input can still run.
// Never wait on a paused preview or a new context.
export function resizeFence(gl) {
    const MAX_WAIT_MS = 500;
    let drawn = false, fence, started;

    function retireFence() {
        if (fence && !gl.isContextLost()) gl.deleteSync(fence);
        fence = undefined;
    }

    function clear() {
        retireFence();
        drawn = false;
    }

    return {
        submitted() { drawn = true; },
        clear,
        ready(width, height, time) {
            if (!drawn) return true;
            const changed = gl.canvas.width !== width || gl.canvas.height !== height;
            if (!changed && time !== undefined) {
                // The Worker result may be superseded before draw(). The last submitted frame
                // can still be in flight if the next request needs a different viewport.
                if (fence) retireFence();
                return true;
            }
            if (time !== undefined && !gl.isContextLost()) {
                if (!fence) {
                    fence = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
                    if (fence) gl.flush();
                    started = time;
                }
                if (fence && time - started < MAX_WAIT_MS && gl.clientWaitSync(fence, 0, 0) === gl.TIMEOUT_EXPIRED) {
                    return false;
                }
            }
            clear();
            return true;
        },
    };
}

function webgl(gl) {
    const resize = resizeFence(gl);
    const pipeline = program(gl);
    const buffer = gl.createBuffer();
    gl.useProgram(pipeline);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    for (let i = 0; i < 3; ++i) {
        gl.enableVertexAttribArray(i);
        gl.vertexAttribPointer(i, 4, gl.FLOAT, false, STRIDE * 4, i * 16);
        gl.vertexAttribDivisor(i, 1);
    }
    const viewport = gl.getUniformLocation(pipeline, "viewport");
    let capacity = 0;
    let counts;
    let timer;
    function submit(data) {
        if (!data.length) return;
        gl.bufferSubData(gl.ARRAY_BUFFER, 0, data);
        const instances = data.length / STRIDE;
        gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, QUAD_VERTICES, instances);
        if (counts) {
            counts.calls++;
            counts.vertices += QUAD_VERTICES * instances;
        }
    }
    const layer = fixedLayer(gl, STRIDE, submit);
    function release() {
        resize.clear();
        layer.clear();
        timer?.clear();
    }
    return {
        name: "WebGL 2",
        resize,
        draw(data, width, height, fixed, measure) {
            counts = measure ? { calls: 0, vertices: 0, blits: 0 } : undefined;
            if (measure) {
                timer ??= gpuTimer(gl);
                counts.gpuMs = timer.begin();
            }
            try {
                gl.viewport(0, 0, gl.canvas.width, gl.canvas.height);
                gl.clear(gl.COLOR_BUFFER_BIT);
                gl.uniform2f(viewport, width, height);
                if (data.byteLength > capacity) {
                    capacity = 2 ** Math.ceil(Math.log2(data.byteLength));
                    gl.bufferData(gl.ARRAY_BUFFER, capacity, gl.DYNAMIC_DRAW);
                }
                submit(layer.draw(data, fixed, width, height, counts));
            } finally {
                if (measure) timer.end();
            }
            resize.submitted();
            if (counts) counts.graphicsBytes = capacity + layer.bytes();
            return counts;
        },
        clearTiming() { timer?.clear(); },
        release,
        dispose() {
            release();
            gl.deleteBuffer(buffer);
            gl.deleteProgram(pipeline);
        },
    };
}

function fallback(ctx) {
    if (!ctx) throw Error("Canvas 2D");
    return {
        name: "Canvas 2D",
        draw(data, width, height, _fixed, measure) {
            ctx.resetTransform();
            ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height);
            const scaleX = ctx.canvas.width / width;
            const scaleY = ctx.canvas.height / height;
            for (let i = 0; i < data.length; i += STRIDE) {
                const [x, y, c, s, w, h, radius, stroke, r, g, b, a] = data.subarray(i, i + STRIDE);
                const rgb = [r, g, b].map((n) => Math.round(n * 255)).join(",");
                ctx.setTransform(c * scaleX, s * scaleY, -s * scaleX, c * scaleY, x * scaleX, y * scaleY);
                const line = stroke > 0 && stroke < Math.min(w, h);
                const gap = line ? stroke / 2 : 0;
                ctx.beginPath();
                ctx.roundRect(-w + gap, -h + gap, 2 * (w - gap), 2 * (h - gap), Math.max(0, radius - gap));
                if (line) {
                    ctx.lineWidth = stroke;
                    ctx.strokeStyle = `rgba(${rgb},${a})`;
                    ctx.stroke();
                } else {
                    if (stroke < 0) {
                        const glow = ctx.createRadialGradient(0, 0, 0, 0, 0, Math.max(w, h));
                        glow.addColorStop(0, `rgba(${rgb},${a})`);
                        glow.addColorStop(0.5, `rgba(${rgb},${a * 0.21})`);
                        glow.addColorStop(1, `rgba(${rgb},0)`);
                        ctx.fillStyle = glow;
                    } else {
                        ctx.fillStyle = `rgba(${rgb},${a})`;
                    }
                    ctx.fill();
                }
            }
            if (measure) return { paths: data.length / STRIDE };
        },
        dispose() {},
    };
}

// Use a fresh canvas for each context type. A canvas that has acquired WebGL cannot switch to 2D.
export function createPainter(container, compatibility, onLoss) {
    let canvas = document.createElement("canvas");
    let renderer;
    let reason = "";
    if (!compatibility) {
        try {
            const gl = canvas.getContext("webgl2", { alpha: true, antialias: false, depth: false });
            if (gl) renderer = webgl(gl);
        } catch (error) {
            reason = error.message;
        }
    }
    if (!renderer) {
        canvas = document.createElement("canvas");
        renderer = fallback(canvas.getContext("2d"));
    }
    container.replaceChildren(canvas);
    canvas.addEventListener("webglcontextlost", onLoss, { once: true });
    return {
        name: renderer.name,
        reason,
        size(playbackTime) {
            const width = Math.max(container.clientWidth, 1);
            const height = Math.max(container.clientHeight, 1);
            const ratio = Math.min(devicePixelRatio || 1, 2, 4096 / Math.max(width, height));
            const w = Math.max(1, Math.round(width * ratio));
            const h = Math.max(1, Math.round(height * ratio));
            if (renderer.resize && !renderer.resize.ready(w, h, playbackTime)) return;
            return [w, h];
        },
        draw(data, width, height, fixed = 0, measure = false) {
            if (data.length % STRIDE || !Number.isInteger(fixed) || fixed < 0 || fixed * STRIDE > data.length) {
                throw Error("Invalid drawing data");
            }
            if (canvas.width !== width) canvas.width = width;
            if (canvas.height !== height) canvas.height = height;
            return renderer.draw(data, width, height, fixed, measure);
        },
        release() {
            renderer.release?.();
        },
        clearTiming() {
            renderer.clearTiming?.();
        },
        dispose() {
            canvas.removeEventListener("webglcontextlost", onLoss);
            renderer.dispose();
        },
    };
}
