// Courtyard box overlap pairs of many candidate placements, in integers (T3.077,
// ARCH_REND_006, REQ_UI_296, REQ_UI_297). One invocation per (candidate, footprint): when the
// footprint is one the candidate moved, every other footprint on the same side whose courtyard
// box meets its box (touching counts, as `Rect::intersects`) is appended to `out` as
// (candidate, lower footprint, higher footprint). A pair of two moved footprints is emitted by the
// lower one only, so no pair appears twice. The boxes are exact i32 nanometre offsets, so the
// pairs are the exact box-overlap pairs; the CPU confirms each with the courtyard outlines. The
// order of `out` is never used: the host sorts it.

struct FpBox {
    lo: vec2<i32>,
    hi: vec2<i32>,
    side: u32,
    flags: u32,
    _p0: u32,
    _p1: u32,
};

struct Params {
    n_fp: u32,
    n_cand: u32,
    capacity: u32,
    _pad: u32,
};

struct OutBuf {
    count: atomic<u32>,
    _pad: u32,
    triples: array<u32>,
};

@group(0) @binding(0) var<storage, read> boxes: array<FpBox>;
@group(0) @binding(1) var<storage, read_write> out: OutBuf;
@group(0) @binding(2) var<uniform> P: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let k = gid.y * 4194240u + gid.x;
    if (k >= P.n_cand * P.n_fp) { return; }
    let c = k / P.n_fp;
    let i = k % P.n_fp;
    let base = c * P.n_fp;
    let a = boxes[base + i];
    // flags: bit 0 = has a courtyard box, bit 1 = moved by this candidate.
    if ((a.flags & 3u) != 3u) { return; }
    for (var j = 0u; j < P.n_fp; j = j + 1u) {
        if (j == i) { continue; }
        let b = boxes[base + j];
        if ((b.flags & 1u) == 0u || b.side != a.side) { continue; }
        if ((b.flags & 2u) != 0u && j < i) { continue; }
        if (a.lo.x <= b.hi.x && b.lo.x <= a.hi.x && a.lo.y <= b.hi.y && b.lo.y <= a.hi.y) {
            let n = atomicAdd(&out.count, 1u);
            if (n < P.capacity) {
                out.triples[3u * n] = c;
                out.triples[3u * n + 1u] = min(i, j);
                out.triples[3u * n + 2u] = max(i, j);
            }
        }
    }
}
