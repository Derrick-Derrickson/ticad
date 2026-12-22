// Axis-aligned box overlap candidates for the zone fill stages (ARCH_REND_006, ARCH_ZONE_001).
// One invocation per item; every query box it overlaps (on a shared layer) is appended to `out`
// as (query, item). The item boxes are widened on the host by a margin larger than any f32
// rounding error, so the result can only contain extra pairs, never miss one. The CPU confirms
// every pair with exact integer or f64 geometry and sorts the pairs; no order of this output is
// ever used.

struct Box {
    lo: vec2<f32>,
    hi: vec2<f32>,
    layers: vec4<u32>,
};

struct Params {
    n_items: u32,
    n_queries: u32,
    capacity: u32,
    _pad: u32,
};

struct OutBuf {
    count: atomic<u32>,
    _pad: u32,
    pairs: array<vec2<u32>>,
};

@group(0) @binding(0) var<storage, read> items: array<Box>;
@group(0) @binding(1) var<storage, read> queries: array<Box>;
@group(0) @binding(2) var<uniform> P: Params;
@group(0) @binding(3) var<storage, read_write> out: OutBuf;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= P.n_items) { return; }
    let a = items[i];
    for (var q = 0u; q < P.n_queries; q = q + 1u) {
        let b = queries[q];
        if (all((a.layers & b.layers) == vec4<u32>(0u))) { continue; }
        if (a.lo.x <= b.hi.x && a.hi.x >= b.lo.x && a.lo.y <= b.hi.y && a.hi.y >= b.lo.y) {
            let k = atomicAdd(&out.count, 1u);
            if (k < P.capacity) {
                out.pairs[k] = vec2<u32>(q, i);
            }
        }
    }
}
