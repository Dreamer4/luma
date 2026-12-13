// Draws one textured quad. Corners are given in physical screen pixels, which lets the CPU
// apply any zoom / pan / rotation / flip without touching the texture.

struct Params {
    corners01: vec4<f32>, // top-left.xy, top-right.xy   (of the source image)
    corners23: vec4<f32>, // bottom-left.xy, bottom-right.xy
    viewport: vec4<f32>,  // viewport w, h, texture w, h
    opts: vec4<f32>,      // mode (0 nearest, 1 linear, 2 smooth), screen px per texel, checker size px (0 = off), _
    check_a: vec4<f32>,
    check_b: vec4<f32>,
};

@group(0) @binding(0) var<uniform> P: Params;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp_linear: sampler;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) screen: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VOut {
    var uvs = array<vec2<f32>, 4>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 1.0));
    let uv = uvs[vi];
    let top = mix(P.corners01.xy, P.corners01.zw, uv.x);
    let bottom = mix(P.corners23.xy, P.corners23.zw, uv.x);
    let p = mix(top, bottom, uv.y);
    var out: VOut;
    out.pos = vec4<f32>(p.x / P.viewport.x * 2.0 - 1.0, 1.0 - p.y / P.viewport.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    out.screen = p;
    return out;
}

// Catmull-Rom bicubic filtering using four bilinear taps.
// Exact texel fetch (no filtering). Avoids a second sampler, which GL/GLES cannot combine
// with the same texture.
fn sample_nearest(uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<i32>(P.viewport.zw);
    let t = clamp(vec2<i32>(floor(uv * P.viewport.zw)), vec2<i32>(0), size - vec2<i32>(1));
    return textureLoad(tex, t, 0);
}

fn sample_bicubic(uv: vec2<f32>) -> vec4<f32> {
    let size = P.viewport.zw;
    let pos = uv * size;
    let tc = floor(pos - 0.5) + 0.5;
    let f = pos - tc;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let s0 = w0 + w1;
    let s1 = w2 + w3;
    let f0 = w1 / s0;
    let f1 = w3 / s1;
    let t0 = (tc - 1.0 + f0) / size;
    let t1 = (tc + 1.0 + f1) / size;
    var c = textureSampleLevel(tex, samp_linear, vec2<f32>(t0.x, t0.y), 0.0) * (s0.x * s0.y);
    c += textureSampleLevel(tex, samp_linear, vec2<f32>(t1.x, t0.y), 0.0) * (s1.x * s0.y);
    c += textureSampleLevel(tex, samp_linear, vec2<f32>(t0.x, t1.y), 0.0) * (s0.x * s1.y);
    c += textureSampleLevel(tex, samp_linear, vec2<f32>(t1.x, t1.y), 0.0) * (s1.x * s1.y);
    // Negative lobes can overshoot; keep the premultiplied color valid.
    let a = clamp(c.a, 0.0, 1.0);
    return vec4<f32>(clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(a)), a);
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    let mode = P.opts.x;
    let scale = P.opts.y; // screen pixels per texel
    var c: vec4<f32>;
    if (scale < 1.0) {
        // Minification: trilinear + anisotropic using the mip chain.
        c = textureSample(tex, samp_linear, in.uv);
    } else if (mode < 0.5) {
        c = sample_nearest(in.uv);
    } else if (mode < 1.5) {
        c = textureSampleLevel(tex, samp_linear, in.uv, 0.0);
    } else if (scale > 12.0) {
        // Show the pixel grid when zoomed far in.
        c = sample_nearest(in.uv);
    } else {
        c = sample_bicubic(in.uv);
    }

    if (P.opts.z > 0.0) {
        let cell = floor(in.screen / P.opts.z);
        let odd = (i32(cell.x) + i32(cell.y)) & 1;
        let checker = select(P.check_a.rgb, P.check_b.rgb, odd == 1);
        return vec4<f32>(c.rgb + (1.0 - c.a) * checker, 1.0);
    }
    return c; // premultiplied; blended over the clear color
}
