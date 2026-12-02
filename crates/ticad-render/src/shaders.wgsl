struct LayerU {
    // mm -> NDC: ndc = (p - origin) * scale + vec2(-1, 1) with y flipped in scale
    origin: vec2<f32>,
    scale: vec2<f32>,
    color: vec4<f32>,
    // rgb used for highlighted net items
    hl_color: vec4<f32>,
    px_mm: f32,      // size of one pixel in mm
    hl_net: u32,     // 0 = no highlight
    dim_others: f32, // 0..1 how much to fade non-highlighted items when hl_net != 0
    aa_mode: u32,    // 0 = off, 1 = fast, 2 = high
};

@group(0) @binding(0) var<uniform> u: LayerU;

fn to_ndc(p: vec2<f32>) -> vec4<f32> {
    let n = (p - u.origin) * u.scale + vec2<f32>(-1.0, 1.0);
    return vec4<f32>(n, 0.0, 1.0);
}

fn shade(net: u32) -> vec4<f32> {
    if (u.hl_net != 0u) {
        if (net == u.hl_net) {
            return u.hl_color;
        }
        return vec4<f32>(u.color.rgb * (1.0 - u.dim_others), u.color.a);
    }
    return u.color;
}

// ---------------- capsules ----------------
struct CapOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec2<f32>,
    @location(1) @interpolate(flat) a: vec2<f32>,
    @location(2) @interpolate(flat) b: vec2<f32>,
    @location(3) @interpolate(flat) r: f32,
    @location(4) @interpolate(flat) net: u32,
};

@vertex
fn vs_cap(@builtin(vertex_index) vi: u32,
          @location(0) a: vec2<f32>, @location(1) b: vec2<f32>,
          @location(2) r: f32, @location(3) net: u32) -> CapOut {
    // Expand an oriented quad around the capsule; Off needs only a small margin for binary coverage.
    let aa_pad = select(1.5, 0.5, u.aa_mode == 0u);
    let pad = r + aa_pad * u.px_mm;
    var dir = b - a;
    let len = length(dir);
    if (len < 1e-9) { dir = vec2<f32>(1.0, 0.0); } else { dir = dir / len; }
    let nrm = vec2<f32>(-dir.y, dir.x);
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
    let c = corners[vi];
    let along = select(a - dir * pad, b + dir * pad, c.x > 0.0);
    let p = along + nrm * pad * c.y;
    var o: CapOut;
    o.pos = to_ndc(p);
    o.p = p; o.a = a; o.b = b; o.r = r; o.net = net;
    return o;
}

@fragment
fn fs_cap(i: CapOut) -> @location(0) vec4<f32> {
    let ab = i.b - i.a;
    let l2 = dot(ab, ab);
    var t = 0.0;
    if (l2 > 0.0) { t = clamp(dot(i.p - i.a, ab) / l2, 0.0, 1.0); }
    let d = length(i.p - (i.a + ab * t)) - i.r;
    var cov = 1.0;
    if (u.aa_mode == 0u) {
        if (d > 0.0) { discard; }
    } else if (u.aa_mode == 1u) {
        // Thin features are kept at least ~1px visible so the model never loses them.
        cov = clamp(0.5 - d / max(u.px_mm, 1e-6), 0.0, 1.0);
        if (cov <= 0.0) { discard; }
    } else {
        let w = 0.75 * max(u.px_mm, 1e-6);
        cov = 1.0 - smoothstep(-w, w, d);
        if (cov <= 0.0) { discard; }
    }
    let c = shade(i.net);
    return vec4<f32>(c.rgb, c.a * cov);
}

// ---------------- triangles ----------------
struct TriOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) net: u32,
};

@vertex
fn vs_tri(@location(0) p: vec2<f32>, @location(1) net: u32) -> TriOut {
    var o: TriOut;
    o.pos = to_ndc(p);
    o.net = net;
    return o;
}

@fragment
fn fs_tri(i: TriOut) -> @location(0) vec4<f32> {
    return shade(i.net);
}

// ---------------- layer compositing ----------------
struct CompU {
    uv_offset: vec2<f32>,
    uv_scale: vec2<f32>,
    tint: vec4<f32>,
};

@group(0) @binding(0) var<uniform> comp_u: CompU;
@group(0) @binding(1) var comp_tex: texture_2d<f32>;
@group(0) @binding(2) var comp_samp: sampler;

struct CompOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_comp(@builtin(vertex_index) vi: u32) -> CompOut {
    var pos = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0)
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 0.0)
    );
    var o: CompOut;
    o.pos = vec4<f32>(pos[vi], 0.0, 1.0);
    o.uv = uvs[vi] * comp_u.uv_scale + comp_u.uv_offset;
    return o;
}

@fragment
fn fs_comp(i: CompOut) -> @location(0) vec4<f32> {
    let s = textureSample(comp_tex, comp_samp, i.uv);
    if (i.uv.x < 0.0 || i.uv.x > 1.0 || i.uv.y < 0.0 || i.uv.y > 1.0) {
        discard;
    }
    return vec4<f32>(s.rgb * comp_u.tint.rgb, s.a * comp_u.tint.a);
}
