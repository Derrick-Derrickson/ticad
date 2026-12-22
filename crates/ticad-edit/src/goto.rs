//! Go-to target resolution, framing, and `@` palette search (T2.080, REQ_UI_039, UIG-080).

use crate::units::DisplayUnits;
use crate::view::{ViewState, ViewportSize};
use crate::view_fit::{DEFAULT_FIT_MARGIN, footprint_bbox};
use ticad_core::Snapshot;
use ticad_engine::markers::any_from_snapshot as markers_any_from_snapshot;
use ticad_model::geom::{pad_bbox, track_bbox};
use ticad_model::units::{Nm, Point, Rect};
use ticad_model::{Board, Footprint, NetId};

/// Minimum framing box size (2 mm) so single pads or small markers are framed comfortably.
const MIN_FRAME_EXTENT_NM: Nm = 2_000_000;

/// Maximum number of candidates returned by [`search_goto`] for UI responsiveness.
pub const MAX_GOTO_RESULTS: usize = 200;

/// Kind of target resolved by `view.goto` or matched in palette `@` go-to mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GotoTargetKind {
    Coordinate,
    Reference,
    Net,
    Pad,
    Marker,
}

/// Resolved target for `view.goto` with its board-space cursor point and framing bounds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GotoTarget {
    pub kind: GotoTargetKind,
    pub label: String,
    pub pos: Point,
    pub bounds: Rect,
}

/// One candidate entry returned by [`search_goto`] for palette `@` go-to mode (UIG-080).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GotoCandidate {
    pub kind: GotoTargetKind,
    /// Exact argument string passed to `view.goto`.
    pub target: String,
    /// Primary display name shown in the palette row.
    pub display: String,
    /// Secondary context shown in the palette row (value/package, net, rule, etc.).
    pub detail: String,
    pub score: u32,
}

/// Parse a coordinate pair `X,Y` using `units` for bare numbers and supporting unit suffixes.
pub fn parse_coordinate(raw: &str, units: DisplayUnits) -> Option<Point> {
    let trimmed = raw.trim();
    let (x_str, y_str) = trimmed.split_once(',')?;
    if y_str.contains(',') {
        return None;
    }
    let x = units.parse(x_str.trim()).ok()?;
    let y = units.parse(y_str.trim()).ok()?;
    Some(Point::new(x, y))
}

fn nets_with_objects(board: &Board) -> Vec<bool> {
    let mut has_obj = vec![false; board.nets.len()];
    let mark = |net: NetId, has_obj: &mut [bool]| {
        if net.0 != 0
            && let Some(slot) = has_obj.get_mut(net.0 as usize)
        {
            *slot = true;
        }
    };
    for t in board.tracks.iter() {
        mark(t.net, &mut has_obj);
    }
    for v in board.vias.iter() {
        mark(v.net, &mut has_obj);
    }
    for fp in board.footprints.iter() {
        for p in &fp.pads {
            mark(p.net, &mut has_obj);
        }
    }
    for z in board.zones.iter() {
        if z.outline.iter().any(|pts| !pts.is_empty()) {
            mark(z.net, &mut has_obj);
        }
    }
    has_obj
}

fn net_bounds(board: &Board, net: NetId) -> Option<Rect> {
    let mut r = Rect::EMPTY;
    for t in board.tracks.iter() {
        if t.net == net {
            r = r.union(&track_bbox(t));
        }
    }
    for v in board.vias.iter() {
        if v.net == net {
            r = r.union(&Rect::from_points(v.pos, v.pos).inflate(v.size / 2));
        }
    }
    for fp in board.footprints.iter() {
        for p in &fp.pads {
            if p.net == net {
                r = r.union(&pad_bbox(p));
            }
        }
    }
    for z in board.zones.iter() {
        if z.net == net {
            for pts in &z.outline {
                for &pt in pts {
                    r.add_point(pt);
                }
            }
        }
    }
    (!r.is_empty()).then_some(r)
}

fn find_footprint<'a>(board: &'a Board, refdes: &str) -> Option<&'a Footprint> {
    board
        .footprints
        .iter()
        .find(|fp| fp.reference == refdes)
        .or_else(|| {
            board
                .footprints
                .iter()
                .find(|fp| fp.reference.eq_ignore_ascii_case(refdes))
        })
}

fn find_net(board: &Board, name: &str) -> Option<NetId> {
    let exact = board
        .nets
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, n)| !n.is_empty() && n.as_str() == name)
        .map(|(i, _)| NetId(i as u32));
    if exact.is_some() {
        return exact;
    }
    board
        .nets
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, n)| !n.is_empty() && n.eq_ignore_ascii_case(name))
        .map(|(i, _)| NetId(i as u32))
}

