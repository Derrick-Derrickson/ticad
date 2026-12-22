// Per-net bounding lengths of many candidate placements, in integers (T3.077, ARCH_REND_006,
// REQ_UI_296, REQ_UI_297). One invocation per (candidate, net): the half perimeter of the box of
// the net's pads, `(max x - min x) + (max y - min y)`, added into the candidate's 64-bit total
// kept as two u32 words. Everything is i32/u32 arithmetic on nanometre offsets from a common
// origin; there is no floating point, and integer addition commutes, so the total does not
// depend on the order the invocations run in.

struct Params {
    n_nets: u32,
    n_pads: u32,
    n_cand: u32,
    _pad: u32,
};

@group(0) @binding(0) var<storage, read> pads: array<vec2<i32>>;
@group(0) @binding(1) var<storage, read> net_start: array<u32>;
@group(0) @binding(2) var<storage, read> net_pad: array<u32>;
@group(0) @binding(3) var<storage, read_write> totals: array<atomic<u32>>;
@group(0) @binding(4) var<uniform> P: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let k = gid.y * 4194240u + gid.x;
    if (k >= P.n_cand * P.n_nets) { return; }
    let c = k / P.n_nets;
    let n = k % P.n_nets;
    let base = c * P.n_pads;
    var lo = vec2<i32>(2147483647, 2147483647);
    var hi = vec2<i32>(-2147483647, -2147483647);
    for (var m = net_start[n]; m < net_start[n + 1u]; m = m + 1u) {
        let p = pads[base + net_pad[m]];
        lo = min(lo, p);
        hi = max(hi, p);
    }
    let d = hi - lo;
    let len = u32(d.x) + u32(d.y);
    let old = atomicAdd(&totals[2u * c], len);
    if (old + len < old) {
        atomicAdd(&totals[2u * c + 1u], 1u);
    }
}
