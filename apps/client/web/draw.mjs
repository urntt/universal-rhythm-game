import { BOX_MARGIN, TRIANGLE, fixedLayer } from "./fixed-layer.mjs";
import { gpuTimer } from "./gpu-timer.mjs";
import { screenEffects } from "./screen-effects.mjs";

// Each instance has the exact three vec4s documented on urg_renderer::batch::Batch.
const STRIDE = 12;
const QUAD_VERTICES = 4;
const GLOW_POWER = 2.2;
const MIN_GLOW_SIZE = 0.01;
const MAX_GLOW_LAYERS = 24;
const GRADIENT_INTERVALS = 8;
const CIRCLE_GLOW = Array.from({ length: GRADIENT_INTERVALS + 1 }, (_, i) => {
    const t = i / GRADIENT_INTERVALS;
    return [t, (1 - t) ** GLOW_POWER];
});
const VERTEX = `#version 300 es
layout(location = 0) in vec4 pose;
layout(location = 1) in vec4 style;
layout(location = 2) in vec4 tint;
uniform vec2 viewport;
out vec2 local;
flat out vec4 shape;
out vec4 color;

void main() {
    vec2 corner = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2.0 - 1.0;
    local = corner * (style.xy + float(${BOX_MARGIN}));
    vec2 point = pose.xy + mat2(pose.z, pose.w, -pose.w, pose.z) * local;
    if (style.z == float(${TRIANGLE})) {
        vec2 edge = gl_VertexID >= 2 ? style.xy : pose.zw;
        point = pose.xy + (gl_VertexID == 0 ? vec2(0.0) : edge);
    }
    gl_Position = vec4(point / viewport * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
    shape = style;
    color = tint;
}`;

