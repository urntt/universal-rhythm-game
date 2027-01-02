// Phira's built-in screen effects over the stage (D796). Written for URG from what each effect does on screen;
// no shader of Phira is used. Each pass reads the whole frame and changes only the stage area.

struct Effect {
    // The stage in target pixels: x, y, width, height.
    area: vec4f,
    // Chart time in seconds, whether the target is sRGB, the preset, and how many target pixels make one pixel of
    // Phira's 1080-pixel-high screen.
    info: vec4f,
    a: vec4f,
    b: vec4f,
};

@group(0) @binding(0) var<uniform> effect: Effect;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var filtering: sampler;

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4f(corner * 2.0 - 1.0, 0.0, 1.0);
}

fn to_display(linear: vec3f) -> vec3f {
    return select(1.055 * pow(linear, vec3f(1.0 / 2.4)) - 0.055, linear * 12.92, linear <= vec3f(0.0031308));
}

fn to_linear(rgb: vec3f) -> vec3f {
    return select(pow((rgb + 0.055) / 1.055, vec3f(2.4)), rgb / 12.92, rgb <= vec3f(0.04045));
}

// The stage at uv, from 0 to 1 across it, in the color space the picture was drawn in.
fn fetch(uv: vec2f) -> vec4f {
    let size = vec2f(textureDimensions(source));
    let pixel = effect.area.xy + clamp(uv, vec2f(0.0), vec2f(1.0)) * effect.area.zw;
    var color = textureSampleLevel(source, filtering, pixel / size, 0.0);
    if effect.info.y > 0.5 {
        color = vec4f(to_display(color.rgb), color.a);
    }
    return color;
}

// Cycle the six edges of a constant-chroma hexagon. The minimum, maximum and alpha are unchanged,
// so this works on the premultiplied stage as well as opaque video.
fn rainbow(uv: vec2f) -> vec4f {
    let c = fetch(uv);
    let low = min(c.r, min(c.g, c.b));
    let high = max(c.r, max(c.g, c.b));
    let span = high - low;
    if (span < 0.000001) { return c; }
    var sector: f32;
    if (c.r == high) {
        sector = (c.g - c.b) / span;
    } else if (c.g == high) {
        sector = 2.0 + (c.b - c.r) / span;
    } else {
        sector = 4.0 + (c.r - c.g) / span;
    }
    let shifted = 6.0 * fract((sector + effect.a.x) / 6.0);
    let rising = low + span * fract(shifted);
    let falling = high - span * fract(shifted);
    if (shifted < 1.0) { return vec4f(high, rising, low, c.a); }
    if (shifted < 2.0) { return vec4f(falling, high, low, c.a); }
    if (shifted < 3.0) { return vec4f(low, high, rising, c.a); }
    if (shifted < 4.0) { return vec4f(low, falling, high, c.a); }
    if (shifted < 5.0) { return vec4f(rising, low, high, c.a); }
    return vec4f(high, low, falling, c.a);
}

fn hash(p: vec2f) -> f32 {
    return fract(sin(dot(p, vec2f(12.9898, 78.233))) * 43758.5453);
}

// Distances along the stage measured in its height, so circles stay round.
fn aspect() -> vec2f {
    return vec2f(effect.area.z / effect.area.w, 1.0);
}

fn chromatic(uv: vec2f) -> vec4f {
    let count = max(1, i32(effect.a.x));
    let shift = (uv - 0.5) * effect.a.y;
    var red = 0.0;
    var blue = 0.0;
    for (var i = 1; i <= count; i++) {
        let t = f32(i) / f32(count);
        red += fetch(uv + shift * t).r;
        blue += fetch(uv - shift * t).b;
    }
    let middle = fetch(uv);
    return vec4f(red / f32(count), middle.g, blue / f32(count), middle.a);
}

fn circle_blur(uv: vec2f) -> vec4f {
    let radius = effect.a.x * effect.info.w / effect.area.zw;
    var color = fetch(uv);
    for (var ring = 1; ring <= 2; ring++) {
        for (var i = 0; i < 12; i++) {
            let angle = f32(i) * 0.5235988 + f32(ring) * 0.2617994;
            let offset = vec2f(cos(angle), sin(angle)) * radius * (f32(ring) * 0.5);
            color = max(color, fetch(uv + offset));
        }
    }
    return color;
}

