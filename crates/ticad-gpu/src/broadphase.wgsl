// GPU clearance broad + approximate narrow phase over capsules.
// One invocation per capsule (in one dispatch, or in slices starting at `first`); candidate pairs (gap < max_clear + margin) are appended to `out`.

struct Cap {
    a: vec2<f32>,
    b: vec2<f32>,
    r: f32,
    net: u32,
    layers_lo: u32,
    layers_hi: u32,
    reach: f32,   // implicit clearance bound (mm)
    mask_a: u32,  // custom rules this item could be side A of
    mask_b: u32,  // ... side B of
    _pad: u32,
};

struct Params {
    origin: vec2<f32>,
    cell: f32,
    max_gap: f32,
    dims: vec2<u32>,
    count: u32,
    capacity: u32,
    margin: f32,
    first: u32,   // first capsule of the slice being dispatched
    _p1: vec2<u32>,
    rule_min: array<vec4<f32>, 8>,
};

struct OutBuf {
    count: atomic<u32>,
    _pad: u32,
    pairs: array<vec2<u32>>,
};

@group(0) @binding(0) var<storage, read> caps: array<Cap>;
@group(0) @binding(1) var<storage, read> cell_start: array<u32>;
@group(0) @binding(2) var<storage, read> cell_items: array<u32>;
@group(0) @binding(3) var<uniform> P: Params;
@group(0) @binding(4) var<storage, read_write> out: OutBuf;

fn pt_seg(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let l2 = dot(ab, ab);
    var t = 0.0;
    if (l2 > 0.0) { t = clamp(dot(p - a, ab) / l2, 0.0, 1.0); }
    return length(p - (a + ab * t));
}

fn orient(a: vec2<f32>, b: vec2<f32>, c: vec2<f32>) -> f32 {
    let u = b - a;
    let v = c - a;
    return u.x * v.y - u.y * v.x;
}

fn seg_seg(a: vec2<f32>, b: vec2<f32>, c: vec2<f32>, d: vec2<f32>) -> f32 {
    let d1 = orient(c, d, a);
    let d2 = orient(c, d, b);
    let d3 = orient(a, b, c);
    let d4 = orient(a, b, d);
    if (((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))) {
        return 0.0;
    }
    return min(min(pt_seg(a, c, d), pt_seg(b, c, d)), min(pt_seg(c, a, b), pt_seg(d, a, b)));
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = P.first + gid.x;
    if (i >= P.count) { return; }
    let ci = caps[i];
    let pad = ci.r + P.max_gap;
    let lo = min(ci.a, ci.b) - vec2<f32>(pad, pad) - P.origin;
    let hi = max(ci.a, ci.b) + vec2<f32>(pad, pad) - P.origin;
    let dmax = vec2<i32>(P.dims) - vec2<i32>(1, 1);
    let c0 = clamp(vec2<i32>(floor(lo / P.cell)), vec2<i32>(0, 0), dmax);
    let c1 = clamp(vec2<i32>(floor(hi / P.cell)), vec2<i32>(0, 0), dmax);
    for (var cy = c0.y; cy <= c1.y; cy++) {
        for (var cx = c0.x; cx <= c1.x; cx++) {
            let cell = u32(cy) * P.dims.x + u32(cx);
            let s = cell_start[cell];
            let e = cell_start[cell + 1u];
            for (var k = s; k < e; k++) {
                let j = cell_items[k];
                if (j <= i) { continue; }
                let cj = caps[j];
                if (ci.net == cj.net && ci.net != 0u) { continue; }
                if ((ci.layers_lo & cj.layers_lo) == 0u && (ci.layers_hi & cj.layers_hi) == 0u) { continue; }
                let g = seg_seg(ci.a, ci.b, cj.a, cj.b) - ci.r - cj.r;
                // Per-pair threshold: implicit bounds, plus every custom rule this pair could
                // trigger (one item as side A, the other as side B).
                var thr = max(ci.reach, cj.reach);
                var m = (ci.mask_a & cj.mask_b) | (cj.mask_a & ci.mask_b);
                loop {
                    if (m == 0u) { break; }
                    let k = firstTrailingBit(m);
                    thr = max(thr, P.rule_min[k / 4u][k % 4u]);
                    m = m & (m - 1u);
                }
                if (g < thr + P.margin) {
                    let slot = atomicAdd(&out.count, 1u);
                    if (slot < P.capacity) { out.pairs[slot] = vec2<u32>(i, j); }
                }
            }
        }
    }
}
