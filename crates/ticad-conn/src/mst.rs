//! Minimum spanning tree over the clusters of one net (Prim, nearest anchors), in cluster order.
//!
//! Equally long edges are ordered by where their ends are ([`edge_order`], on the ranks of
//! [`crate::tie`]), never by the order of the items: a live board and the same board saved and
//! reopened list their items differently and must join the same anchors. That order is total, so
//! there is one minimum spanning tree; the cluster order only decides which end of an edge is `a`.
//! The lines come out shortest first.
//!
//! The textbook Prim is O(k^2) in the cluster count k, and a ground or power net can hold tens of
//! thousands of clusters (T1.153: that one task was most of the connectivity time and could not
//! be spread over the pool). [`mst_edges`] makes the same choices as the textbook loop, ties
//! included, on a sparse graph that holds every edge that is in some minimum spanning tree:
//!
//! * If a point `w` of another cluster lies in the same 45 degree sector of `p` as `q` and is
//!   nearer to `p`, then it is also nearer to `q` than `p` is (the angle at `p` is under 60
//!   degrees), so the edge `p`-`q` is the longest of a cycle and is in no minimum spanning tree.
//!   So only the nearest points of other clusters in each of the eight sectors of a point, ties
//!   included, can give such an edge (a point at the same place is no shadow: its edge is as long). They are found with a k-d tree, in parallel over the points.
//! * Every edge that Prim takes, or that decides which tree member a candidate hangs from, is a
//!   minimum edge across the cut at that step, so it is in some minimum spanning tree and is in the
//!   sparse graph; a heap over the sparse graph therefore makes the textbook choices.

use crate::tie::Anchor;
use crate::RatsnestEdge;
use rayon::prelude::*;
use ticad_geom::par::{one_task, par_items, Cancelled, NoCtx, TaskCtx};
use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;
use ticad_model::{NetId, Point};

type Cluster = Vec<Anchor>;

/// Below this many clusters the plain loop is used (no tree to build).
const TREE_MIN: usize = 256;
const LEAF: usize = 8;

/// An edge between two anchors: its length and ends.
type Link = (f64, Anchor, Anchor);

/// The order of edges: by length, then by the ends (the direction of an edge does not count).
fn edge_order(x: &Link, y: &Link) -> Ordering {
    let ends = |e: &Link| (e.1.rank.min(e.2.rank), e.1.rank.max(e.2.rank));
    x.0.total_cmp(&y.0).then_with(|| ends(x).cmp(&ends(y)))
}

/// The ratsnest lines of the edges of one net, in [`edge_order`], shortest first.
fn lines(net: NetId, mut links: Vec<Link>, parallel: bool) -> Vec<RatsnestEdge> {
    if parallel && links.len() >= crate::PAR_NET_MIN {
        links.par_sort_unstable_by(edge_order);
    } else {
        links.sort_unstable_by(edge_order);
    }
    links.into_iter().map(|(length, p, q)| RatsnestEdge { net, a: p.at, b: q.at, a_item: p.item, b_item: q.item, length }).collect()
}

/// Closest anchor pair of two clusters: the first pair by [`edge_order`].
fn closest(x: &Cluster, y: &Cluster) -> Link {
    let mut best = (f64::INFINITY, x[0], y[0]);
    for &p in x {
        for &q in y {
            let d = p.at.dist(q.at);
            if d < best.0 || (d == best.0 && edge_order(&(d, p, q), &best).is_lt()) {
                best = (d, p, q);
            }
        }
    }
    best
}

fn edge(cl: &[&Cluster], from: usize, to: usize, known_dist: Option<f64>) -> Link {
    if let Some(d) = known_dist
        && cl[from].len() == 1
        && cl[to].len() == 1
    {
        return (d, cl[from][0], cl[to][0]);
    }
    closest(cl[from], cl[to])
}

/// The textbook loop: the nearest candidate outside the tree (by [`edge_order`]), then the update
/// of every candidate's nearest tree member. The edges are in the order they are taken.
fn prim_naive(cl: &[&Cluster]) -> Vec<Link> {
    let k = cl.len();
    let mut out = Vec::new();
    if k < 2 {
        return out;
    }
    let mut in_tree = vec![false; k];
    let mut best: Vec<(Link, usize)> = (0..k).map(|j| (closest(cl[0], cl[j]), 0)).collect();
    in_tree[0] = true;
    for _ in 1..k {
        let Some(j) = (0..k).filter(|&j| !in_tree[j]).min_by(|&x, &y| edge_order(&best[x].0, &best[y].0)) else { break };
        in_tree[j] = true;
        out.push(edge(cl, best[j].1, j, None));
        for m in 0..k {
            if !in_tree[m] {
                let link = closest(cl[j], cl[m]);
                if edge_order(&link, &best[m].0).is_lt() {
                    best[m] = (link, j);
                }
            }
        }
    }
    out
}