fn resolve_marker(snapshot: &Snapshot, target: &str) -> Option<GotoTarget> {
    let store = markers_any_from_snapshot(snapshot)?;
    let stripped = target.strip_prefix("marker:").unwrap_or(target);
    let one_based = stripped
        .strip_prefix('#')
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|&n| n >= 1);

    for (idx, m) in store.iter().enumerate() {
        let key_str = m.key.to_string();
        let matched = key_str == stripped || one_based.is_some_and(|n| n == idx + 1);
        if matched {
            let mut bounds = Rect::EMPTY;
            for b in &m.boxes {
                bounds = bounds.union(b);
            }
            if bounds.is_empty() {
                bounds = Rect::from_points(m.pos, m.pos);
            }
            return Some(GotoTarget {
                kind: GotoTargetKind::Marker,
                label: key_str,
                pos: m.pos,
                bounds,
            });
        }
    }
    None
}

/// Resolve `target` (coordinate, reference designator, net name, `REF.PAD`, or marker ID)
/// against `snapshot`.
pub fn resolve_goto_target(
    snapshot: &Snapshot,
    target: &str,
    units: DisplayUnits,
) -> Result<GotoTarget, String> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err("view.goto: target cannot be empty".into());
    }

    // 1. Coordinate (e.g. "15,25" or "10mm,20mm").
    if let Some(pos) = parse_coordinate(trimmed, units) {
        return Ok(GotoTarget {
            kind: GotoTargetKind::Coordinate,
            label: units.format_xy(pos.x, pos.y),
            pos,
            bounds: Rect::from_points(pos, pos),
        });
    }

    let board = &snapshot.board;

    // 2. Pad (e.g. "U3.7").
    if let Some((ref_part, pad_part)) = trimmed.split_once('.')
        && !ref_part.is_empty()
        && !pad_part.is_empty()
        && let Some(fp) = find_footprint(board, ref_part)
    {
        let pad = fp.pads.iter().find(|p| p.number == pad_part).or_else(|| {
            fp.pads
                .iter()
                .find(|p| p.number.eq_ignore_ascii_case(pad_part))
        });
        if let Some(p) = pad {
            return Ok(GotoTarget {
                kind: GotoTargetKind::Pad,
                label: format!("{}.{}", fp.reference, p.number),
                pos: p.pos,
                bounds: pad_bbox(p),
            });
        }
    }

    // 3. Reference designator (e.g. "U3").
    if let Some(fp) = find_footprint(board, trimmed) {
        return Ok(GotoTarget {
            kind: GotoTargetKind::Reference,
            label: fp.reference.clone(),
            pos: fp.pos,
            bounds: footprint_bbox(fp),
        });
    }

    // 4. Net name (e.g. "VCC").
    if let Some(net_id) = find_net(board, trimmed) {
        let name = board.net_name(net_id).to_owned();
        if let Some(bounds) = net_bounds(board, net_id) {
            return Ok(GotoTarget {
                kind: GotoTargetKind::Net,
                label: name,
                pos: bounds.center(),
                bounds,
            });
        }
        return Err(format!(
            "view.goto: net '{name}' has no objects on the board"
        ));
    }

    // 5. Marker ID (ViolationKey string, "marker:<key>", or "#N").
    if let Some(marker_target) = resolve_marker(snapshot, trimmed) {
        return Ok(marker_target);
    }

    Err(format!("view.goto: unknown target '{trimmed}'"))
}

/// Compute the framed [`ViewState`] for `target`.
pub fn frame_goto_target(
    view: &ViewState,
    target: &GotoTarget,
    viewport: ViewportSize,
    margin_fraction: f64,
) -> ViewState {
    if target.kind == GotoTargetKind::Coordinate {
        return view.center_on(target.pos);
    }
    let b = target.bounds;
    if b.is_empty() || (b.width() == 0 && b.height() == 0) {
        let padded = Rect::from_points(target.pos, target.pos).inflate(MIN_FRAME_EXTENT_NM / 2);
        return view.fit_rect(padded, viewport, margin_fraction);
    }
    let min_x = b.width().max(MIN_FRAME_EXTENT_NM);
    let min_y = b.height().max(MIN_FRAME_EXTENT_NM);
    let c = b.center();
    let framed = Rect::from_points(
        Point::new(c.x - min_x / 2, c.y - min_y / 2),
        Point::new(c.x + min_x / 2, c.y + min_y / 2),
    );
    let mut next = view.fit_rect(framed, viewport, margin_fraction);
    if target.kind == GotoTargetKind::Reference || target.kind == GotoTargetKind::Pad {
        // Keep the view centred on the target cursor point so the cursor lands at viewport centre.
        next = next.center_on(target.pos);
    }
    next
}

