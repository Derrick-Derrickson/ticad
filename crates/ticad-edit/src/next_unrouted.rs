//! Navigation through unrouted ratsnest connections: `inspect.next_unrouted` and
//! `inspect.prev_unrouted` (T2.153, REQ_UI_105, ARCH_UI_009).
//!
//! Frames each unrouted connection in a deterministic order (by net name, then endpoint
//! coordinates) and highlights its two ends without mutating the board.

use crate::registry::{CommandSpec, Registry};
use crate::units::DisplayUnits;
use crate::view::{ViewState, ViewportSize};
use crate::view_fit::fit_margin_from_prefs;
use std::cmp::Ordering;
use std::sync::{Arc, Mutex};
use ticad_conn::{ratsnest, RatsnestEdge};
use ticad_engine::{Engine, Reply};
use ticad_geom::ItemRef;
use ticad_model::units::{Nm, Point, Rect};
use ticad_model::Board;

/// Minimum framing box extent (2 mm) so short or zero-length connections are framed comfortably.
const MIN_FRAME_EXTENT_NM: Nm = 2_000_000;

/// Stable identity of an unrouted connection across commits that do not touch it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnroutedConnectionKey {
    pub net_name: String,
    pub start: Point,
    pub end: Point,
}

impl Ord for UnroutedConnectionKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.net_name
            .cmp(&other.net_name)
            .then_with(|| self.start.x.cmp(&other.start.x))
            .then_with(|| self.start.y.cmp(&other.start.y))
            .then_with(|| self.end.x.cmp(&other.end.x))
            .then_with(|| self.end.y.cmp(&other.end.y))
    }
}

impl PartialOrd for UnroutedConnectionKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A normalized unrouted connection with resolved endpoint UUIDs for highlighting.
#[derive(Clone, Debug, PartialEq)]
pub struct UnroutedConnection {
    pub net_name: String,
    pub start: Point,
    pub end: Point,
    pub start_item: ItemRef,
    pub end_item: ItemRef,
    pub start_uuid: Option<String>,
    pub end_uuid: Option<String>,
    pub length_nm: f64,
}