/// The lines of [`prim_naive`].
pub(crate) fn mst_naive(net: NetId, cl: &[&Cluster]) -> Vec<RatsnestEdge> {
    lines(net, prim_naive(cl), false)
}

struct Node {
    /// Bounding box of the anchors below: min x, max x, min y, max y.
    bb: [i64; 4],
    lo: u32,
    hi: u32,
    /// Children (0 for a leaf; the root is node 0 and never a child).
    left: u32,
    right: u32,
}

struct Tree {
    /// Anchors as (x, y, cluster), in tree order.
    pts: Vec<(i64, i64, u32)>,
    nodes: Vec<Node>,
}

impl Tree {
    fn build(pts: Vec<(i64, i64, u32)>) -> Tree {
        let mut t = Tree { pts, nodes: Vec::new() };
        let n = t.pts.len();
        t.make(0, n);
        t
    }
    fn make(&mut self, lo: usize, hi: usize) -> u32 {
        let at = self.nodes.len() as u32;
        let mut bb = [i64::MAX, i64::MIN, i64::MAX, i64::MIN];
        for &(x, y, _) in &self.pts[lo..hi] {
            bb = [bb[0].min(x), bb[1].max(x), bb[2].min(y), bb[3].max(y)];
        }
        self.nodes.push(Node { bb, lo: lo as u32, hi: hi as u32, left: 0, right: 0 });
        if hi - lo > LEAF {
            let mid = (lo + hi) / 2;
            if bb[1] - bb[0] >= bb[3] - bb[2] {
                self.pts[lo..hi].select_nth_unstable_by_key(mid - lo, |p| (p.0, p.1, p.2));
            } else {
                self.pts[lo..hi].select_nth_unstable_by_key(mid - lo, |p| (p.1, p.0, p.2));
            }
            let l = self.make(lo, mid);
            let r = self.make(mid, hi);
            self.nodes[at as usize].left = l;
            self.nodes[at as usize].right = r;
        }
        at
    }
}

/// The distance from `q` to the nearest point of a bounding box, computed as [`Point::dist`] does
/// so that it never exceeds the distance to a point inside the box.
fn box_dist(bb: &[i64; 4], q: (i64, i64)) -> f64 {
    let dx = (bb[0] - q.0).max(0).max(q.0 - bb[1]);
    let dy = (bb[2] - q.1).max(0).max(q.1 - bb[3]);
    ((dx as f64).powi(2) + (dy as f64).powi(2)).sqrt()
}

/// Whether the offset `(dx, dy)` lies in the closed sector `o` (0 to 7, counter-clockwise from the
/// positive x axis; a point on a border is in both sectors).
fn in_sector(o: usize, dx: i64, dy: i64) -> bool {
    let (ax, ay) = (dx.abs(), dy.abs());
    match o {
        0 => dx >= 0 && dy >= 0 && ax >= ay,
        1 => dx >= 0 && dy >= 0 && ay >= ax,
        2 => dx <= 0 && dy >= 0 && ay >= ax,
        3 => dx <= 0 && dy >= 0 && ax >= ay,
        4 => dx <= 0 && dy <= 0 && ax >= ay,
        5 => dx <= 0 && dy <= 0 && ay >= ax,
        6 => dx >= 0 && dy <= 0 && ay >= ax,
        _ => dx >= 0 && dy <= 0 && ax >= ay,
    }
}

