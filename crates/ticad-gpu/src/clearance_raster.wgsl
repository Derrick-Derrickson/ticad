// Clearance map cells and the integer heuristic field for the autorouter (ARCH_REND_006,
// ARCH_ROUTE_003).
//
// `raster`: one invocation per grid cell, one workgroup per 8 x 8 tile. The cell centre is
// tested against the capsules whose cell window meets the tile (a list built on the host). A cell
// is BLOCKED (1) when some capsule is nearer than its reach by more than the margin, UNDECIDED
// (2) when the nearest is within the margin of its reach, FREE (0) otherwise. The margin is
// larger than any f32 error of the distance, so a FREE or BLOCKED answer is the answer the exact
// f64 test gives; UNDECIDED cells are resolved by the CPU.
//
// `field`: the octile heuristic of the search as integers: for each cell the larger and the
// smaller of |dx| and |dy| to the target cell. Integer arithmetic only; the CPU forms the cost
// from the two integers exactly as it always did.

struct Cap {
    a: vec2<f32>,
    b: vec2<f32>,
    reach: f32,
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
    tx: u32,
    ty: u32,
    pad: u32,
};

@group(0) @binding(0) var<storage, read> caps: array<Cap>;
@group(0) @binding(1) var<storage, read> tile_starts: array<u32>;
@group(0) @binding(2) var<storage, read> tile_caps: array<u32>;
@group(0) @binding(3) var<uniform> P: Params;
@group(0) @binding(4) var<storage, read_write> cells: array<u32>;
@group(0) @binding(5) var<storage, read_write> field: array<vec2<u32>>;

fn seg_dist(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let l2 = dot(ab, ab);
    if (l2 == 0.0) { return length(p - a); }
    let t = clamp(dot(p - a, ab) / l2, 0.0, 1.0);
    return length(p - (a + ab * t));
}

@compute @workgroup_size(8, 8)
fn raster(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(workgroup_id) wg: vec3<u32>) {
    if (gid.x >= P.w || gid.y >= P.h) { return; }
    let tile = wg.y * P.tiles_x + wg.x;
    let p = vec2<f32>(f32(gid.x * P.pitch), f32(gid.y * P.pitch));
    var state = 0u;
    for (var k = tile_starts[tile]; k < tile_starts[tile + 1u]; k = k + 1u) {
        let c = caps[tile_caps[k]];
        if (gid.x < c.win_lo.x || gid.y < c.win_lo.y || gid.x > c.win_hi.x || gid.y > c.win_hi.y) { continue; }
        let d = seg_dist(p, c.a, c.b) - c.reach;
        if (d < -P.margin) {
            state = 1u;
            break;
        }
        if (d <= P.margin) { state = 2u; }
    }
    cells[gid.y * P.w + gid.x] = state;
}

@compute @workgroup_size(8, 8)
fn field_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= P.w || gid.y >= P.h) { return; }
    var dx = gid.x - P.tx;
    if (gid.x < P.tx) { dx = P.tx - gid.x; }
    var dy = gid.y - P.ty;
    if (gid.y < P.ty) { dy = P.ty - gid.y; }
    field[gid.y * P.w + gid.x] = vec2<u32>(max(dx, dy), min(dx, dy));
}
