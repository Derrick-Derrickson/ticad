//! Bulk selection commands (`select.all`, `select.all_on_layer`, `select.inside_outline`,
//! `select.unconnected`) for REQ_UI_120 and REQ_UI_106 (ARCH_UI_008).
//!
//! Candidate sets are computed off the UI thread from an immutable board/connectivity snapshot
//! and swapped into the active [`SelectionHandle`].

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::selection::{board_contains_uuid, SelectionHandle};
use std::collections::HashSet;
use std::sync::Arc;
use std::thread::JoinHandle;
use ticad_conn::Connectivity;
use ticad_engine::command::Value;
use ticad_engine::{Engine, Reply};
use ticad_geom::index::via_layers;
use ticad_geom::prim::{pt_in_poly, P};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::board::{Board, GraphicGeom, Shape, TrackGeom};
use ticad_model::layer::LayerId;
use ticad_model::units::Point;

fn dedup_preserve_order(items: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::with_capacity(items.len());
    items
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect()
}

fn copper_stack(board: &Board) -> Vec<LayerId> {
    let mut stack: Vec<LayerId> = board
        .layers
        .iter()
        .filter(|l| l.id.is_copper())
        .map(|l| l.id)
        .collect();
    if stack.is_empty() {
        stack.push(LayerId::F_CU);
        stack.push(LayerId::B_CU);
    }
    stack
}

/// Collect the UUIDs of all selectable top-level objects on `board` in deterministic order.
pub fn collect_all(board: &Board) -> Vec<String> {
    let mut out = Vec::new();
    out.extend(board.footprints.iter().map(|f| f.uuid.clone()));
    out.extend(board.tracks.iter().map(|t| t.uuid.clone()));
    out.extend(board.vias.iter().map(|v| v.uuid.clone()));
    out.extend(board.zones.iter().map(|z| z.uuid.clone()));
    out.extend(board.graphics.iter().map(|g| g.uuid.clone()));
    out.extend(board.texts.iter().map(|t| t.uuid.clone()));
    out.extend(board.dimensions.iter().map(|d| d.uuid.clone()));
    out.extend(board.leaders.iter().map(|l| l.uuid.clone()));
    out.extend(board.tables.iter().map(|t| t.uuid.clone()));
    out.extend(board.barcodes.iter().map(|bc| bc.uuid.clone()));
    dedup_preserve_order(out)
}

/// Collect the UUIDs of all selectable top-level objects on `layer` in deterministic order.
pub fn collect_on_layer(board: &Board, layer: LayerId) -> Vec<String> {
    let stack = copper_stack(board);
    let mut out = Vec::new();
    out.extend(
        board
            .footprints
            .iter()
            .filter(|f| f.layer == layer)
            .map(|f| f.uuid.clone()),
    );
    out.extend(
        board
            .tracks
            .iter()
            .filter(|t| t.layer == layer)
            .map(|t| t.uuid.clone()),
    );
    out.extend(
        board
            .vias
            .iter()
            .filter(|v| via_layers(&stack, v).contains(layer))
            .map(|v| v.uuid.clone()),
    );
    out.extend(
        board
            .zones
            .iter()
            .filter(|z| z.layers.contains(layer))
            .map(|z| z.uuid.clone()),
    );
    out.extend(
        board
            .graphics
            .iter()
            .filter(|g| g.layer == layer)
            .map(|g| g.uuid.clone()),
    );
    out.extend(
        board
            .texts
            .iter()
            .filter(|t| t.layer == layer)
            .map(|t| t.uuid.clone()),
    );
    out.extend(
        board
            .dimensions
            .iter()
            .filter(|d| d.layer == layer)
            .map(|d| d.uuid.clone()),
    );
    out.extend(
        board
            .leaders
            .iter()
            .filter(|l| l.callout.layer == layer)
            .map(|l| l.uuid.clone()),
    );
    out.extend(
        board
            .tables
            .iter()
            .filter(|t| t.layer == layer)
            .map(|t| t.uuid.clone()),
    );
    out.extend(
        board
            .barcodes
            .iter()
            .filter(|bc| bc.layer == layer)
            .map(|bc| bc.uuid.clone()),
    );
    dedup_preserve_order(out)
}

fn graphic_inside(g: &ticad_model::board::Graphic, inside: &dyn Fn(Point) -> bool) -> bool {
    if g.layer == LayerId::EDGE_CUTS {
        return false;
    }
    match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => inside(*a) && inside(*b),
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            inside(*a)
                && inside(*b)
                && inside(Point::new(a.x, b.y))
                && inside(Point::new(b.x, a.y))
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            inside(*center)
                && (*radius <= 0
                    || (inside(Point::new(center.x + radius, center.y))
                        && inside(Point::new(center.x - radius, center.y))
                        && inside(Point::new(center.x, center.y + radius))
                        && inside(Point::new(center.x, center.y - radius))))
        }
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            inside(*start) && inside(*mid) && inside(*end)
        }
        GraphicGeom::Poly(pts) => !pts.is_empty() && pts.iter().all(|&p| inside(p)),
        GraphicGeom::Text { item, .. } => inside(item.at),
    }
}