/// Whether a box (relative to the query point) may hold a point of sector `o`; it may say yes for
/// a box that does not (the search is then only slower, never wrong).
fn box_in_sector(o: usize, x: (i64, i64), y: (i64, i64)) -> bool {
    let min_abs = |(a, b): (i64, i64)| if a <= 0 && b >= 0 { 0 } else { a.abs().min(b.abs()) };
    let max_abs = |(a, b): (i64, i64)| a.abs().max(b.abs());
    let (sx, sy) = match o {
        0 | 1 => (x.1 >= 0, y.1 >= 0),
        2 | 3 => (x.0 <= 0, y.1 >= 0),
        4 | 5 => (x.0 <= 0, y.0 <= 0),
        _ => (x.1 >= 0, y.0 <= 0),
    };
    let x_longer = matches!(o, 0 | 3 | 4 | 7);
    sx && sy && if x_longer { max_abs(x) >= min_abs(y) } else { max_abs(y) >= min_abs(x) }
}

/// The nearest points of other clusters in each sector of one anchor (all that tie).
struct Near {
    d: [f64; 8],
    found: Vec<(u8, u32)>,
}

fn nearest(t: &Tree, n: usize, u: (i64, i64), own: u32, near: &mut Near) {
    let node = &t.nodes[n];
    let bd = box_dist(&node.bb, u);
    let (x, y) = ((node.bb[0] - u.0, node.bb[1] - u.0), (node.bb[2] - u.1, node.bb[3] - u.1));
    if !(0..8).any(|o| bd <= near.d[o] && box_in_sector(o, x, y)) {
        return;
    }
    if node.left == 0 {
        for &(px, py, m) in &t.pts[node.lo as usize..node.hi as usize] {
            if m == own {
                continue;
            }
            let d = Point::new(u.0, u.1).dist(Point::new(px, py));
            if px == u.0 && py == u.1 {
                // A point of another cluster at the same place is a neighbour (a zero-length edge)
                // and does not shadow the others: the cycle argument needs a strictly nearer point.
                near.found.push((8, m));
                continue;
            }
            for o in 0..8 {
                if d <= near.d[o] && in_sector(o, px - u.0, py - u.1) {
                    if d < near.d[o] {
                        near.d[o] = d;
                        near.found.retain(|f| f.0 as usize != o);
                    }
                    near.found.push((o as u8, m));
                }
            }
        }
    } else {
        // The child whose box is nearer first, so that the bound tightens early.
        let (l, r) = (node.left as usize, node.right as usize);
        let (dl, dr) = (box_dist(&t.nodes[l].bb, u), box_dist(&t.nodes[r].bb, u));
        let (a, b) = if dl <= dr { (l, r) } else { (r, l) };
        nearest(t, a, u, own, near);
        nearest(t, b, u, own, near);
    }
}

/// Minimum spanning tree over the clusters of one net (Prim, nearest anchors), shortest line
/// first. The lines are those of [`mst_naive`].
pub(crate) fn mst_edges(net: NetId, cl: &[&Cluster]) -> Vec<RatsnestEdge> {
    mst_edges_in(net, cl, &NoCtx).expect("no cancellation")
}

