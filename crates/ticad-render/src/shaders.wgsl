struct ClassU {
    visible: u32,
    outline: u32,
    opacity: f32,
    extra: u32,
};

struct LayerU {
    // mm -> NDC: ndc = (p - origin) * scale + vec2(-1, 1) with y flipped in scale
    origin: vec2<f32>,
    scale: vec2<f32>,
    color: vec4<f32>,
    // rgb used for highlighted net items
    hl_color: vec4<f32>,
    px_mm: f32,         // size of one pixel in mm
    has_highlight: u32, // bit 0 = dim non-highlighted nets, bit 1 = use hl_color override
    dim_intensity: f32, // 0..1 brightness multiplier for dimmed nets
    aa_mode: u32,       // 0 = off, 1 = fast, 2 = high
    classes: array<ClassU, 16>,
};

@group(0) @binding(0) var<uniform> u: LayerU;
@group(0) @binding(1) var net_table: texture_2d<f32>;

const NET_FLAG_COLOR: u32 = 1u;
const NET_FLAG_HIGHLIGHTED: u32 = 2u;
const NET_FLAG_DIMMED: u32 = 4u;
const NET_FLAG_MASKED: u32 = 8u;
const HATCH_PERIOD_PX: f32 = 8.0;
const EDGE_HATCH_BAND_PX: f32 = 8.0;

fn hatch_coverage(pos_xy: vec2<f32>) -> f32 {
    let phase = fract((pos_xy.x + pos_xy.y) / HATCH_PERIOD_PX) * HATCH_PERIOD_PX;
    let d = min(phase, HATCH_PERIOD_PX - phase);
    return clamp(1.0 - d, 0.0, 1.0);
}

struct NetShade {
    color: vec4<f32>,
    masked: bool,
};

fn to_ndc(p: vec2<f32>) -> vec4<f32> {
    let n = (p - u.origin) * u.scale + vec2<f32>(-1.0, 1.0);
    return vec4<f32>(n, 0.0, 1.0);
}

fn shade_net(net: u32) -> NetShade {
    let dims = textureDimensions(net_table, 0);
    let w = max(dims.x, 1u);
    let x = net % w;
    let y = net / w;
    var flags = 0u;
    var tex = vec4<f32>(0.0);
    if (y < dims.y) {
        tex = textureLoad(net_table, vec2<i32>(i32(x), i32(y)), 0);
        flags = u32(tex.a * 255.0 + 0.5);
    }
    if ((flags & NET_FLAG_MASKED) != 0u) {
        return NetShade(vec4<f32>(0.0), true);
    }
    let has_global_hl = (u.has_highlight & 1u) != 0u;
    let has_hl_color = (u.has_highlight & 2u) != 0u;
    let is_hl = (flags & NET_FLAG_HIGHLIGHTED) != 0u;
    let has_color = (flags & NET_FLAG_COLOR) != 0u;
    var rgb = u.color.rgb;
    var a = u.color.a;
    if (has_color) {
        rgb = tex.rgb;
    } else if (is_hl && has_hl_color) {
        rgb = u.hl_color.rgb;
        a = u.hl_color.a;
    }
    let is_dimmed = !is_hl && (((flags & NET_FLAG_DIMMED) != 0u) || has_global_hl);
    if (is_dimmed) {
        rgb = rgb * u.dim_intensity;
    }
    return NetShade(vec4<f32>(rgb, a), false);
}

// ---------------- capsules ----------------
struct CapOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec2<f32>,
    @location(1) @interpolate(flat) a: vec2<f32>,
    @location(2) @interpolate(flat) b: vec2<f32>,
    @location(3) @interpolate(flat) r: f32,
    @location(4) @interpolate(flat) net: u32,
    @location(5) @interpolate(flat) class_flags: u32,
};

@vertex
fn vs_cap(@builtin(vertex_index) vi: u32,
          @location(0) a: vec2<f32>, @location(1) b: vec2<f32>,
          @location(2) r: f32, @location(3) net: u32, @location(4) class_flags: u32) -> CapOut {
    let cls = min(class_flags & 0xffu, 15u);
    let cs = u.classes[cls];
    let outline_only = (class_flags & 0x100u) != 0u;
    var o: CapOut;
    if (cs.visible == 0u || cs.opacity <= 0.0 || (outline_only && cs.outline == 0u)) {
        o.pos = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        o.p = vec2<f32>(0.0, 0.0); o.a = a; o.b = b; o.r = r; o.net = net; o.class_flags = class_flags;
        return o;
    }
    // Expand an oriented quad around the capsule; Off needs only a small margin for binary coverage.
    let is_zone_edge = (class_flags & 0x200u) != 0u;
    let zone_hatch = (cs.extra >> 2u) & 0x3u;
    let aa_pad = select(1.5, 0.5, u.aa_mode == 0u);
    var pad = r + aa_pad * u.px_mm;
    if (is_zone_edge && zone_hatch == 1u) {
        pad = max(pad, (EDGE_HATCH_BAND_PX + aa_pad) * u.px_mm);
    }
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
    o.pos = to_ndc(p);
    o.p = p; o.a = a; o.b = b; o.r = r; o.net = net; o.class_flags = class_flags;
    return o;
}

