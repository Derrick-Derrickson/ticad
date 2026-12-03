//! Progressive connected-copper selection (`select.connected`) for REQ_UI_116
//! (ARCH_UI_008, ARCH_CONN_001).
//!
//! Repeated invocations widen the selection from segment, to track (up to the
//! next junction or pad), to the full connection between pads, to the whole net.
//! The widening level is remembered only while the selection remains the one
//! produced by `select.connected` on the same board snapshot.

use crate::registry::{CommandSpec, Registry};
use crate::selection::SelectionHandle;
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use ticad_conn::Connectivity;
use ticad_engine::{Engine, Reply};
use ticad_geom::prim::{Prim, P};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::board::{Board, TrackGeom};
use ticad_model::units::{Point, Rect};
use ticad_model::NetId;

/// Widening level for `select.connected`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConnectedLevel {
    Segment = 0,
    Track = 1,
    Connection = 2,
    Net = 3,
}

impl ConnectedLevel {
    fn next(self) -> Self {
        match self {
            Self::Segment => Self::Track,
            Self::Track => Self::Connection,
            Self::Connection | Self::Net => Self::Net,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Segment => "segment",
            Self::Track => "track",
            Self::Connection => "connection",
            Self::Net => "net",
        }
    }
}

#[derive(Clone, Debug, Default)]
struct SelectConnectedState {
    last_sel_rev: Option<u64>,
    board_rev: u64,
    level: Option<ConnectedLevel>,
    seeds: Vec<String>,
}

/// Shared, thread-safe state tracking the current `select.connected` widening level.
#[derive(Clone, Debug, Default)]
pub struct SelectConnectedHandle(Arc<Mutex<SelectConnectedState>>);

impl SelectConnectedHandle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reset remembered widening state (e.g. when opening or creating a board).
    pub fn clear(&self) {
        *self.0.lock().unwrap() = SelectConnectedState::default();
    }

    fn plan(&self, current_items: &[String], sel_rev: u64, board_rev: u64) -> (ConnectedLevel, Vec<String>) {
        let state = self.0.lock().unwrap();
        if state.last_sel_rev == Some(sel_rev)
            && state.board_rev == board_rev
            && !state.seeds.is_empty()
            && let Some(prev) = state.level
        {
            return (prev.next(), state.seeds.clone());
        }
        (ConnectedLevel::Segment, current_items.to_vec())
    }

    fn commit(&self, sel_rev: u64, board_rev: u64, level: ConnectedLevel, seeds: Vec<String>) {
        let mut state = self.0.lock().unwrap();
        state.last_sel_rev = Some(sel_rev);
        state.board_rev = board_rev;
        state.level = Some(level);
        state.seeds = seeds;
    }
}

fn dedup_preserve_order(items: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::with_capacity(items.len());
    items
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect()
}

fn track_endpoints(geom: &TrackGeom) -> (Point, Point) {
    match geom {
        TrackGeom::Segment { a, b } => (*a, *b),
        TrackGeom::Arc { start, end, .. } => (*start, *end),
    }
}

fn near_point(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= 1 && (a.y - b.y).abs() <= 1
}

fn item_ref_uuid(board: &Board, item: ItemRef) -> Option<String> {
    match item {
        ItemRef::Track(i) => board.tracks.nth(i as usize).map(|t| t.uuid.clone()),
        ItemRef::Via(i) => board.vias.nth(i as usize).map(|v| v.uuid.clone()),
        ItemRef::Pad { fp, pad } => board
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.pads.get(pad as usize))
            .map(|p| p.uuid.clone()),
        ItemRef::ZoneFill { zone, .. } => board.zones.nth(zone as usize).map(|z| z.uuid.clone()),
        _ => None,
    }
}