pub(crate) fn mst_edges_in(net: NetId, cl: &[&Cluster], ctx: &dyn TaskCtx) -> Result<Vec<RatsnestEdge>, Cancelled> {
    let k = cl.len();
    if k < TREE_MIN {
        return Ok(mst_naive(net, cl));
    }
    let tree = one_task(ctx, || {
        let pts: Vec<(i64, i64, u32)> = cl.iter().enumerate().flat_map(|(m, c)| c.iter().map(move |a| (a.at.x, a.at.y, m as u32))).collect();
        Tree::build(pts)
    })?;
    // The sparse graph: every cluster pair that is the nearest, in some sector, for one of the
    // anchors of one of them.
    let mut pairs: Vec<(u32, u32)> = if ctx.scheduled() {
        let ranges: Vec<std::ops::Range<usize>> = (0..tree.pts.len()).step_by(1000).map(|s| s..(s + 1000).min(tree.pts.len())).collect();
        let parts = par_items(&ranges, ctx, |_, r, _| {
            let mut out = Vec::with_capacity(r.len() * 8);
            let mut near = Near { d: [f64::INFINITY; 8], found: Vec::new() };
            for &(x, y, own) in &tree.pts[r.clone()] {
                near.d = [f64::INFINITY; 8];
                near.found.clear();
                nearest(&tree, 0, (x, y), own, &mut near);
                for &(_, m) in &near.found {
                    out.push((own.min(m), own.max(m)));
                }
            }
            out
        })?;
        let total: usize = parts.iter().map(|p| p.len()).sum();
        let mut out = Vec::with_capacity(total);
        for p in parts {
            out.extend(p);
        }
        out
    } else {
        let parts: Vec<Vec<(u32, u32)>> = tree
            .pts
            .par_chunks(256)
            .map(|chunk| {
                let mut out = Vec::with_capacity(chunk.len() * 8);
                let mut near = Near { d: [f64::INFINITY; 8], found: Vec::new() };
                for &(x, y, own) in chunk {
                    near.d = [f64::INFINITY; 8];
                    near.found.clear();
                    nearest(&tree, 0, (x, y), own, &mut near);
                    for &(_, m) in &near.found {
                        out.push((own.min(m), own.max(m)));
                    }
                }
                out
            })
            .collect();
        let total: usize = parts.iter().map(|p| p.len()).sum();
        let mut out = Vec::with_capacity(total);
        for p in parts {
            out.extend(p);
        }
        out
    };
    let pairs = one_task(ctx, move || {
        if ctx.scheduled() {
            pairs.sort_unstable();
        } else {
            pairs.par_sort_unstable();
        }
        pairs.dedup();
        pairs
    })?;
    let links: Vec<Link> = if ctx.scheduled() {
        let ranges: Vec<std::ops::Range<usize>> = (0..pairs.len()).step_by(2000).map(|s| s..(s + 2000).min(pairs.len())).collect();
        let parts = par_items(&ranges, ctx, |_, r, _| {
            pairs[r.clone()].iter().map(|&(x, y)| closest(cl[x as usize], cl[y as usize])).collect::<Vec<_>>()
        })?;
        parts.into_iter().flatten().collect()
    } else {
        pairs.par_iter().with_min_len(1024).map(|&(x, y)| closest(cl[x as usize], cl[y as usize])).collect()
    };
    one_task(ctx, move || {
        // The pairs from the first edge to the last by `edge_order`: the place of a pair in this
        // list is its rank, and Prim compares ranks.
        let mut by_rank: Vec<u32> = (0..pairs.len() as u32).collect();
        let order = |&x: &u32, &y: &u32| edge_order(&links[x as usize], &links[y as usize]).then(x.cmp(&y));
        if ctx.scheduled() {
            by_rank.sort_unstable_by(order);
        } else {
            by_rank.par_sort_unstable_by(order);
        }
        let mut deg = vec![0u32; k];
        for &(x, y) in &pairs {
            deg[x as usize] += 1;
            deg[y as usize] += 1;
        }
        let mut head = vec![0u32; k + 1];
        for i in 0..k {
            head[i + 1] = head[i] + deg[i];
        }
        let mut cur = head[..k].to_vec();
        let mut adj = vec![(0u32, 0u32); head[k] as usize];
        for (rank, &i) in by_rank.iter().enumerate() {
            let (x, y) = pairs[i as usize];
            let px = cur[x as usize] as usize;
            cur[x as usize] += 1;
            adj[px] = (y, rank as u32);
            let py = cur[y as usize] as usize;
            cur[y as usize] += 1;
            adj[py] = (x, rank as u32);
        }
        // Prim on the sparse graph: the heap holds (rank, candidate, tree member); an entry is
        // current when it is the candidate's best.
        let mut in_tree = vec![false; k];
        let mut best: Vec<(u32, usize)> = vec![(u32::MAX, 0); k];
        let mut heap: BinaryHeap<Reverse<(u32, u32, u32)>> = BinaryHeap::new();
        let mut out = Vec::with_capacity(k - 1);
        let mut j = 0usize;
        loop {
            in_tree[j] = true;
            for &(m, rank) in &adj[head[j] as usize..head[j + 1] as usize] {
                let m = m as usize;
                if !in_tree[m] && rank < best[m].0 {
                    best[m] = (rank, j);
                    heap.push(Reverse((rank, m as u32, j as u32)));
                }
            }
            let next = loop {
                match heap.pop() {
                    None => break None,
                    Some(Reverse((rank, m, from))) => {
                        let m = m as usize;
                        if !in_tree[m] && best[m] == (rank, from as usize) {
                            break Some(m);
                        }
                    }
                }
            };
            let Some(m) = next else { break };
            j = m;
            out.push(edge(cl, best[j].1, j, Some(links[by_rank[best[j].0 as usize] as usize].0)));
        }
        if out.len() + 1 != k {
            // Not reached for finite distances; the plain loop is the answer if it ever is.
            return mst_naive(net, cl);
        }
        lines(net, out, !ctx.scheduled())
    })
}
