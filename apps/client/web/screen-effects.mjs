// Phira's built-in screen effects over the WebGL stage (D796). The same math as desktop/screen.wgsl, on the
// premultiplied canvas. The stage is drawn into a texture, each effect reads the last picture and writes the
// next, and the last one writes into the canvas. A package's own shader comes as GLSL ES 1.00 that the player
// has checked and given a loop limit (D802). When the page passes the background, it is drawn into the first
// picture as the CSS draws it, so the effects reach it and the canvas covers it.
const MAX_CHART_PASSES = 16;
const SLOTS = 32;
const FIRST_PARAM = 3;
const MAX_PROGRAMS = 32;
const PHIRA_HEIGHT = 1080;
export const GRAYSCALE = 4;

const VERTEX = `#version 300 es
void main() {
    vec2 corner = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}`;

const FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D source;
uniform vec4 area;
uniform vec4 info;
uniform vec4 a;
uniform vec4 b;
out vec4 outputColor;

vec4 fetch(vec2 uv) {
    vec2 p = clamp(uv, vec2(0.0), vec2(1.0));
    return texture(source, vec2(p.x, 1.0 - p.y));
}

float hash(vec2 p) {
    return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

vec2 aspect() {
    return vec2(area.z / area.w, 1.0);
}

// Cycle the six edges of a constant-chroma hexagon. The minimum, maximum and alpha are unchanged,
// so this works on the premultiplied stage as well as opaque video.
vec4 rainbow(vec2 uv) {
    vec4 c = fetch(uv);
    float low = min(c.r, min(c.g, c.b));
    float high = max(c.r, max(c.g, c.b));
    float span = high - low;
    if (span < 0.000001) { return c; }
    float sector;
    if (c.r == high) {
        sector = (c.g - c.b) / span;
    } else if (c.g == high) {
        sector = 2.0 + (c.b - c.r) / span;
    } else {
        sector = 4.0 + (c.r - c.g) / span;
    }
    float shifted = 6.0 * fract((sector + a.x) / 6.0);
    float rising = low + span * fract(shifted);
    float falling = high - span * fract(shifted);
    if (shifted < 1.0) { return vec4(high, rising, low, c.a); }
    if (shifted < 2.0) { return vec4(falling, high, low, c.a); }
    if (shifted < 3.0) { return vec4(low, high, rising, c.a); }
    if (shifted < 4.0) { return vec4(low, falling, high, c.a); }
    if (shifted < 5.0) { return vec4(rising, low, high, c.a); }
    return vec4(high, low, falling, c.a);
}

vec4 chromatic(vec2 uv) {
    int count = max(1, int(a.x));
    vec2 shift = (uv - 0.5) * a.y;
    float red = 0.0, blue = 0.0;
    for (int i = 1; i <= 64; i++) {
        if (i > count) break;
        float t = float(i) / float(count);
        red += fetch(uv + shift * t).r;
        blue += fetch(uv - shift * t).b;
    }
    vec4 middle = fetch(uv);
    return vec4(red / float(count), middle.g, blue / float(count), middle.a);
}

vec4 circleBlur(vec2 uv) {
    vec2 radius = a.x * info.w / area.zw;
    vec4 color = fetch(uv);
    for (int ring = 1; ring <= 2; ring++) {
        for (int i = 0; i < 12; i++) {
            float angle = float(i) * 0.5235988 + float(ring) * 0.2617994;
            color = max(color, fetch(uv + vec2(cos(angle), sin(angle)) * radius * (float(ring) * 0.5)));
        }
    }
    return color;
}

vec4 fisheye(vec2 uv) {
    vec2 p = (uv - 0.5) * aspect();
    vec2 bent = p * (1.0 + a.x * dot(p, p) * 4.0);
    return fetch(bent / aspect() + 0.5);
}

vec4 glitch(vec2 uv) {
    float frame = floor(info.x * a.z);
    float row = floor(uv.y * max(1.0, a.w));
    if (hash(vec2(row, frame)) >= a.y) return fetch(uv);
    vec2 moved = uv + vec2((hash(vec2(row + 17.0, frame)) - 0.5) * 2.0 * a.x, 0.0);
    vec2 split = vec2(b.x, 0.0);
    vec4 middle = fetch(moved);
    return vec4(fetch(moved + split).r, middle.g, fetch(moved - split).b, middle.a);
}

vec4 grayscale(vec2 uv) {
    vec4 color = fetch(uv);
    float luma = dot(color.rgb, vec3(0.299, 0.587, 0.114));
    return vec4(mix(color.rgb, vec3(luma), clamp(a.x, 0.0, 1.0)), color.a);
}

vec4 noise(vec2 uv, vec2 pixel) {
    float seed = a.x + floor(info.x * 30.0);
    vec2 jitter = vec2(hash(pixel + seed), hash(pixel.yx * 1.31 + seed + 7.0)) - 0.5;
    return fetch(uv + jitter * a.y / aspect());
}

vec4 pixelate(vec2 uv) {
    float cell = max(1.0, a.x * info.w);
    vec2 pixel = uv * area.zw;
    return fetch((floor(pixel / cell) + 0.5) * cell / area.zw);
}

vec4 radialBlur(vec2 uv) {
    vec2 center = vec2(a.x, 1.0 - a.y);
    int count = max(1, int(a.w));
    vec4 color = vec4(0.0);
    for (int i = 0; i < 64; i++) {
        if (i >= count) break;
        color += fetch(uv + (center - uv) * a.z * float(i));
    }
    return color / float(count);
}

vec4 shockwave(vec2 uv) {
    vec2 center = vec2(a.y, 1.0 - a.z);
    vec2 away = (uv - center) * aspect();
    float distance = length(away);
    float ring = distance - a.x;
    if (abs(ring) >= a.w || distance <= 0.0) return fetch(uv);
    float bend = 1.0 - pow(min(1.0, abs(ring * b.y)), max(0.01, b.x));
    return fetch(uv + away / distance * ring * bend / aspect());
}

vec4 vignette(vec2 uv) {
    vec4 color = fetch(uv);
    vec2 edge = uv * (1.0 - uv);
    float lit = pow(clamp(edge.x * edge.y * b.y, 0.0, 1.0), max(0.0, b.x));
    float shade = mix(1.0, lit, clamp(a.w, 0.0, 1.0));
    // Over the premultiplied stage, the color covers what the vignette hides.
    return color * shade + vec4(a.rgb, 1.0) * (1.0 - shade);
}

void main() {
    vec2 local = vec2(gl_FragCoord.x, area.w - gl_FragCoord.y);
    vec2 uv = local / area.zw;
    int kind = int(info.z);
    if (kind == -1) outputColor = rainbow(uv);
    else if (kind == 0) outputColor = chromatic(uv);
    else if (kind == 1) outputColor = circleBlur(uv);
    else if (kind == 2) outputColor = fisheye(uv);
    else if (kind == 3) outputColor = glitch(uv);
    else if (kind == 4) outputColor = grayscale(uv);
    else if (kind == 5) outputColor = noise(uv, local);
    else if (kind == 6) outputColor = pixelate(uv);
    else if (kind == 7) outputColor = radialBlur(uv);
    else if (kind == 8) outputColor = shockwave(uv);
    else outputColor = vignette(uv);
}`;

// A package shader's `uv` runs from the bottom left corner, as in GL.
const CUSTOM_VERTEX = `#version 100
attribute vec2 corner;
varying vec2 uv;
void main() {
    uv = corner;
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}`;

// The background as style.css draws #backdrop: the stage color, the cover or video at --brightness, and the
// ::after gradients at --shade. The cover is blurred beforehand into `picture`.
const BACKDROP = `#version 300 es
precision highp float;
uniform sampler2D picture;
uniform vec4 box;
uniform vec4 fit;
uniform vec4 look;
out vec4 outputColor;

vec4 over(vec4 top, vec4 under) {
    return top + under * (1.0 - top.a);
}

vec4 stops3(float t, vec4 a, float at, vec4 b, float bt, vec4 c) {
    vec4 color = t <= at ? a : t <= bt ? mix(a, b, (t - at) / (bt - at)) : mix(b, c, min(1.0, (t - bt) / (1.0 - bt)));
    return vec4(color.rgb * color.a, color.a);
}

void main() {
    vec2 p = vec2(gl_FragCoord.x, look.w - gl_FragCoord.y) - box.xy;
    vec3 base = vec3(18.0, 19.0, 33.0) / 255.0;
    vec4 color = vec4(base, 1.0);
    vec2 at = (p - box.zw * 0.5) / fit.xy + 0.5;
    if (look.x > 0.0 && all(greaterThanEqual(at, vec2(0.0))) && all(lessThanEqual(at, vec2(1.0)))) {
        vec3 rgb = texture(picture, at).rgb;
        if (fit.z > 0.5) rgb = mix(vec3(dot(rgb, vec3(0.2126, 0.7152, 0.0722))), rgb, 1.2);
        color = vec4(mix(base, clamp(rgb, 0.0, 1.0), look.x), 1.0);
    }
    vec2 center = box.zw * vec2(0.52, 0.48);
    vec2 radius = max(center, box.zw - center) * 1.41421356;
    float t = length((p - center) / radius);
    vec4 radial = stops3(t, vec4(39.0, 34.0, 71.0, 72.0) / 255.0, 0.03,
        vec4(18.0, 19.0, 39.0, 48.0) / 255.0, 0.55, vec4(9.0, 11.0, 26.0, 175.0) / 255.0);
    vec2 direction = vec2(sin(radians(130.0)), -cos(radians(130.0)));
    float span = abs(box.z * direction.x) + abs(box.w * direction.y);
    float s = dot(p - box.zw * 0.5, direction) / span + 0.5;
    vec4 linear = stops3(clamp(s, 0.0, 1.0), vec4(41.0, 24.0, 56.0, 114.0) / 255.0, 0.0,
        vec4(22.0, 22.0, 37.0, 48.0) / 255.0, 0.45, vec4(9.0, 39.0, 62.0, 92.0) / 255.0);
    color = over(over(radial, linear) * look.y, color);
    outputColor = color;
}`;

// A premultiplied 2D canvas of the stage's size, top row first, for the text over the stage (D807).
const OVERLAY = `#version 300 es
precision highp float;
uniform sampler2D source;
// The lower left corner of the viewport the picture fills.
uniform vec2 origin;
out vec4 outputColor;

void main() {
    vec2 size = vec2(textureSize(source, 0));
    vec2 at = gl_FragCoord.xy - origin;
    outputColor = texture(source, vec2(at.x, size.y - at.y) / size);
}`;

// One direction of a Gaussian blur of sigma `step.z` texels, for the cover.
const BLUR = `#version 300 es
precision highp float;
uniform sampler2D picture;
uniform vec4 step;
out vec4 outputColor;

void main() {
    vec2 size = vec2(textureSize(picture, 0));
    vec2 at = gl_FragCoord.xy / step.w / size;
    vec4 sum = vec4(0.0);
    float total = 0.0;
    for (int i = -12; i <= 12; i++) {
        float x = float(i);
        float weight = exp(-0.5 * x * x / (step.z * step.z));
        sum += texture(picture, at + step.xy * x / size) * weight;
        total += weight;
    }
    outputColor = sum / total;
}`;

function compile(gl, vertex = VERTEX, fragment = FRAGMENT) {
    const program = gl.createProgram();
    for (const [kind, code] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]]) {
        const shader = gl.createShader(kind);
        gl.shaderSource(shader, code);
        gl.compileShader(shader);
        if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
            const log = gl.getShaderInfoLog(shader);
            gl.deleteShader(shader);
            gl.deleteProgram(program);
            throw Error(log);
        }
        gl.attachShader(program, shader);
        gl.deleteShader(shader);
    }
    gl.bindAttribLocation(program, 0, "corner");
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
        const log = gl.getProgramInfoLog(program);
        gl.deleteProgram(program);
        throw Error(log);
    }
    return program;
}

function texture(gl, filter = gl.LINEAR) {
    const handle = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, handle);
    for (const [key, value] of [
        [gl.TEXTURE_MIN_FILTER, filter], [gl.TEXTURE_MAG_FILTER, filter],
        [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE],
    ]) gl.texParameteri(gl.TEXTURE_2D, key, value);
    return handle;
}

/** How much grayscale the effects of a frame ask for, combined, for the background's CSS filter. */
export function grayscaleOf(screen) {
    let kept = 1;
    for (const [kind, params] of screen?.passes ?? []) {
        if (kind === GRAYSCALE) kept *= 1 - Math.min(1, Math.max(0, params[0]));
    }
    return 1 - kept;
}

// Canvas 2D has no stage shader. CSS hue rotation follows the same clock but works in RGB,
// so it approximates the shader's constant saturation and brightness.
export function screenFilter(screen) {
    if (screen?.drawn) return "";
    const gray = grayscaleOf(screen);
    const rainbow = screen?.passes?.find(([kind]) => kind === -1);
    const filters = [];
    if (gray > 0) filters.push(`grayscale(${gray.toFixed(3)})`);
    if (rainbow) filters.push(`hue-rotate(${(60 * rainbow[1][0]).toFixed(3)}deg)`);
    return filters.join(" ");
}

export function screenEffects(gl) {
    let program, vao, locations, targets, corners, quad;
    // Package shaders by their web text: { program, slots, texture } or null where WebGL refused it.
    const custom = new Map();
    let shown = [];
    let backdrop;
    let overlay;

    function setup() {
        program = compile(gl);
        vao = gl.createVertexArray();
        locations = Object.fromEntries(["source", "area", "info", "a", "b"]
            .map((name) => [name, gl.getUniformLocation(program, name)]));
    }

    function customProgram(web) {
        if (custom.has(web)) return custom.get(web);
        if (custom.size >= MAX_PROGRAMS) {
            for (const entry of custom.values()) if (entry) gl.deleteProgram(entry.program);
            custom.clear();
        }
        let entry = null;
        try {
            if (!quad) {
                // Keep the stage's own vertex buffer bound for the shapes drawn next.
                const bound = gl.getParameter(gl.ARRAY_BUFFER_BINDING);
                corners = gl.createBuffer();
                gl.bindBuffer(gl.ARRAY_BUFFER, corners);
                gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 2, 0, 0, 2]), gl.STATIC_DRAW);
                quad = gl.createVertexArray();
                gl.bindVertexArray(quad);
                gl.enableVertexAttribArray(0);
                gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
                gl.bindVertexArray(null);
                gl.bindBuffer(gl.ARRAY_BUFFER, bound);
            }
            const made = compile(gl, CUSTOM_VERTEX, web);
            entry = {
                program: made,
                slots: gl.getUniformLocation(made, "urg_p[0]") ?? gl.getUniformLocation(made, "urg_p"),
                texture: gl.getUniformLocation(made, "screenTexture"),
            };
        } catch (error) {
            console.warn("A package screen effect was left out:", error.message);
        }
        custom.set(web, entry);
        return entry;
    }

    // The cover, blurred as the CSS blurs it, kept while its source and scale stay the same.
    function blurred(source, sigma) {
        const width = source.naturalWidth, height = source.naturalHeight;
        // Blur at a size where the radius is a few texels.
        const shrink = Math.max(1, sigma / 3);
        const w = Math.max(1, Math.round(width / shrink)), h = Math.max(1, Math.round(height / shrink));
        const key = `${source.currentSrc || source.src}|${w}x${h}`;
        if (backdrop?.key === key) return backdrop.texture;
        releaseBackdrop();
        backdrop = { key, program: backdrop?.program, blur: backdrop?.blur };
        const original = texture(gl);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, source);
        const layers = [0, 1].map(() => {
            const handle = texture(gl);
            gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, w, h);
            const framebuffer = gl.createFramebuffer();
            gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
            gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, handle, 0);
            return { handle, framebuffer };
        });
        backdrop.blur ??= compile(gl, VERTEX, BLUR);
        gl.useProgram(backdrop.blur);
        gl.bindVertexArray(vao);
        gl.viewport(0, 0, w, h);
        const step = gl.getUniformLocation(backdrop.blur, "step");
        const local = sigma / shrink;
        // The first pass reads the full cover, so its texel step is in the full size.
        gl.bindFramebuffer(gl.FRAMEBUFFER, layers[0].framebuffer);
        gl.bindTexture(gl.TEXTURE_2D, original);
        gl.uniform4f(step, shrink, 0, local, 1 / shrink);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        gl.bindFramebuffer(gl.FRAMEBUFFER, layers[1].framebuffer);
        gl.bindTexture(gl.TEXTURE_2D, layers[0].handle);
        gl.uniform4f(step, 0, 1, local, 1);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        gl.deleteTexture(original);
        gl.deleteTexture(layers[0].handle);
        for (const layer of layers) gl.deleteFramebuffer(layer.framebuffer);
        backdrop.texture = layers[1].handle;
        backdrop.size = [w, h];
        return backdrop.texture;
    }

    function releaseBackdrop() {
        if (backdrop?.texture) gl.deleteTexture(backdrop.texture);
        if (backdrop?.video) gl.deleteTexture(backdrop.video);
        if (backdrop) backdrop.texture = backdrop.video = backdrop.key = undefined;
    }

    // Draw the background described by `scene` into `framebuffer`, a picture of width × height pixels.
    function drawBackdrop(scene, width, height, framebuffer) {
        const { source, brightness, shade, box, scale } = scene;
        backdrop ??= {};
        backdrop.program ??= compile(gl, VERTEX, BACKDROP);
        let picture = null;
        let fit = [1, 1, 0, 0];
        // A video, or a still frame of it kept in a canvas, is drawn without the cover's filter.
        const image = source?.tagName === "IMG" && source.complete && source.naturalWidth > 0;
        const frame = source?.tagName === "CANVAS" && source.width > 0 && source.height > 0;
        const video = (source?.tagName === "VIDEO" && source.readyState >= 2 && source.videoWidth > 0) || frame;
        if (image || video) {
            const iw = image ? source.naturalWidth : frame ? source.width : source.videoWidth;
            const ih = image ? source.naturalHeight : frame ? source.height : source.videoHeight;
            const cover = Math.max(box[2] / iw, box[3] / ih) * (image ? 1.1 : 1);
            fit = [iw * cover, ih * cover, image ? 1 : 0, 0];
            if (image) {
                // blur(13px) in the element's own pixels, before its 1.1 scale.
                picture = blurred(source, 13 * scale / (cover / 1.1));
            } else {
                backdrop.video ??= texture(gl);
                gl.bindTexture(gl.TEXTURE_2D, backdrop.video);
                gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, source);
                picture = backdrop.video;
            }
        }
        gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
        gl.useProgram(backdrop.program);
        gl.bindVertexArray(vao);
        gl.viewport(0, 0, width, height);
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, picture);
        const at = (name) => gl.getUniformLocation(backdrop.program, name);
        gl.uniform1i(at("picture"), 0);
        gl.uniform4f(at("box"), ...box);
        gl.uniform4f(at("fit"), ...fit);
        gl.uniform4f(at("look"), picture ? brightness : 0, shade, 0, height);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        gl.bindVertexArray(null);
        gl.bindTexture(gl.TEXTURE_2D, null);
    }

    // Blend the 2D canvas `words`, already in the stage's pixels, over the first picture.
    // Draw the 2D canvas of `words` over a canvas of width × height pixels: over all of it, or over `rect`, its
    // part from the top left, when given, so a small picture such as the combo uploads only its own pixels.
    function drawOverlay(words, width, height, framebuffer, rect) {
        overlay ??= { program: compile(gl, VERTEX, OVERLAY), texture: texture(gl) };
        gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
        const origin = rect ? [rect.x, height - rect.y - rect.h] : [0, 0];
        gl.viewport(...origin, rect?.w ?? width, rect?.h ?? height);
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, overlay.texture);
        gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, words);
        gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
        gl.enable(gl.BLEND);
        gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
        gl.useProgram(overlay.program);
        gl.uniform1i(gl.getUniformLocation(overlay.program, "source"), 0);
        gl.uniform2f(gl.getUniformLocation(overlay.program, "origin"), ...origin);
        gl.bindVertexArray(vao);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        gl.bindVertexArray(null);
        gl.bindTexture(gl.TEXTURE_2D, null);
    }

    function release() {
        for (const target of targets?.list ?? []) {
            gl.deleteFramebuffer(target.framebuffer);
            gl.deleteTexture(target.texture);
        }
        targets = undefined;
    }

    function prepareTargets(width, height) {
        if (targets && targets.width === width && targets.height === height) return targets;
        release();
        const list = [0, 1].map(() => {
            const texture = gl.createTexture();
            gl.bindTexture(gl.TEXTURE_2D, texture);
            gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, width, height);
            for (const [key, value] of [
                [gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR],
                [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE],
            ]) gl.texParameteri(gl.TEXTURE_2D, key, value);
            const framebuffer = gl.createFramebuffer();
            gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
            gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texture, 0);
            const complete = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;
            return { texture, framebuffer, complete };
        });
        gl.bindTexture(gl.TEXTURE_2D, null);
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        const complete = list.every((target) => target.complete);
        targets = { width, height, list };
        if (!complete) {
            release();
            throw Error("Screen effect buffer incomplete");
        }
        return targets;
    }

    return {
        // Draw a picture of the page's text into the canvas itself, between the stage's own drawing calls (D809).
        overlay(words, width, height) {
            drawOverlay(words.canvas, width, height, null, words.rect);
        },
        bytes() {
            const cover = backdrop?.size ? backdrop.size[0] * backdrop.size[1] * 4 : 0;
            return (targets ? 2 * targets.width * targets.height * 4 : 0) + cover;
        },
        // The package shaders of the shown chart, from the view's `screenPrograms`.
        programs(list) {
            shown = Array.isArray(list) ? list : [];
        },
        // Draw the stage with drawStage() under the effects of `screen` (drawStage("floor") and drawStage("rest") for
        // its fixed shapes and the rest), in a canvas of width × height pixels,
        // over `scene`, the background, when given. Returns false, having drawn nothing, when the effects cannot
        // run, so the caller draws as usual.
        run(drawStage, width, height, screen, restore, scene, overlay) {
            // Make room for the frame's package shaders before compiling any, as the desktop player does, so a
            // later pass can't delete the program of an earlier one in the same frame.
            const wanted = new Set((screen?.passes ?? [])
                .filter(([kind]) => kind === "custom")
                .map(([, index]) => shown[index]?.web)
                .filter((web) => typeof web === "string"));
            const missing = [...wanted].filter((web) => !custom.has(web)).length;
            if (custom.size + missing > MAX_PROGRAMS) {
                for (const [web, entry] of custom) {
                    if (wanted.has(web)) continue;
                    if (entry) gl.deleteProgram(entry.program);
                    custom.delete(web);
                }
            }
            const passes = (screen?.passes ?? []).filter(([kind, index]) => {
                if (kind !== "custom") return true;
                const web = shown[index]?.web;
                return typeof web === "string" && customProgram(web) !== null;
            });
            // Reserve space for the player's optional hue rotation even on effect-heavy charts.
            if (passes.length > MAX_CHART_PASSES) {
                const last = passes.at(-1);
                passes.length = MAX_CHART_PASSES;
                if (last[0] === -1) passes.push(last);
            }
            if (!passes.length) return false;
            let pictures;
            try {
                if (!program) setup();
                pictures = prepareTargets(width, height).list;
            } catch (error) {
                console.warn(error.message);
                return false;
            }
            gl.bindFramebuffer(gl.FRAMEBUFFER, pictures[0].framebuffer);
            gl.viewport(0, 0, width, height);
            gl.clear(gl.COLOR_BUFFER_BIT);
            if (scene) {
                try {
                    gl.disable(gl.BLEND);
                    drawBackdrop(scene, width, height, pictures[0].framebuffer);
                } catch (error) {
                    gl.bindVertexArray(null);
                    gl.bindFramebuffer(gl.FRAMEBUFFER, pictures[0].framebuffer);
                    console.warn(error.message);
                    gl.clear(gl.COLOR_BUFFER_BIT);
                    scene = undefined;
                }
                gl.enable(gl.BLEND);
                restore();
                gl.viewport(0, 0, width, height);
            }
            // Text the page draws with the stage goes under the effects too (D807): the combo under the notes, and
            // over them the chart's own text and, for a global effect, the song's title and score.
            // On the ring the combo lies over the disc and under the notes (D809).
            const words = overlay?.();
            const layer = (picture) => {
                if (!picture) return;
                try {
                    drawOverlay(picture.canvas, width, height, pictures[0].framebuffer, picture.rect);
                } catch (error) {
                    console.warn(error.message);
                }
                restore();
                gl.viewport(0, 0, width, height);
            };
            layer(words?.videos);
            if (words?.floor) {
                drawStage("floor");
                layer(words.under);
                drawStage("rest");
            } else {
                layer(words?.under);
                drawStage();
            }
            layer(words?.over);
            gl.disable(gl.BLEND);
            gl.useProgram(program);
            gl.bindVertexArray(vao);
            gl.activeTexture(gl.TEXTURE0);
            gl.uniform1i(locations.source, 0);
            gl.uniform4f(locations.area, 0, 0, width, height);
            const slots = new Float32Array(SLOTS * 4);
            passes.forEach(([kind, params, values], index) => {
                const read = index % 2;
                const last = index + 1 === passes.length;
                gl.bindFramebuffer(gl.FRAMEBUFFER, last ? null : pictures[1 - read].framebuffer);
                gl.bindTexture(gl.TEXTURE_2D, pictures[read].texture);
                if (kind === "custom") {
                    const entry = customProgram(shown[params].web);
                    slots.fill(0);
                    slots.set([width, height, screen.time, 0]);
                    (values ?? []).slice(0, SLOTS - FIRST_PARAM)
                        .forEach((value, slot) => slots.set(value.slice(0, 4), (FIRST_PARAM + slot) * 4));
                    gl.useProgram(entry.program);
                    gl.bindVertexArray(quad);
                    gl.uniform4fv(entry.slots, slots);
                    gl.uniform1i(entry.texture, 0);
                    gl.drawArrays(gl.TRIANGLES, 0, 3);
                    gl.useProgram(program);
                    gl.bindVertexArray(vao);
                    return;
                }
                gl.uniform4f(locations.info, screen.time, 0, kind, height / PHIRA_HEIGHT);
                gl.uniform4f(locations.a, params[0], params[1], params[2], params[3]);
                gl.uniform4f(locations.b, params[4], params[5], params[6], params[7]);
                gl.drawArrays(gl.TRIANGLES, 0, 3);
            });
            screen.drawn = true;
            gl.bindTexture(gl.TEXTURE_2D, null);
            gl.bindVertexArray(null);
            gl.enable(gl.BLEND);
            restore();
            return true;
        },
        release() {
            release();
            releaseBackdrop();
        },
        dispose() {
            release();
            releaseBackdrop();
            for (const entry of custom.values()) if (entry) gl.deleteProgram(entry.program);
            custom.clear();
            for (const made of [program, backdrop?.program, backdrop?.blur, overlay?.program]) {
                if (made) gl.deleteProgram(made);
            }
            if (overlay?.texture) gl.deleteTexture(overlay.texture);
            if (vao) gl.deleteVertexArray(vao);
            if (quad) gl.deleteVertexArray(quad);
            if (corners) gl.deleteBuffer(corners);
        },
    };
}