/// Collect the UUIDs of all selectable top-level objects inside the closed `Edge.Cuts` outline.
pub fn collect_inside_outline(board: &Board) -> Vec<String> {
    let outline = ticad_geom::contour::chain(board);
    if outline.bodies.is_empty() {
        return Vec::new();
    }
    let inside = |pt: Point| -> bool {
        let p = P::from(pt);
        outline
            .bodies
            .iter()
            .any(|body| pt_in_poly(p, &body.outer) && !body.holes.iter().any(|h| pt_in_poly(p, h)))
    };

    let mut out = Vec::new();
    out.extend(
        board
            .footprints
            .iter()
            .filter(|f| inside(f.pos))
            .map(|f| f.uuid.clone()),
    );
    out.extend(
        board
            .tracks
            .iter()
            .filter(|t| match t.geom {
                TrackGeom::Segment { a, b } => inside(a) && inside(b),
                TrackGeom::Arc { start, mid, end } => inside(start) && inside(mid) && inside(end),
            })
            .map(|t| t.uuid.clone()),
    );
    out.extend(
        board
            .vias
            .iter()
            .filter(|v| inside(v.pos))
            .map(|v| v.uuid.clone()),
    );
    out.extend(
        board
            .zones
            .iter()
            .filter(|z| {
                z.outline
                    .first()
                    .is_some_and(|ring| !ring.is_empty() && ring.iter().all(|&p| inside(p)))
            })
            .map(|z| z.uuid.clone()),
    );
    out.extend(
        board
            .graphics
            .iter()
            .filter(|g| graphic_inside(g, &inside))
            .map(|g| g.uuid.clone()),
    );
    out.extend(
        board
            .texts
            .iter()
            .filter(|t| inside(t.at))
            .map(|t| t.uuid.clone()),
    );
    out.extend(
        board
            .dimensions
            .iter()
            .filter(|d| inside(d.last[0]) && inside(d.last[1]))
            .map(|d| d.uuid.clone()),
    );
    out.extend(
        board
            .leaders
            .iter()
            .filter(|l| inside(l.callout.at))
            .map(|l| l.uuid.clone()),
    );
    out.extend(
        board
            .tables
            .iter()
            .filter(|t| inside(t.at))
            .map(|t| t.uuid.clone()),
    );
    out.extend(
        board
            .barcodes
            .iter()
            .filter(|bc| inside(bc.at))
            .map(|bc| bc.uuid.clone()),
    );
    dedup_preserve_order(out)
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
        ItemRef::Graphic(i) => board.graphics.nth(i as usize).map(|g| g.uuid.clone()),
        ItemRef::FpGraphic { fp, idx } => board
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.graphics.get(idx as usize))
            .map(|g| g.uuid.clone()),
        ItemRef::Text(i) => board.texts.nth(i as usize).map(|t| t.uuid.clone()),
        ItemRef::Barcode(i) => board.barcodes.nth(i as usize).map(|bc| bc.uuid.clone()),
        ItemRef::FpBarcode { fp, idx } => board
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.barcodes.get(idx as usize))
            .map(|bc| bc.uuid.clone()),
        ItemRef::Footprint(fp) => board.footprints.nth(fp as usize).map(|f| f.uuid.clone()),
    }
}

/// Collect the UUIDs of every item with an unrouted connection or a dangling end from `conn`.
pub fn collect_unconnected(
    board: &Board,
    copper: &CopperIndex,
    conn: &Connectivity,
) -> Vec<String> {
    let mut out = Vec::new();
    for edge in &conn.ratsnest {
        if let Some(u) = item_ref_uuid(board, edge.a_item) {
            out.push(u);
        }
        if let Some(u) = item_ref_uuid(board, edge.b_item) {
            out.push(u);
        }
    }
    for &id in &conn.dangling {
        if let Some(ci) = copper.items.get(id as usize)
            && let Some(u) = item_ref_uuid(board, ci.item)
        {
            out.push(u);
        }
    }
    dedup_preserve_order(out)
}

/// Spawn a worker thread to compute selection candidates off the UI thread and swap them into
/// `selection`, returning the selected count once applied.
pub fn spawn_select<F>(selection: SelectionHandle, compute: F) -> JoinHandle<usize>
where
    F: FnOnce() -> Vec<String> + Send + 'static,
{
    std::thread::spawn(move || {
        let items = compute();
        let count = items.len();
        selection.replace(items);
        count
    })
}

// Commands run on the engine thread via `EngineHandle`, so the UI thread is not blocked.
fn apply_selection<F>(selection: &SelectionHandle, compute: F) -> Reply
where
    F: FnOnce() -> Vec<String>,
{
    let items = compute();
    let count = items.len();
    selection.replace(items);
    Reply::text(format!("selected {count} item(s)"))
}

fn select_spec(id: &str, title: &str, description: &str, extra_kw: &[&str]) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    let mut keywords: Vec<String> = vec!["select".into(), "selection".into()];
    keywords.extend(extra_kw.iter().map(|k| (*k).to_string()));
    s.keywords = keywords;
    s.menu = Some("Edit/Select".into());
    s.example = Some(id.into());
    s.read_only = true;
    s
}