/// Default framing helper using [`DEFAULT_FIT_MARGIN`].
pub fn frame_goto_target_default(
    view: &ViewState,
    target: &GotoTarget,
    viewport: ViewportSize,
) -> ViewState {
    frame_goto_target(view, target, viewport, DEFAULT_FIT_MARGIN)
}

fn match_score(q_low: &str, text: &str) -> u32 {
    if q_low.is_empty() {
        return 100;
    }
    let t_low = text.to_lowercase();
    if t_low == q_low {
        1000
    } else if t_low.starts_with(q_low) {
        800
    } else if t_low.contains(q_low) {
        600
    } else if is_subsequence(q_low, &t_low) {
        400
    } else {
        0
    }
}

fn is_subsequence(q: &str, s: &str) -> bool {
    let mut it = s.chars();
    q.chars().all(|c| it.any(|d| d == c))
}

/// Search components, nets, pads, markers, and coordinates for palette `@` go-to mode (UIG-080).
///
/// The leading `@` (if present) is stripped before matching. Results are deterministically sorted
/// by descending score, then kind, then display name, capped at [`MAX_GOTO_RESULTS`].
pub fn search_goto(snapshot: &Snapshot, query: &str, units: DisplayUnits) -> Vec<GotoCandidate> {
    search_goto_cancellable(snapshot, query, units, || false).unwrap_or_default()
}

