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
    _pad: f32,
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
    // Expand an oriented quad around the capsule, padded by 1.5 px for AA.
    let pad = r + 1.5 * u.px_mm;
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
    // Thin features are kept at least ~1px visible so the model never loses them.
    let cov = clamp(0.5 - d / max(u.px_mm, 1e-6), 0.0, 1.0);
    if (cov <= 0.0) { discard; }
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