fn resolve_seed_copper(board: &Board, copper: &CopperIndex, seeds: &[String]) -> Vec<usize> {
    let want: HashSet<&str> = seeds.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for (idx, ci) in copper.items.iter().enumerate() {
        if let Some(uuid) = item_ref_uuid(board, ci.item)
            && want.contains(uuid.as_str())
        {
            out.push(idx);
        }
    }
    out
}

fn collect_track_chain(board: &Board, copper: &CopperIndex, start_idx: usize) -> Vec<String> {
    let start = &board.tracks[start_idx];
    let net = start.net;
    let layer = start.layer;
    let mut visited = HashSet::from([start_idx]);
    let mut order = vec![start_idx];
    let mut queue = VecDeque::from([start_idx]);
    let mut cand = Vec::new();

    while let Some(cur) = queue.pop_front() {
        let (a, b) = track_endpoints(&board.tracks[cur].geom);
        for pt in [a, b] {
            let p = P::new(pt.x as f64, pt.y as f64);
            if !net.is_none() && copper.net_fills_containing(layer, net, p).next().is_some() {
                continue;
            }
            let r = Rect::from_points(pt, pt).inflate(1);
            cand.clear();
            copper.query_nonfill(layer, &r, &mut cand);
            cand.sort_unstable();
            cand.dedup_by_key(|e| e.0);

            let probe = [Prim::Cap { a: p, b: p, r: 0.0 }];
            let mut blocked = false;
            let mut continuing = Vec::new();

            for &(j, _) in &cand {
                let jt = &copper.items[j as usize];
                let same_net = if net.is_none() {
                    jt.net.is_none()
                } else {
                    jt.has_net(net)
                };
                if jt.hole_only || !same_net {
                    continue;
                }
                if copper.gap_prims_item(&probe, layer, j, 1.0) > 0.5 {
                    continue;
                }
                match jt.item {
                    ItemRef::Pad { .. } | ItemRef::Via(_) | ItemRef::ZoneFill { .. } => {
                        blocked = true;
                        break;
                    }
                    ItemRef::Track(other) if other as usize != cur => {
                        let (oa, ob) = track_endpoints(&board.tracks[other as usize].geom);
                        if near_point(oa, pt) || near_point(ob, pt) {
                            continuing.push(other as usize);
                        } else {
                            blocked = true;
                            break;
                        }
                    }
                    _ => {}
                }
            }

            if !blocked && continuing.len() == 1 {
                let next = continuing[0];
                if visited.insert(next) {
                    order.push(next);
                    queue.push_back(next);
                }
            }
        }
    }

    order
        .into_iter()
        .map(|i| board.tracks[i].uuid.clone())
        .collect()
}

fn collect_net_copper(board: &Board, net: NetId) -> Vec<String> {
    let mut out = Vec::new();
    for t in board.tracks.iter() {
        if t.net == net {
            out.push(t.uuid.clone());
        }
    }
    for v in board.vias.iter() {
        if v.net == net {
            out.push(v.uuid.clone());
        }
    }
    for fp in board.footprints.iter() {
        for p in &fp.pads {
            if p.net == net {
                out.push(p.uuid.clone());
            }
        }
    }
    for z in board.zones.iter() {
        if z.net == net {
            out.push(z.uuid.clone());
        }
    }
    out
}

