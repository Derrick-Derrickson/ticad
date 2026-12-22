// Fabrication layer rasterisation without anti-aliasing (ARCH_REND_006, ARCH_OUT_010).
//
// One invocation per pixel, one workgroup per 8 x 8 tile. The pixel centre is tested against the
// shapes whose pixel window meets the tile, in drawing order. A shape is a capsule (a track or a
// round flash), an axis-aligned rectangle, or a polygon; `d` is the signed distance from the
// centre to its outline, negative inside. A shape that covers the centre by more than the margin
// sets the pixel to its polarity (1 dark, 0 clear), one that misses it by more than the margin
// changes nothing, and one whose outline is within the margin makes the pixel UNDECIDED (2) until
// a later shape decides it. The margin exceeds every f32 error, so a 0 or 1 here is the answer of
// the exact integer test; the CPU resolves the UNDECIDED pixels with that test.

struct Shape {
    a: vec2<f32>,
    b: vec2<f32>,
    r: f32,
    kind: u32,
    first: u32,
    count: u32,
    dark: u32,
    pad: u32,
    win_lo: vec2<u32>,
    win_hi: vec2<u32>,
};

struct Params {
    w: u32,
    h: u32,
    pitch: u32,
    tiles_x: u32,
    margin: f32,
    list_at: u32,
    pad1: u32,
    pad2: u32,
};

@group(0) @binding(0) var<storage, read> shapes: array<Shape>;
@group(0) @binding(1) var<storage, read> verts: array<vec2<f32>>;
// The tile start offsets (tiles + 1 of them), then, from `list_at`, the shape lists they index.
@group(0) @binding(2) var<storage, read> tile_data: array<u32>;
@group(0) @binding(3) var<uniform> P: Params;
@group(0) @binding(4) var<storage, read_write> pixels: array<u32>;

fn seg_dist(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let l2 = dot(ab, ab);
    if (l2 == 0.0) { return length(p - a); }
    let t = clamp(dot(p - a, ab) / l2, 0.0, 1.0);
    return length(p - (a + ab * t));
}

fn poly_dist(p: vec2<f32>, first: u32, count: u32) -> f32 {
    var dmin = 3.0e38;
    var inside = false;
    var prev = verts[first + count - 1u];
    for (var i = 0u; i < count; i = i + 1u) {
        let cur = verts[first + i];
        dmin = min(dmin, seg_dist(p, prev, cur));
        if ((prev.y > p.y) != (cur.y > p.y)) {
            let xi = prev.x + (p.y - prev.y) * (cur.x - prev.x) / (cur.y - prev.y);
            if (p.x < xi) { inside = !inside; }
        }
        prev = cur;
    }
    if (inside) { return -dmin; }
    return dmin;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(workgroup_id) wg: vec3<u32>) {
    if (gid.x >= P.w || gid.y >= P.h) { return; }
    let tile = wg.y * P.tiles_x + wg.x;
    let half = P.pitch / 2u;
    let p = vec2<f32>(f32(gid.x * P.pitch + half), f32(gid.y * P.pitch + half));
    var state = 0u;
    for (var k = tile_data[tile]; k < tile_data[tile + 1u]; k = k + 1u) {
        let s = shapes[tile_data[P.list_at + k]];
        if (gid.x < s.win_lo.x || gid.y < s.win_lo.y || gid.x > s.win_hi.x || gid.y > s.win_hi.y) { continue; }
        var d = 0.0;
        if (s.kind == 0u) {
            d = seg_dist(p, s.a, s.b) - s.r;
        } else if (s.kind == 1u) {
            let q = max(s.a - p, p - s.b);
            d = max(q.x, q.y);
        } else {
            d = poly_dist(p, s.first, s.count);
        }
        if (d < -P.margin) {
            state = s.dark;
        } else if (d <= P.margin) {
            state = 2u;
        }
    }
    pixels[gid.y * P.w + gid.x] = state;
}