/// Register `select.all`, `select.all_on_layer`, `select.inside_outline`, and `select.unconnected`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let selection = r.selection();
    let select_filter = r.select_filter();
    r.register(
        select_spec(
            "select.all",
            "Select all",
            "Select all objects on the board.",
            &["all"],
        ),
        Box::new(move |e: &mut Engine, _| {
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(format!("select.all: {}", err.0)),
            };
            let board = Arc::clone(&snap.board);
            let filter = select_filter.get();
            apply_selection(&selection, move || {
                crate::select_filter::filter_uuids(&board, &filter, collect_all(&board))
            })
        }),
    )?;

    let selection = r.selection();
    let select_filter = r.select_filter();
    let appearance = r.appearance();
    let mut layer_spec = select_spec(
        "select.all_on_layer",
        "Select all on layer",
        "Select all objects on the active layer or on the named layer.",
        &["all", "layer", "active"],
    );
    layer_spec.params = vec![
        ParamSpec::optional_keep("layer", ParamType::Text)
            .doc("Layer name; defaults to the active layer."),
    ];
    r.register(
        layer_spec,
        Box::new(move |e: &mut Engine, p| {
            let layer = match p.str("layer").filter(|s| !s.is_empty()) {
                Some(name) => match LayerId::from_name(name) {
                    Some(id) => id,
                    None => return Reply::error(format!("select.all_on_layer: unknown layer '{name}'")),
                },
                None => appearance.get().active_layer(),
            };
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(format!("select.all_on_layer: {}", err.0)),
            };
            let board = Arc::clone(&snap.board);
            let filter = select_filter.get();
            apply_selection(&selection, move || {
                crate::select_filter::filter_uuids(&board, &filter, collect_on_layer(&board, layer))
            })
        }),
    )?;

    let selection = r.selection();
    let select_filter = r.select_filter();
    r.register(
        select_spec(
            "select.inside_outline",
            "Select inside board outline",
            "Select all objects inside the board outline.",
            &["inside", "outline", "board", "edge"],
        ),
        Box::new(move |e: &mut Engine, _| {
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(format!("select.inside_outline: {}", err.0)),
            };
            let board = Arc::clone(&snap.board);
            let filter = select_filter.get();
            apply_selection(&selection, move || {
                crate::select_filter::filter_uuids(&board, &filter, collect_inside_outline(&board))
            })
        }),
    )?;

    let selection = r.selection();
    let select_filter = r.select_filter();
    r.register(
        select_spec(
            "select.unconnected",
            "Select unconnected items",
            "Select every item with an unrouted connection or a dangling end.",
            &["unconnected", "unrouted", "dangling", "ratsnest"],
        ),
        Box::new(move |e: &mut Engine, _| {
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(format!("select.unconnected: {}", err.0)),
            };
            let conn = match e.connectivity() {
                Ok(c) => c,
                Err(err) => return Reply::error(format!("select.unconnected: {}", err.0)),
            };
            let idx = match e.item_index() {
                Ok(i) => i,
                Err(err) => return Reply::error(format!("select.unconnected: {}", err.0)),
            };
            let board = Arc::clone(&snap.board);
            let filter = select_filter.get();
            apply_selection(&selection, move || {
                crate::select_filter::filter_uuids(
                    &board,
                    &filter,
                    collect_unconnected(&board, idx.copper(), &conn),
                )
            })
        }),
    )?;

    let selection = r.selection();
    let select_filter = r.select_filter();
    let mut set_spec = select_spec(
        "select.set",
        "Set selection",
        "Replace the current selection with the named objects (or clear if none are given).",
        &["set", "items", "clear"],
    );
    set_spec.params = vec![
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Space-separated object UUIDs or footprint references (empty clears selection)."),
    ];
    r.register(
        set_spec,
        Box::new(move |e: &mut Engine, p| {
            let raw = p.str("items").unwrap_or_default();
            let tokens: Vec<&str> = raw.split_whitespace().collect();
            if tokens.is_empty() {
                selection.clear();
                return Reply::text("selected 0 item(s)");
            }
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(format!("select.set: {}", err.0)),
            };
            let board = &snap.board;
            let mut resolved = Vec::with_capacity(tokens.len());
            for tok in tokens {
                if board_contains_uuid(board, tok) {
                    resolved.push(tok.to_string());
                } else if let Some(fp) = board.footprints.iter().find(|f| f.reference == tok) {
                    resolved.push(fp.uuid.clone());
                } else {
                    return Reply::error(format!("select.set: unknown item '{tok}'"));
                }
            }
            let filter = select_filter.get();
            let resolved = crate::select_filter::filter_uuids(
                board,
                &filter,
                dedup_preserve_order(resolved),
            );
            let count = resolved.len();
            selection.replace(resolved);
            Reply::text(format!("selected {count} item(s)"))
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedup_preserves_first_seen_order() {
        let items = vec!["b".into(), "a".into(), "b".into(), "c".into(), "a".into()];
        assert_eq!(dedup_preserve_order(items), vec!["b", "a", "c"]);
    }
}