impl UnroutedConnection {
    /// Canonical key used for stable sorting and cursor tracking across commits.
    pub fn key(&self) -> UnroutedConnectionKey {
        UnroutedConnectionKey {
            net_name: self.net_name.clone(),
            start: self.start,
            end: self.end,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct NextUnroutedState {
    current_key: Option<UnroutedConnectionKey>,
    highlighted_ends: Option<UnroutedConnection>,
}

/// Thread-safe handle to the unrouted-connection navigation cursor and highlighted ends.
#[derive(Clone, Debug, Default)]
pub struct NextUnroutedHandle(Arc<Mutex<NextUnroutedState>>);

impl NextUnroutedHandle {
    /// Advance (`forward == true`) or step back (`forward == false`) in `connections`, updating
    /// the stored cursor and highlighted ends.
    pub fn step(
        &self,
        connections: &[UnroutedConnection],
        forward: bool,
    ) -> Option<(usize, usize, UnroutedConnection)> {
        let mut state = self.0.lock().unwrap();
        let len = connections.len();
        if len == 0 {
            state.current_key = None;
            state.highlighted_ends = None;
            return None;
        }

        let next_idx = match &state.current_key {
            Some(prev_key) => {
                if let Some(pos) = connections.iter().position(|c| &c.key() == prev_key) {
                    if forward {
                        (pos + 1) % len
                    } else if pos == 0 {
                        len - 1
                    } else {
                        pos - 1
                    }
                } else {
                    let ins = connections.partition_point(|c| &c.key() < prev_key);
                    if forward {
                        ins % len
                    } else if ins == 0 {
                        len - 1
                    } else {
                        ins - 1
                    }
                }
            }
            None => {
                if forward {
                    0
                } else {
                    len - 1
                }
            }
        };

        let chosen = connections[next_idx].clone();
        state.current_key = Some(chosen.key());
        state.highlighted_ends = Some(chosen.clone());
        Some((next_idx, len, chosen))
    }

    /// Clear the current cursor and highlighted ends.
    pub fn clear(&self) {
        let mut state = self.0.lock().unwrap();
        state.current_key = None;
        state.highlighted_ends = None;
    }

    /// Currently highlighted unrouted connection and its two ends, if any.
    pub fn highlighted_ends(&self) -> Option<UnroutedConnection> {
        self.0.lock().unwrap().highlighted_ends.clone()
    }

    /// UUIDs of the two ends of the currently highlighted unrouted connection.
    pub fn highlighted_uuids(&self) -> Vec<String> {
        let state = self.0.lock().unwrap();
        let Some(ref conn) = state.highlighted_ends else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(2);
        if let Some(ref u) = conn.start_uuid {
            out.push(u.clone());
        }
        if let Some(ref u) = conn.end_uuid
            && !out.contains(u)
        {
            out.push(u.clone());
        }
        out
    }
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

/// Normalize and sort `edges` by net name, then canonical endpoint coordinates.
pub fn sorted_unrouted_connections(board: &Board, edges: &[RatsnestEdge]) -> Vec<UnroutedConnection> {
    let mut out: Vec<UnroutedConnection> = edges
        .iter()
        .map(|edge| {
            let net_name = board
                .nets
                .get(edge.net.0 as usize)
                .cloned()
                .unwrap_or_default();
            let (start, start_item, end, end_item) =
                if (edge.a.x, edge.a.y) <= (edge.b.x, edge.b.y) {
                    (edge.a, edge.a_item, edge.b, edge.b_item)
                } else {
                    (edge.b, edge.b_item, edge.a, edge.a_item)
                };
            UnroutedConnection {
                net_name,
                start,
                end,
                start_item,
                end_item,
                start_uuid: item_ref_uuid(board, start_item),
                end_uuid: item_ref_uuid(board, end_item),
                length_nm: edge.length,
            }
        })
        .collect();

    out.sort_by_key(|a| a.key());
    out
}

/// Compute the framed [`ViewState`] covering both ends of an unrouted connection.
pub fn frame_unrouted_connection(
    view: &ViewState,
    start: Point,
    end: Point,
    viewport: ViewportSize,
    margin_fraction: f64,
) -> ViewState {
    let b = Rect::from_points(start, end);
    let min_x = b.width().max(MIN_FRAME_EXTENT_NM);
    let min_y = b.height().max(MIN_FRAME_EXTENT_NM);
    let c = b.center();
    let framed = Rect::from_points(
        Point::new(c.x - min_x / 2, c.y - min_y / 2),
        Point::new(c.x + min_x / 2, c.y + min_y / 2),
    );
    view.fit_rect(framed, viewport, margin_fraction)
}

fn format_step_message(
    idx: usize,
    total: usize,
    conn: &UnroutedConnection,
    units: DisplayUnits,
) -> String {
    let net = if conn.net_name.is_empty() {
        "<no net>"
    } else {
        conn.net_name.as_str()
    };
    format!(
        "Unrouted {}/{}: {} ({} -> {})",
        idx + 1,
        total,
        net,
        units.format_xy(conn.start.x, conn.start.y),
        units.format_xy(conn.end.x, conn.end.y)
    )
}

fn step_unrouted(
    engine: &mut Engine,
    cmd_name: &str,
    forward: bool,
    handle: &NextUnroutedHandle,
    view: &crate::view_zoom::ViewHandle,
    prefs: &crate::prefs::PrefsHandle,
    units: &crate::units::UnitsHandle,
) -> Reply {
    let Ok(snap) = engine.snapshot() else {
        let msg = format!("{cmd_name}: no board is open");
        view.set_status_message(&msg);
        return Reply::error(msg);
    };

    let edges = match snap.connectivity() {
        Some(conn) => conn.ratsnest.clone(),
        None => ratsnest(&snap.board),
    };
    let connections = sorted_unrouted_connections(&snap.board, &edges);

    let Some((idx, total, chosen)) = handle.step(&connections, forward) else {
        let msg = "No unrouted connections".to_string();
        view.set_status_message(&msg);
        return Reply::text(msg);
    };

    let margin = fit_margin_from_prefs(prefs);
    view.update(|state, viewport, _| {
        frame_unrouted_connection(state, chosen.start, chosen.end, viewport, margin)
    });

    let msg = format_step_message(idx, total, &chosen, units.get());
    view.set_status_message(&msg);
    Reply::text(msg)
}

/// Register `inspect.next_unrouted` and `inspect.prev_unrouted`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let handle_next = r.next_unrouted();
    let view_next = r.view();
    let prefs_next = r.prefs();
    let units_next = r.units();

    let mut next_spec = CommandSpec::new("inspect.next_unrouted", "Next unrouted connection");
    next_spec.description =
        "Frame the next unrouted connection in a stable order and highlight its two ends.".into();
    next_spec.keywords = vec![
        "inspect".into(),
        "unrouted".into(),
        "ratsnest".into(),
        "next".into(),
        "connection".into(),
        "navigate".into(),
    ];
    next_spec.menu = Some("Tools/Inspect".into());
    next_spec.example = Some("inspect.next_unrouted".into());
    next_spec.read_only = true;

    r.register(
        next_spec,
        Box::new(move |e: &mut Engine, _| {
            step_unrouted(
                e,
                "inspect.next_unrouted",
                true,
                &handle_next,
                &view_next,
                &prefs_next,
                &units_next,
            )
        }),
    )?;

    let handle_prev = r.next_unrouted();
    let view_prev = r.view();
    let prefs_prev = r.prefs();
    let units_prev = r.units();

    let mut prev_spec = CommandSpec::new("inspect.prev_unrouted", "Previous unrouted connection");
    prev_spec.description =
        "Frame the previous unrouted connection in a stable order and highlight its two ends."
            .into();
    prev_spec.keywords = vec![
        "inspect".into(),
        "unrouted".into(),
        "ratsnest".into(),
        "previous".into(),
        "prev".into(),
        "connection".into(),
        "navigate".into(),
    ];
    prev_spec.menu = Some("Tools/Inspect".into());
    prev_spec.example = Some("inspect.prev_unrouted".into());
    prev_spec.read_only = true;

    r.register(
        prev_spec,
        Box::new(move |e: &mut Engine, _| {
            step_unrouted(
                e,
                "inspect.prev_unrouted",
                false,
                &handle_prev,
                &view_prev,
                &prefs_prev,
                &units_prev,
            )
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_conn(net: &str, ax: i64, ay: i64, bx: i64, by: i64) -> UnroutedConnection {
        let a = Point::mm(ax as f64, ay as f64);
        let b = Point::mm(bx as f64, by as f64);
        let (start, end) = if (a.x, a.y) <= (b.x, b.y) {
            (a, b)
        } else {
            (b, a)
        };
        UnroutedConnection {
            net_name: net.to_string(),
            start,
            end,
            start_item: ItemRef::Pad { fp: 0, pad: 0 },
            end_item: ItemRef::Pad { fp: 0, pad: 1 },
            start_uuid: Some("u1".into()),
            end_uuid: Some("u2".into()),
            length_nm: 1.0,
        }
    }

    #[test]
    fn step_forward_and_backward_wraps_and_handles_removed_connection() {
        let handle = NextUnroutedHandle::default();
        let conns = vec![
            mk_conn("A", 0, 0, 5, 0),
            mk_conn("B", 0, 0, 5, 0),
            mk_conn("C", 0, 0, 5, 0),
        ];

        assert_eq!(handle.step(&conns, true).unwrap().0, 0);
        assert_eq!(handle.step(&conns, true).unwrap().0, 1);
        assert_eq!(handle.step(&conns, true).unwrap().0, 2);
        assert_eq!(handle.step(&conns, true).unwrap().0, 0);
        assert_eq!(handle.step(&conns, false).unwrap().0, 2);

        // If connection "C" is routed and removed, stepping forward wraps to "A".
        let shorter = vec![mk_conn("A", 0, 0, 5, 0), mk_conn("B", 0, 0, 5, 0)];
        assert_eq!(handle.step(&shorter, true).unwrap().0, 0);
    }
}