const FRAGMENT = `#version 300 es
precision highp float;
in vec2 local;
flat in vec4 shape;
in vec4 color;
uniform highp sampler2D atlas;
uniform highp sampler2D chartAtlas;
out vec4 outputColor;

// A five-pointed star pointing up (D825), as the desktop's star_distance.
float star(vec2 p, float r, float sharpness) {
    float an = 3.14159265 / 5.0;
    float en = 3.14159265 / sharpness;
    vec2 acs = vec2(cos(an), sin(an));
    vec2 ecs = vec2(cos(en), sin(en));
    float angle = atan(p.x, -p.y);
    float bn = angle - 2.0 * an * floor(angle / (2.0 * an)) - an;
    p = length(p) * vec2(cos(bn), abs(sin(bn)));
    p -= r * acs;
    p += ecs * clamp(-dot(p, ecs), 0.0, r * acs.y / ecs.y);
    return length(p) * sign(p.x);
}

void main() {
    if (shape.z == float(${TRIANGLE})) {
        outputColor = vec4(color.rgb * color.a, color.a);
        return;
    }
    if (shape.z <= -4.0) {
        bool flip = shape.w < 0.0;
        vec2 axes = vec2(-4.0 - shape.z, flip ? -1.0 - shape.w : shape.w);
        vec2 extent = floor(axes / 4096.0);
        vec2 start = axes - extent * 4096.0;
        vec2 pos = (local / (2.0 * shape.xy) * vec2(1.0, flip ? -1.0 : 1.0) + 0.5) * (extent + 1.0);
        vec2 coord = start + clamp(pos, vec2(0.5), extent + 0.5);
        vec4 texel = color.a < 0.0
            ? textureLod(chartAtlas, coord / vec2(textureSize(chartAtlas, 0)), 0.0)
            : textureLod(atlas, coord / vec2(textureSize(atlas, 0)), 0.0);
        vec4 pixel = texel * vec4(color.rgb, abs(color.a));
        vec2 edge = abs(local) - shape.xy;
        float alpha = pixel.a * (1.0 - smoothstep(-0.75, 0.75, max(edge.x, edge.y)));
        outputColor = vec4(pixel.rgb * alpha, alpha);
        return;
    }
    vec2 q = abs(local) - shape.xy + shape.z;
    float d = shape.z < 0.0 ? star(local, shape.x, -shape.z)
        : length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - shape.z;
    if (shape.w > 0.0) d = max(d, -d - shape.w);
    float alpha = 1.0 - smoothstep(-0.75, 0.75, d);
    if (shape.w == -2.0) {
        float t = clamp(0.5 + 0.5 * local.y / max(${MIN_GLOW_SIZE}, shape.y), 0.0, 1.0);
        alpha *= t * t;
    } else if (shape.w < 0.0) {
        float size = max(${MIN_GLOW_SIZE}, min(shape.x, shape.y));
        alpha = pow(clamp(-d / size, 0.0, 1.0), ${GLOW_POWER});
    }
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
    // Screen effects and video use unit zero. Keep the play atlas on its own unit,
    // including a complete 1x1 texture for frames with only procedural shapes.
    gl.uniform1i(gl.getUniformLocation(pipeline, "atlas"), 1);
    gl.uniform1i(gl.getUniformLocation(pipeline, "chartAtlas"), 2);
    const atlases = [null, null];
    const sheets = [null, null];
    function upload(index) {
        const skin = sheets[index];
        const atlas = atlases[index] = gl.createTexture();
        gl.activeTexture(index ? gl.TEXTURE2 : gl.TEXTURE1);
        try {
            gl.bindTexture(gl.TEXTURE_2D, atlas);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
            gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, skin?.width ?? 1, skin?.height ?? 1, 0, gl.RGBA,
                gl.UNSIGNED_BYTE, skin?.pixels ?? null);
        } finally {
            gl.activeTexture(gl.TEXTURE0);
        }
    }
    function clearAtlas(index) {
        if (atlases[index]) gl.deleteTexture(atlases[index]);
        atlases[index] = null;
        // Equal geometry does not imply equal pixels after a skin change.
        layer.clear();
    }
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
    const effects = screenEffects(gl);
    function release() {
        resize.clear();
        clearAtlas(0);
        clearAtlas(1);
        effects.release();
        timer?.clear();
    }
    return {
        name: "WebGL 2",
        resize,
        skin(next, chart) {
            for (const [index, sheet] of [next, chart].entries()) {
                if (sheets[index] === sheet) continue;
                clearAtlas(index);
                sheets[index] = sheet;
            }
        },
        programs(list) {
            effects.programs(list);
        },
        draw(data, width, height, fixed, measure, screen, backdrop, overlay, floor = 0) {
            if (!atlases[0]) upload(0);
            if (!atlases[1]) upload(1);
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
                // The cached fixed layer draws into the canvas itself, so a frame with effects draws every shape.
                const split = floor * STRIDE;
                const stage = (part) => submit(part === "floor" ? data.subarray(0, split)
                    : part === "rest" ? data.subarray(split) : data);
                const restore = () => {
                    gl.useProgram(pipeline);
                    gl.viewport(0, 0, gl.canvas.width, gl.canvas.height);
                };
                const drawn = effects.run(stage, width, height, screen, restore, backdrop?.(),
                    overlay && (() => overlay(true)));
                if (!drawn) {
                    // Text that lies on the floor of the stage, the ring's combo, goes between its fixed shapes and
                    // the notes (D809).
                    const words = overlay?.(false);
                    if (words?.under && floor) {
                        let rest;
                        if (fixed === floor) rest = layer.draw(data, fixed, width, height, counts);
                        else {
                            stage("floor");
                            rest = data.subarray(split);
                        }
                        try {
                            effects.overlay(words.under, width, height);
                        } catch (error) {
                            console.warn(error.message);
                        }
                        restore();
                        submit(rest);
                    } else submit(layer.draw(data, fixed, width, height, counts));
                }
            } finally {
                if (measure) timer.end();
            }
            resize.submitted();
            if (counts) {
                counts.graphicsBytes = capacity + layer.bytes() + effects.bytes()
                    + sheets.reduce((total, sheet) => total + (sheet?.pixels.byteLength ?? 0), 0);
            }
            return counts;
        },
        clearTiming() { timer?.clear(); },
        release,
        dispose() {
            release();
            effects.dispose();
            gl.deleteBuffer(buffer);
            gl.deleteProgram(pipeline);
        },
    };
}

// For a rounded box each contour of equal distance from the edge is a smaller
// rounded box. After the inset reaches the corner radius, its corners are square.
// Choose contours halfway between consecutive opacity levels to bound banding.
function boxGlow(ctx, w, h, radius, rgb, alpha) {
    const steps = Math.ceil(alpha * MAX_GLOW_LAYERS);
    const size = Math.min(w, h);
    ctx.fillStyle = `rgb(${rgb})`;
    let i = 0;
    for (; i < steps; i++) {
        const inset = Math.max(MIN_GLOW_SIZE, size) * ((i + 0.5) / steps) ** (1 / GLOW_POWER);
        if (inset >= size) break;
        // Source-over adds (1 - previous) * coverage. Each layer adds alpha / steps.
        ctx.globalAlpha = alpha / (steps - i * alpha);
        ctx.beginPath();
        ctx.roundRect(inset - w, inset - h, 2 * (w - inset), 2 * (h - inset), Math.max(0, radius - inset));
        ctx.fill();
    }
    ctx.globalAlpha = 1;
    return i;
}

// The star that a negative corner radius marks (D825): points `reach` from the center, the inner corners at
// STAR_INNER of that, pointing up. A band of `band` pixels is cut by a smaller star inside it. Its edges lie
// STAR_EDGE of the reach from the center, so the smaller star is band / STAR_EDGE closer to its points.
const STAR_INNER = 0.45;
const STAR_EDGE = 0.384;
function starPath(ctx, reach, band) {
    ctx.beginPath();
    for (const r of band ? [reach, Math.max(0, reach - band / STAR_EDGE)] : [reach]) {
        for (let corner = 0; corner < 10; corner++) {
            const radius = corner % 2 ? r * STAR_INNER : r;
            const angle = Math.PI / 5 * corner;
            ctx[corner ? "lineTo" : "moveTo"](radius * Math.sin(angle), -radius * Math.cos(angle));
        }
        ctx.closePath();
    }
}

// Crop before scaling so neighbouring frames never bleed into a sprite. Multiply unpremultiplied
// RGB in the same byte space as the GPU paths, including fully transparent edge pixels.
function frameCache() {
    const frames = new Map();
    const limit = 8 * 1024 * 1024;
    let total = 0;
    let sheet;
    function clear() {
        frames.clear();
        total = 0;
    }
    return {
        clear,
        skin(next) {
            if (sheet === next) return;
            clear();
            sheet = next;
        },
        get(u, v, r, g, b) {
            if (!sheet) return;
            const key = [u, v, r, g, b].join("/");
            if (frames.has(key)) return frames.get(key);
            const x = u % 4096, y = v % 4096;
            const w = Math.floor(u / 4096) + 1, h = Math.floor(v / 4096) + 1;
            if (x + w > sheet.width || y + h > sheet.height) return;
            const canvas = document.createElement("canvas");
            canvas.width = w;
            canvas.height = h;
            const ctx = canvas.getContext("2d");
            const frame = ctx.createImageData(w, h);
            const data = frame.data;
            for (let i = 0; i < h; ++i) {
                const start = ((y + i) * sheet.width + x) * 4;
                data.set(sheet.pixels.subarray(start, start + w * 4), i * w * 4);
            }
            if (r !== 1 || g !== 1 || b !== 1) {
                for (let i = 0; i < data.length; i += 4) {
                    data[i] *= r;
                    data[i + 1] *= g;
                    data[i + 2] *= b;
                }
            }
            ctx.putImageData(frame, 0, 0);
            // Retain at most one image larger than the normal budget.
            if (total + data.length > limit || frames.size >= 256) clear();
            frames.set(key, canvas);
            total += data.length;
            return canvas;
        },
    };
}

// Combo labels live in the HUD. Reuse the stage atlas and frame cache even with WebGL,
// so drawing two small layers never downloads pixels from the GPU.
export function createGradePainter() {
    const cache = frameCache();
    let canvas, art;
    function paint(context, width, height, tint) {
        const [w, h] = art.size;
        const [red, green, blue] = tint ?? [255, 255, 255];
        context.save();
        context.scale(width / w, height / h);
        const opacity = context.globalAlpha;
        for (const [x, y, , , hw, hh, radius, stroke, r, g, b, a] of art.layers) {
            const image = cache.get(-4 - radius, stroke, r * red / 255, g * green / 255, b * blue / 255);
            if (!image) continue;
            context.globalAlpha = opacity * a;
            context.drawImage(image, x - hw, y - hh, 2 * hw, 2 * hh);
        }
        context.restore();
    }
    return {
        update(element, grade, sheet) {
            cache.skin(sheet);
            art = sheet && grade?.art;
            const text = grade?.text ?? "";
            if (!art) {
                if (element.firstElementChild || element.textContent !== text) element.textContent = text;
                return;
            }
            canvas ??= document.createElement("canvas");
            if (element.firstElementChild !== canvas) element.replaceChildren(canvas);
            if (canvas.textContent !== text) {
                canvas.textContent = text;
                canvas.setAttribute("role", "img");
                canvas.setAttribute("aria-label", text);
            }
            const [w, h] = art.size;
            const factor = Math.min(48, 768 / Math.max(w, h));
            const width = Math.ceil(w * factor), height = Math.ceil(h * factor);
            if (canvas.width !== width || canvas.height !== height) Object.assign(canvas, { width, height });
            canvas.style.width = `${w}em`;
            canvas.style.height = `${h}em`;
            const context = canvas.getContext("2d");
            context.setTransform(1, 0, 0, 1, width / 2, height / 2);
            context.clearRect(-width / 2, -height / 2, width, height);
            paint(context, width, height);
        },
        paint,
    };
}

function fallback(ctx) {
    if (!ctx) throw Error("Canvas 2D");
    const cache = frameCache();
    const lines = frameCache();
    return {
        name: "Canvas 2D",
        skin(next, chart) { cache.skin(next); lines.skin(chart); },
        release() { cache.clear(); lines.clear(); },
        draw(data, width, height, _fixed, measure, _screen, _backdrop, overlay, floor = 0) {
            ctx.resetTransform();
            ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height);
            const scaleX = ctx.canvas.width / width;
            const scaleY = ctx.canvas.height / height;
            let paths = 0;
            // The ring's combo lies over its fixed shapes and under the notes (D809).
            const words = floor ? overlay?.(false) : undefined;
            const split = words?.under ? floor * STRIDE : -1;
            const under = () => {
                const { canvas, rect } = words.under;
                ctx.setTransform(scaleX, 0, 0, scaleY, 0, 0);
                ctx.drawImage(canvas, rect?.x ?? 0, rect?.y ?? 0);
            };
            for (let i = 0; i < data.length; i += STRIDE) {
                if (i === split) under();
                const [x, y, c, s, w, h, radius, stroke, r, g, b, a] = data.subarray(i, i + STRIDE);
                if (radius <= -4) {
                    const flip = stroke < 0 ? -1 : 1;
                    const sheet = a < 0 ? lines : cache;
                    const source = sheet.get(-4 - radius, stroke < 0 ? -1 - stroke : stroke, r, g, b);
                    if (source) {
                        ctx.setTransform(c * scaleX, s * scaleY, -s * scaleX * flip, c * scaleY * flip,
                            x * scaleX, y * scaleY);
                        ctx.globalAlpha = Math.abs(a);
                        ctx.drawImage(source, -w, -h, 2 * w, 2 * h);
                        ctx.globalAlpha = 1;
                        paths++;
                    }
                    continue;
                }
                const rgb = [r, g, b].map((n) => Math.round(n * 255)).join(",");
                if (radius === TRIANGLE) {
                    // Keep shared radial edges inside one fill so antialiasing never leaves hairline gaps.
                    ctx.setTransform(scaleX, 0, 0, scaleY, x * scaleX, y * scaleY);
                    ctx.fillStyle = `rgba(${rgb},${a})`;
                    ctx.beginPath();
                    ctx.moveTo(0, 0);
                    ctx.lineTo(c, s);
                    ctx.lineTo(w, h);
                    while (i + STRIDE < data.length && i + STRIDE !== split) {
                        const j = i + STRIDE;
                        if (data[j + 6] !== TRIANGLE || data[j] !== x || data[j + 1] !== y
                            || data[j + 2] !== data[i + 4] || data[j + 3] !== data[i + 5]
                            || data[j + 8] !== r || data[j + 9] !== g || data[j + 10] !== b
                            || data[j + 11] !== a) break;
                        ctx.lineTo(data[j + 4], data[j + 5]);
                        i = j;
                    }
                    ctx.closePath();
                    ctx.fill();
                    paths++;
                    continue;
                }
                ctx.setTransform(c * scaleX, s * scaleY, -s * scaleX, c * scaleY, x * scaleX, y * scaleY);
                if (stroke === -2) {
                    const gradient = ctx.createLinearGradient(0, -h, 0, h);
                    for (let i = 0; i <= GRADIENT_INTERVALS; i++) {
                        const t = i / GRADIENT_INTERVALS;
                        gradient.addColorStop(t, `rgba(${rgb},${a * t * t})`);
                    }
                    ctx.fillStyle = gradient;
                    ctx.beginPath();
                    if (radius < 0) starPath(ctx, w, 0);
                    else ctx.roundRect(-w, -h, 2 * w, 2 * h, radius);
                    ctx.fill("evenodd");
                    paths++;
                    continue;
                }
                if (stroke < 0 && (w !== h || radius !== w)) {
                    paths += boxGlow(ctx, w, h, radius, rgb, Math.min(1, a));
                    continue;
                }
                paths++;
                if (radius < 0) {
                    starPath(ctx, w, stroke > 0 && stroke < w ? stroke : 0);
                    ctx.fillStyle = `rgba(${rgb},${a})`;
                    ctx.fill("evenodd");
                    continue;
                }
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
                        const glow = ctx.createRadialGradient(0, 0, 0, 0, 0, w);
                        for (const [offset, opacity] of CIRCLE_GLOW) {
                            glow.addColorStop(offset, `rgba(${rgb},${a * opacity})`);
                        }
                        ctx.fillStyle = glow;
                    } else {
                        ctx.fillStyle = `rgba(${rgb},${a})`;
                    }
                    ctx.fill();
                }
            }
            // With nothing drawn over the fixed shapes, the combo still goes over them, as WebGL draws it.
            if (split === data.length) under();
            if (measure) return { paths };
        },
        dispose() { cache.skin(null); lines.skin(null); },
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
        skin(sheet, chart) {
            renderer.skin(sheet, chart);
        },
        size(playbackTime) {
            const width = Math.max(container.clientWidth, 1);
            const height = Math.max(container.clientHeight, 1);
            const ratio = Math.min(devicePixelRatio || 1, 2, 4096 / Math.max(width, height));
            const w = Math.max(1, Math.round(width * ratio));
            const h = Math.max(1, Math.round(height * ratio));
            if (renderer.resize && !renderer.resize.ready(w, h, playbackTime)) return;
            return [w, h];
        },
        // `backdrop` describes the background for screen effects that cover it, when called.
        draw(data, width, height, fixed = 0, measure = false, screen = null, backdrop = undefined, overlay,
            floor = 0) {
            if (data.length % STRIDE || !Number.isInteger(fixed) || fixed < 0 || fixed * STRIDE > data.length) {
                throw Error("Invalid drawing data");
            }
            if (!Number.isInteger(floor) || floor < 0 || floor * STRIDE > data.length) floor = 0;
            if (canvas.width !== width) canvas.width = width;
            if (canvas.height !== height) canvas.height = height;
            return renderer.draw(data, width, height, fixed, measure, screen, backdrop, overlay, floor);
        },
        // The package shaders of the shown chart (D802).
        programs(list) {
            renderer.programs?.(list);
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