@fragment
fn fs_cap(i: CapOut) -> @location(0) vec4<f32> {
    let cls = min(i.class_flags & 0xffu, 15u);
    let cs = u.classes[cls];
    let outline_only = (i.class_flags & 0x100u) != 0u;
    if (cs.visible == 0u || cs.opacity <= 0.0) { discard; }
    if (outline_only && cs.outline == 0u) { discard; }

    let ab = i.b - i.a;
    let l2 = dot(ab, ab);
    var t = 0.0;
    if (l2 > 0.0) { t = clamp(dot(i.p - i.a, ab) / l2, 0.0, 1.0); }
    let dist_center = length(i.p - (i.a + ab * t));
    let px = max(u.px_mm, 1e-6);

    var cov = 1.0;
    if (cs.outline != 0u) {
        if (outline_only) {
            let line_cov = clamp(1.0 - dist_center / px, 0.0, 1.0);
            let is_zone_edge = (i.class_flags & 0x200u) != 0u;
            let zone_hatch = (cs.extra >> 2u) & 0x3u;
            if (is_zone_edge && zone_hatch == 1u && l2 > 0.0) {
                let len = sqrt(l2);
                let dir = ab / len;
                let rel = i.p - i.a;
                let inward = (dir.x * rel.y - dir.y * rel.x) / px;
                let proj = dot(rel, dir);
                if (inward > 0.0 && inward <= EDGE_HATCH_BAND_PX && proj >= 0.0 && proj <= len) {
                    cov = max(line_cov, hatch_coverage(i.pos.xy));
                } else {
                    cov = line_cov;
                }
            } else {
                cov = line_cov;
            }
        } else {
            let d = dist_center - i.r;
            cov = clamp(1.0 - abs(d) / px, 0.0, 1.0);
            // Track (0) and Via (1) show a 1px centre line in outline mode.
            if (cls == 0u || cls == 1u) {
                let center_cov = clamp(1.0 - dist_center / px, 0.0, 1.0);
                cov = max(cov, center_cov);
            }
        }
        if (cov <= 0.0) { discard; }
    } else {
        let d = dist_center - i.r;
        if (u.aa_mode == 0u) {
            if (d > 0.0) { discard; }
        } else if (u.aa_mode == 1u) {
            // Thin features are kept at least ~1px visible so the model never loses them.
            cov = clamp(0.5 - d / px, 0.0, 1.0);
            if (cov <= 0.0) { discard; }
        } else {
            let w = 0.75 * px;
            cov = 1.0 - smoothstep(-w, w, d);
            if (cov <= 0.0) { discard; }
        }
    }
    let ns = shade_net(i.net);
    if (ns.masked) { discard; }
    let c = ns.color;
    return vec4<f32>(c.rgb, c.a * cs.opacity * cov);
}

// ---------------- triangles ----------------
struct TriOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) net: u32,
    @location(1) @interpolate(flat) class_id: u32,
};

@vertex
fn vs_tri(@location(0) p: vec2<f32>, @location(1) net: u32, @location(2) class_id: u32) -> TriOut {
    var o: TriOut;
    o.pos = to_ndc(p);
    o.net = net;
    o.class_id = class_id;
    return o;
}

@fragment
fn fs_tri(i: TriOut) -> @location(0) vec4<f32> {
    let cls = min(i.class_id & 0xffu, 15u);
    let is_zone_outline_tri = (i.class_id & 0x100u) != 0u;
    let cs = u.classes[cls];
    if (cs.visible == 0u || cs.opacity <= 0.0) { discard; }
    var cov = 1.0;
    if (is_zone_outline_tri) {
        let zone_hatch = (cs.extra >> 2u) & 0x3u;
        if (cs.outline == 0u || zone_hatch != 2u) { discard; }
        cov = hatch_coverage(i.pos.xy);
        if (cov <= 0.0) { discard; }
    } else if (cs.outline != 0u) {
        discard;
    }
    let ns = shade_net(i.net);
    if (ns.masked) { discard; }
    let c = ns.color;
    return vec4<f32>(c.rgb, c.a * cs.opacity * cov);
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