fn fisheye(uv: vec2f) -> vec4f {
    let p = (uv - 0.5) * aspect();
    let bent = p * (1.0 + effect.a.x * dot(p, p) * 4.0);
    return fetch(bent / aspect() + 0.5);
}

fn glitch(uv: vec2f) -> vec4f {
    let frame = floor(effect.info.x * effect.a.z);
    let row = floor(uv.y * max(1.0, effect.a.w));
    let roll = hash(vec2f(row, frame));
    if roll >= effect.a.y {
        return fetch(uv);
    }
    let moved = uv + vec2f((hash(vec2f(row + 17.0, frame)) - 0.5) * 2.0 * effect.a.x, 0.0);
    let split = vec2f(effect.b.x, 0.0);
    let middle = fetch(moved);
    return vec4f(fetch(moved + split).r, middle.g, fetch(moved - split).b, middle.a);
}

fn grayscale(uv: vec2f) -> vec4f {
    let color = fetch(uv);
    let luma = dot(color.rgb, vec3f(0.299, 0.587, 0.114));
    return vec4f(mix(color.rgb, vec3f(luma), clamp(effect.a.x, 0.0, 1.0)), color.a);
}

fn noise(uv: vec2f, pixel: vec2f) -> vec4f {
    let seed = effect.a.x + floor(effect.info.x * 30.0);
    let jitter = vec2f(hash(pixel + seed), hash(pixel.yx * 1.31 + seed + 7.0)) - 0.5;
    return fetch(uv + jitter * effect.a.y / aspect());
}

fn pixelate(uv: vec2f) -> vec4f {
    let cell = max(1.0, effect.a.x * effect.info.w);
    let pixel = uv * effect.area.zw;
    return fetch((floor(pixel / cell) + 0.5) * cell / effect.area.zw);
}

fn radial_blur(uv: vec2f) -> vec4f {
    let center = vec2f(effect.a.x, 1.0 - effect.a.y);
    let count = max(1, i32(effect.a.w));
    var color = vec4f(0.0);
    for (var i = 0; i < count; i++) {
        color += fetch(uv + (center - uv) * effect.a.z * f32(i));
    }
    return color / f32(count);
}

fn shockwave(uv: vec2f) -> vec4f {
    let center = vec2f(effect.a.y, 1.0 - effect.a.z);
    let away = (uv - center) * aspect();
    let distance = length(away);
    let ring = distance - effect.a.x;
    if abs(ring) >= effect.a.w || distance <= 0.0 {
        return fetch(uv);
    }
    let bend = 1.0 - pow(min(1.0, abs(ring * effect.b.y)), max(0.01, effect.b.x));
    return fetch(uv + away / distance * ring * bend / aspect());
}

fn vignette(uv: vec2f) -> vec4f {
    let color = fetch(uv);
    let edge = uv * (1.0 - uv);
    let lit = pow(clamp(edge.x * edge.y * effect.b.y, 0.0, 1.0), max(0.0, effect.b.x));
    let shade = mix(1.0, lit, clamp(effect.a.w, 0.0, 1.0));
    return vec4f(mix(effect.a.rgb, color.rgb, shade), color.a);
}

@fragment
fn fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let local = position.xy - effect.area.xy;
    if any(local < vec2f(0.0)) || any(local >= effect.area.zw) {
        return textureLoad(source, vec2i(position.xy), 0);
    }
    let uv = local / effect.area.zw;
    var color: vec4f;
    switch i32(effect.info.z) {
        case -1: { color = rainbow(uv); }
        case 0: { color = chromatic(uv); }
        case 1: { color = circle_blur(uv); }
        case 2: { color = fisheye(uv); }
        case 3: { color = glitch(uv); }
        case 4: { color = grayscale(uv); }
        case 5: { color = noise(uv, local); }
        case 6: { color = pixelate(uv); }
        case 7: { color = radial_blur(uv); }
        case 8: { color = shockwave(uv); }
        default: { color = vignette(uv); }
    }
    if effect.info.y > 0.5 {
        color = vec4f(to_linear(color.rgb), color.a);
    }
    return color;
}
