// Phira's built-in screen effects over the WebGL stage (D796). The same math as desktop/screen.wgsl, on the
// premultiplied canvas. The stage is drawn into a texture, each effect reads the last picture and writes the
// next, and the last one writes into the canvas. Grayscale also reaches the background through CSS.
const MAX_PASSES = 16;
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
    if (kind == 0) outputColor = chromatic(uv);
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

function compile(gl) {
    const program = gl.createProgram();
    for (const [kind, code] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]]) {
        const shader = gl.createShader(kind);
        gl.shaderSource(shader, code);
        gl.compileShader(shader);
        if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(shader));
        gl.attachShader(program, shader);
        gl.deleteShader(shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(program));
    return program;
}

/** How much grayscale the effects of a frame ask for, combined, for the background's CSS filter. */
export function grayscaleOf(screen) {
    let kept = 1;
    for (const [kind, params] of screen?.passes ?? []) {
        if (kind === GRAYSCALE) kept *= 1 - Math.min(1, Math.max(0, params[0]));
    }
    return 1 - kept;
}

export function screenEffects(gl) {
    let program, vao, locations, targets;

    function setup() {
        program = compile(gl);
        vao = gl.createVertexArray();
        locations = Object.fromEntries(["source", "area", "info", "a", "b"]
            .map((name) => [name, gl.getUniformLocation(program, name)]));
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
        bytes() {
            return targets ? 2 * targets.width * targets.height * 4 : 0;
        },
        // Draw the stage with drawStage() under the effects of `screen`, in a canvas of width × height pixels.
        // Returns false, having drawn nothing, when the effects cannot run, so the caller draws as usual.
        run(drawStage, width, height, screen, restore) {
            const passes = (screen?.passes ?? []).slice(0, MAX_PASSES);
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
            drawStage();
            gl.disable(gl.BLEND);
            gl.useProgram(program);
            gl.bindVertexArray(vao);
            gl.activeTexture(gl.TEXTURE0);
            gl.uniform1i(locations.source, 0);
            gl.uniform4f(locations.area, 0, 0, width, height);
            passes.forEach(([kind, params], index) => {
                const read = index % 2;
                const last = index + 1 === passes.length;
                gl.bindFramebuffer(gl.FRAMEBUFFER, last ? null : pictures[1 - read].framebuffer);
                gl.bindTexture(gl.TEXTURE_2D, pictures[read].texture);
                gl.uniform4f(locations.info, screen.time, 0, kind, height / PHIRA_HEIGHT);
                gl.uniform4f(locations.a, params[0], params[1], params[2], params[3]);
                gl.uniform4f(locations.b, params[4], params[5], params[6], params[7]);
                gl.drawArrays(gl.TRIANGLES, 0, 3);
            });
            gl.bindTexture(gl.TEXTURE_2D, null);
            gl.bindVertexArray(null);
            gl.enable(gl.BLEND);
            restore();
            return true;
        },
        release,
        dispose() {
            release();
            if (program) gl.deleteProgram(program);
            if (vao) gl.deleteVertexArray(vao);
        },
    };
}