/// Cancellable variant of [`search_goto`] for background palette searches.
///
/// Returns `None` early if `is_cancelled()` becomes `true` between or during search sections.
pub fn search_goto_cancellable<F: Fn() -> bool>(
    snapshot: &Snapshot,
    query: &str,
    units: DisplayUnits,
    is_cancelled: F,
) -> Option<Vec<GotoCandidate>> {
    if is_cancelled() {
        return None;
    }

    let raw = query.trim().strip_prefix('@').unwrap_or(query).trim();
    let q_low = raw.to_lowercase();
    let mut out = Vec::new();

    if !raw.is_empty()
        && let Some(pt) = parse_coordinate(raw, units)
    {
        let formatted = units.format_xy(pt.x, pt.y);
        out.push(GotoCandidate {
            kind: GotoTargetKind::Coordinate,
            target: raw.to_string(),
            display: formatted,
            detail: String::new(),
            score: 1200,
        });
    }

    let board = &snapshot.board;

    for (idx, fp) in board.footprints.iter().enumerate() {
        if idx & 255 == 0 && is_cancelled() {
            return None;
        }
        if fp.reference.is_empty() {
            continue;
        }
        let s = match_score(&q_low, &fp.reference);
        if s > 0 {
            let detail = if fp.value.is_empty() {
                fp.lib_id.clone()
            } else {
                fp.value.clone()
            };
            out.push(GotoCandidate {
                kind: GotoTargetKind::Reference,
                target: fp.reference.clone(),
                display: fp.reference.clone(),
                detail,
                score: s,
            });
        }
        for p in &fp.pads {
            if p.number.is_empty() {
                continue;
            }
            let pad_name = format!("{}.{}", fp.reference, p.number);
            let ps = match_score(&q_low, &pad_name);
            if ps > 0 {
                let net = board.net_name(p.net);
                out.push(GotoCandidate {
                    kind: GotoTargetKind::Pad,
                    target: pad_name.clone(),
                    display: pad_name,
                    detail: net.to_owned(),
                    score: ps,
                });
            }
        }
    }

    if is_cancelled() {
        return None;
    }

    let has_objects = nets_with_objects(board);
    for (idx, name) in board.nets.iter().enumerate().skip(1) {
        if idx & 255 == 0 && is_cancelled() {
            return None;
        }
        if name.is_empty() || !has_objects.get(idx).copied().unwrap_or(false) {
            continue;
        }
        let s = match_score(&q_low, name);
        if s > 0 {
            out.push(GotoCandidate {
                kind: GotoTargetKind::Net,
                target: name.clone(),
                display: name.clone(),
                detail: String::new(),
                score: s,
            });
        }
    }

    if is_cancelled() {
        return None;
    }

    if let Some(store) = markers_any_from_snapshot(snapshot) {
        for (idx, m) in store.iter().enumerate() {
            if idx & 255 == 0 && is_cancelled() {
                return None;
            }
            let key_str = m.key.to_string();
            let label = format!("#{} {}", idx + 1, m.rule);
            let s = match_score(&q_low, &key_str).max(match_score(&q_low, &label));
            if s > 0 {
                out.push(GotoCandidate {
                    kind: GotoTargetKind::Marker,
                    target: key_str,
                    display: label,
                    detail: m.kind.to_owned(),
                    score: s,
                });
            }
        }
    }

    if is_cancelled() {
        return None;
    }

    out.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.display.cmp(&b.display))
            .then_with(|| a.target.cmp(&b.target))
    });
    out.truncate(MAX_GOTO_RESULTS);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use ticad_model::board::{Pad, PadKind, PadShape, UnusedLayers};
    use ticad_model::footprint::{Attrs, FootprintOverrides, Heights, MountType};
    use ticad_model::layer::{LayerId, LayerSet};
    use ticad_model::pad::{FabProperty, MaskPaste};
    use ticad_model::padstack::Padstack;

    #[test]
    fn search_goto_matches_refs_nets_pads_and_coords() {
        let mut b = Board::new();
        b.nets = Arc::new(vec![String::new(), "VCC".into(), "GND".into()]);
        let pad = Pad {
            number: "7".into(),
            kind: PadKind::Smd,
            shape: PadShape::Rect,
            pos: Point::mm(11.0, 21.0),
            angle: 0.0,
            size: (500_000, 500_000),
            drill: None,
            layers: LayerSet::single(LayerId::F_CU),
            net: NetId(1),
            clearance: None,
            mask_margin: None,
            mask_paste: MaskPaste::default(),
            unused: UnusedLayers::default(),
            padstack: Padstack::default(),
            zone_connect: None,
            thermal_gap: None,
            thermal_bridge_width: None,
            thermal_bridge_angle: None,
            pin_function: None,
            pin_type: None,
            pad_to_die: None,
            pad_to_die_delay: None,
            fab_property: FabProperty::None,
            uuid: ticad_model::uuids::new_uuid(),
        };
        let fp = Footprint {
            lib_id: "Test:IC".into(),
            reference: "U3".into(),
            value: "STM32".into(),
            pos: Point::mm(10.0, 20.0),
            angle: 0.0,
            layer: LayerId::F_CU,
            locked: false,
            pads: vec![pad],
            graphics: Vec::new(),
            barcodes: Vec::new(),
            mask_paste: MaskPaste::default(),
            zones: Vec::new(),
            private_layers: Vec::new(),
            net_tie_groups: Vec::new(),
            jumper_groups: Vec::new(),
            attrs: Attrs {
                mount: MountType::Smd,
                ..Attrs::default()
            },
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields: Vec::new(),
            component_class: Vec::new(),
            heights: Heights::default(),
            overrides: FootprintOverrides::default(),
            sheet_path: String::new(),
            symbol_path: String::new(),
            embed_orientation: None,
            uuid: ticad_model::uuids::new_uuid(),
        };
        b.footprints.push(fp);
        let snap = Snapshot::new(1, Arc::new(b));
        let units = DisplayUnits::default();

        let all = search_goto(&snap, "@", units);
        assert!(
            all.iter()
                .any(|c| c.display == "U3" && c.kind == GotoTargetKind::Reference)
        );
        assert!(
            all.iter()
                .any(|c| c.display == "VCC" && c.kind == GotoTargetKind::Net)
        );
        assert!(
            all.iter()
                .any(|c| c.display == "U3.7" && c.kind == GotoTargetKind::Pad)
        );

        let coord = search_goto(&snap, "@12.5,34", units);
        assert_eq!(coord[0].kind, GotoTargetKind::Coordinate);

        assert!(search_goto_cancellable(&snap, "@", units, || true).is_none());
    }

    #[test]
    fn search_goto_skips_empty_nets_and_keeps_nets_with_tracks() {
        use ticad_model::board::{Track, TrackGeom};
        let mut b = Board::new();
        b.nets = Arc::new(vec![String::new(), "USED_TRACK".into(), "EMPTY_NET".into()]);
        b.tracks.push(Track {
            geom: TrackGeom::Segment {
                a: Point::mm(0.0, 0.0),
                b: Point::mm(10.0, 0.0),
            },
            width: 250_000,
            layer: LayerId::F_CU,
            net: NetId(1),
            locked: false,
            uuid: ticad_model::uuids::new_uuid(),
        });
        let snap = Snapshot::new(1, Arc::new(b));
        let results = search_goto(&snap, "@", DisplayUnits::default());
        assert!(results.iter().any(|c| c.display == "USED_TRACK"));
        assert!(!results.iter().any(|c| c.display == "EMPTY_NET"));
    }
}
