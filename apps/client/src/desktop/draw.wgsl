// One instance is three vec4s. For shapes the layout is urg_renderer::batch::Batch.
struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) style: vec4f,
    @location(2) tint: vec4f,
};

@group(0) @binding(0) var<uniform> viewport: vec4f;
@group(1) @binding(0) var art: texture_2d<f32>;
@group(1) @binding(1) var filtering: sampler;
@group(2) @binding(0) var chart: texture_2d<f32>;

override RING_SIDES: u32;
const TRIANGLE = -1.0;

@vertex
fn vertex(
    @builtin(vertex_index) index: u32,
    @location(0) pose: vec4f,
    @location(1) style: vec4f,
    @location(2) tint: vec4f,
) -> Vertex {
    if style.z == TRIANGLE {
        // Reuse the quad strip. Repeating vertex 2 makes the second triangle degenerate.
        let edge = select(pose.zw, style.xy, index >= 2u);
        let p = pose.xy + select(vec2f(0.0), edge, index > 0u);
        let clip = p / viewport.xy * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
        return Vertex(vec4f(clip, 0.0, 1.0), vec2f(0.0), style, tint);
    }
    let corner = vec2f(f32(index & 1u), f32(index >> 1u)) * 2.0 - 1.0;
    var local = corner * (style.xy + 1.0);
    if index >= 4u {
        // Alternate the inner and outer vertices. Close the strip with the first
        // pair again so the seam matches exactly. The outer polygon must contain
        // the entire antialiasing ramp, even halfway between neighbouring vertices.
        let step = radians(360.0 / f32(RING_SIDES));
        let angle = f32(((index - 4u) >> 1u) % RING_SIDES) * step;
        let inner = style.x - style.w - 1.0;
        let outer = (style.x + 1.0) / cos(0.5 * step);
        let radius = select(inner, outer, (index & 1u) != 0u);
        local = vec2f(cos(angle), sin(angle)) * radius;
    }
    let position = pose.xy + mat2x2f(pose.zw, vec2f(-pose.w, pose.z)) * local;
    let clip = position / viewport.xy * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
    return Vertex(vec4f(clip, 0.0, 1.0), local, style, tint);
}

fn cover(d: f32) -> f32 {
    let width = 0.75 / viewport.z;
    return 1.0 - smoothstep(-width, width, d);
}

fn box_distance(local: vec2f, style: vec4f) -> f32 {
    let q = abs(local) - style.xy + style.z;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - style.z;
}

// A five-pointed star pointing up with its points `r` from the center (D825), as Inigo Quilez's star distance
// with `sharpness` for its m. Local y grows downwards, so up is negative y.
// Half the angle between two points, a tenth of a turn, and its cosine and sine. Module constants, because naga 25
// rejects a constant vector bound with `let` inside a function once it applies the pipeline's overrides.
const STAR_AN: f32 = 0.6283185;
const STAR_ACS: vec2f = vec2f(0.809017, 0.5877853);

fn star_distance(local: vec2f, r: f32, sharpness: f32) -> f32 {
    let acs = STAR_ACS;
    let an = STAR_AN;
    let en = 3.14159265 / sharpness;
    let ecs = vec2f(cos(en), sin(en));
    let angle = atan2(local.x, -local.y);
    let bn = angle - 2.0 * an * floor(angle / (2.0 * an)) - an;
    var p = length(local) * vec2f(cos(bn), abs(sin(bn)));
    p -= r * acs;
    p += ecs * clamp(-dot(p, ecs), 0.0, r * acs.y / ecs.y);
    return length(p) * sign(p.x);
}

fn shape_distance(local: vec2f, style: vec4f) -> f32 {
    if style.z < 0.0 {
        return star_distance(local, style.x, -style.z);
    }
    return box_distance(local, style);
}

fn output(rgb: vec3f, alpha: f32) -> vec4f {
    if viewport.w > 0.5 {
        let linear = select(pow((rgb + 0.055) / 1.055, vec3f(2.4)), rgb / 12.92, rgb <= vec3f(0.04045));
        return vec4f(linear, alpha);
    }
    return vec4f(rgb, alpha);
}

fn draw_shape(v: Vertex) -> vec4f {
    if v.style.z == TRIANGLE {
        return output(v.tint.rgb, v.tint.a);
    }
    var d = shape_distance(v.local, v.style);
    if v.style.w > 0.0 {
        d = max(d, -d - v.style.w);
    }
    var alpha = cover(d);
    if v.style.w == -2.0 {
        let t = clamp(0.5 + 0.5 * v.local.y / max(0.01, v.style.y), 0.0, 1.0);
        alpha *= t * t;
    } else if v.style.w < 0.0 {
        alpha = pow(clamp(-d / max(0.01, min(v.style.x, v.style.y)), 0.0, 1.0), 2.2);
    }
    return output(v.tint.rgb, alpha * v.tint.a);
}

@fragment
fn shape(v: Vertex) -> @location(0) vec4f {
    return draw_shape(v);
}

@fragment
fn skinned(v: Vertex) -> @location(0) vec4f {
    if v.style.z > -4.0 {
        return draw_shape(v);
    }
    // The two packed axes are documented on Batch::sprite. Clamp to the outer
    // texel centres of this frame so filtering cannot bleed from a neighbour.
    let flip = v.style.w < 0.0;
    let axes = vec2f(-4.0 - v.style.z, select(v.style.w, -1.0 - v.style.w, flip));
    let extent = floor(axes / 4096.0);
    let start = axes - extent * 4096.0;
    let scale = vec2f(1.0, select(1.0, -1.0, flip));
    let pos = (v.local / (2.0 * v.style.xy) * scale + 0.5) * (extent + 1.0);
    let pixel = start + clamp(pos, vec2f(0.5), extent + 0.5);
    var texel: vec4f;
    if v.tint.a < 0.0 {
        texel = textureSampleLevel(chart, filtering, pixel / vec2f(textureDimensions(chart)), 0.0);
    } else {
        texel = textureSampleLevel(art, filtering, pixel / vec2f(textureDimensions(art)), 0.0);
    }
    let edge = abs(v.local) - v.style.xy;
    return output(texel.rgb * v.tint.rgb, texel.a * abs(v.tint.a) * cover(max(edge.x, edge.y)));
}

@fragment
fn picture(v: Vertex) -> @location(0) vec4f {
    let uv = v.local / (2.0 * v.style.xy) * v.tint.zw + 0.5;
    let color = textureSample(art, filtering, uv);
    let alpha = cover(box_distance(v.local, v.style)) * color.a * v.tint.y;
    // A video picture carries the color it is multiplied by, packed as 1 + 0xRRGGBB, where a shape has its stroke.
    var multiply = vec3f(1.0);
    if v.style.w > 0.5 {
        let rgb = u32(v.style.w - 0.5);
        multiply = vec3f(f32((rgb >> 16u) & 255u), f32((rgb >> 8u) & 255u), f32(rgb & 255u)) / 255.0;
    }
    return output(color.rgb * v.tint.x * multiply, alpha);
}