/// Collect connected copper UUIDs for `seed_cu` at the requested `level`.
pub fn collect_connected(
    board: &Board,
    copper: &CopperIndex,
    conn: &Connectivity,
    seed_cu: &[usize],
    level: ConnectedLevel,
) -> Vec<String> {
    let mut out = Vec::new();
    match level {
        ConnectedLevel::Segment => {
            for &cu in seed_cu {
                if let Some(u) = item_ref_uuid(board, copper.items[cu].item) {
                    out.push(u);
                }
            }
        }
        ConnectedLevel::Track => {
            for &cu in seed_cu {
                match copper.items[cu].item {
                    ItemRef::Track(t_idx) => {
                        out.extend(collect_track_chain(board, copper, t_idx as usize));
                    }
                    other => {
                        if let Some(u) = item_ref_uuid(board, other) {
                            out.push(u);
                        }
                    }
                }
            }
        }
        ConnectedLevel::Connection => {
            let mut clusters = HashSet::new();
            for &cu in seed_cu {
                clusters.insert(conn.cluster[cu]);
                if !matches!(copper.items[cu].item, ItemRef::Track(_) | ItemRef::Via(_))
                    && let Some(u) = item_ref_uuid(board, copper.items[cu].item)
                {
                    out.push(u);
                }
            }
            for (j, ci) in copper.items.iter().enumerate() {
                if clusters.contains(&conn.cluster[j])
                    && matches!(ci.item, ItemRef::Track(_) | ItemRef::Via(_))
                    && let Some(u) = item_ref_uuid(board, ci.item)
                {
                    out.push(u);
                }
            }
        }
        ConnectedLevel::Net => {
            let mut nets = HashSet::new();
            let mut fallback_clusters = HashSet::new();
            for &cu in seed_cu {
                let net = copper.items[cu].net;
                if net.is_none() {
                    fallback_clusters.insert(conn.cluster[cu]);
                } else if nets.insert(net) {
                    out.extend(collect_net_copper(board, net));
                }
            }
            if !fallback_clusters.is_empty() {
                for (j, ci) in copper.items.iter().enumerate() {
                    if fallback_clusters.contains(&conn.cluster[j])
                        && let Some(u) = item_ref_uuid(board, ci.item)
                    {
                        out.push(u);
                    }
                }
            }
        }
    }
    dedup_preserve_order(out)
}

fn run_select_connected(
    e: &mut Engine,
    selection: &SelectionHandle,
    state: &SelectConnectedHandle,
    filter: &crate::select_filter::SelectFilterHandle,
) -> Reply {
    let (current_items, sel_rev) = selection.with(|s| (s.items().to_vec(), s.revision()));
    if current_items.is_empty() {
        return Reply::error("select.connected: nothing selected");
    }
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(format!("select.connected: {}", err.0)),
    };
    let conn = match e.connectivity() {
        Ok(c) => c,
        Err(err) => return Reply::error(format!("select.connected: {}", err.0)),
    };
    let idx = match e.item_index() {
        Ok(i) => i,
        Err(err) => return Reply::error(format!("select.connected: {}", err.0)),
    };
    let board_rev = snap.rev;
    let (level, seeds) = state.plan(&current_items, sel_rev, board_rev);
    let seed_cu = resolve_seed_copper(&snap.board, idx.copper(), &seeds);
    if seed_cu.is_empty() {
        return Reply::error("select.connected: selection contains no copper item");
    }
    let items = crate::select_filter::filter_uuids(
        &snap.board,
        &filter.get(),
        collect_connected(&snap.board, idx.copper(), &conn, &seed_cu, level),
    );
    let count = items.len();
    let new_rev = selection.with(|s| {
        s.replace(items);
        s.revision()
    });
    state.commit(new_rev, board_rev, level, seeds);
    Reply::text(format!(
        "selected {count} item(s) ({})",
        level.label()
    ))
}

/// Register `select.connected`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let selection = r.selection();
    let state = r.select_connected();
    let filter = r.select_filter();
    let mut spec = CommandSpec::new("select.connected", "Select connected copper");
    spec.description =
        "Select connected copper and widen on repeat from segment to track, connection, and net."
            .into();
    spec.keywords = vec![
        "select".into(),
        "selection".into(),
        "connected".into(),
        "track".into(),
        "net".into(),
        "widen".into(),
    ];
    spec.menu = Some("Edit/Select".into());
    spec.example = Some("select.connected".into());
    spec.read_only = true;
    r.register(
        spec,
        Box::new(move |e: &mut Engine, _| run_select_connected(e, &selection, &state, &filter)),
    )
}
