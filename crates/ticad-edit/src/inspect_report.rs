//! Object information report (`inspect.report` and `inspect.report_copy`) for REQ_UI_144
//! and REQ_UI_145 (ARCH_UI_009).

use crate::commands::object::{resolve, show, Target};
use crate::params::{ParamSpec, ParamType};
use crate::props;
use crate::registry::{CommandSpec, Registry};
use std::collections::{BTreeSet, HashSet};
use std::fmt::Write;
use ticad_core::Snapshot;
use ticad_engine::{Engine, Reply};
use ticad_geom::ItemRef as GeomItemRef;
use ticad_model::board::{Board, NetId, TrackGeom};
use ticad_model::geom::graphic_bbox;
use ticad_model::item::{Item, ItemId, ItemKind};
use ticad_model::layer::LayerId;
use ticad_model::numeric::{format_length, LengthUnit};
use ticad_model::reflect::Value;
use ticad_model::units::{Nm, Point};

fn display_unit_label(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Mm => "mm",
        LengthUnit::Mil => "mil",
        LengthUnit::In => "in",
        LengthUnit::Um => "µm",
    }
}

/// Format a length for a read-only readout per UIG-124, UIG-125, UIG-126:
/// mm 4 decimals, mil 2, inch 5, µm 1, with a space before the unit.
pub fn format_length_readout(nm: Nm, unit: LengthUnit) -> String {
    let precision = match unit {
        LengthUnit::Mm => 4,
        LengthUnit::Mil => 2,
        LengthUnit::In => 5,
        LengthUnit::Um => 1,
    };
    let s = format_length(nm, unit, precision);
    let num = s.strip_suffix(unit.suffix()).unwrap_or(&s);
    format!("{num} {}", display_unit_label(unit))
}

/// Format an angle in degrees for a read-only readout: 1 decimal place, no space before `°`
/// (UIG-124, UIG-125, UIG-126).
pub fn format_angle_readout(deg: f64) -> String {
    let clean = if deg == 0.0 { 0.0 } else { deg };
    format!("{clean:.1}°")
}

/// Format a 2D dimension using `×` and fixed readout precision (UIG-124, UIG-126):
/// e.g. `"50.0000 × 30.0000 mm"`.
pub fn format_size_readout(w: Nm, h: Nm, unit: LengthUnit) -> String {
    let w_s = format_length_readout(w, unit);
    let h_s = format_length_readout(h, unit);
    let suffix = format!(" {}", display_unit_label(unit));
    match (w_s.strip_suffix(&suffix), h_s.strip_suffix(&suffix)) {
        (Some(wn), Some(hn)) => format!("{wn} × {hn}{suffix}"),
        _ => format!("{w_s} × {h_s}"),
    }
}

/// Format a [`Value`] according to UIG-124..UIG-126 for read-only report display.
fn format_prop_value(board: &Board, name: &str, value: &Value, unit: LengthUnit) -> String {
    match value {
        Value::Length(nm) => format_length_readout(*nm, unit),
        Value::OptLength(Some(nm)) => format_length_readout(*nm, unit),
        Value::OptLength(None) => "-".to_owned(),
        Value::Angle(deg) => format_angle_readout(*deg),
        Value::OptAngle(Some(deg)) => format_angle_readout(*deg),
        Value::OptAngle(None) => "-".to_owned(),
        Value::Point(p) => format!(
            "{}, {}",
            format_length_readout(p.x, unit),
            format_length_readout(p.y, unit)
        ),
        Value::Size(w, h) => format_size_readout(*w, *h, unit),
        Value::Float(f) if name == "Area" => format!("{f:.4} mm²"),
        Value::Str(s) if s.is_empty() => "-".to_owned(),
        Value::Net(id) => {
            let n = board.net_name(*id);
            if n.is_empty() {
                "-".to_owned()
            } else {
                n.to_owned()
            }
        }
        Value::Layers(s) if s.is_empty() => "-".to_owned(),
        _ => show(board, value),
    }
}

fn find_item_id(board: &Board, kind: ItemKind, uuid: &str) -> Option<ItemId> {
    board
        .item_ids(kind)
        .into_iter()
        .find(|&id| board.item(id).is_some_and(|it| it.uuid() == uuid))
}

fn item_label(board: &Board, item: &Item, id: ItemId) -> String {
    match item {
        Item::Footprint(f) => {
            if f.value.is_empty() {
                f.reference.clone()
            } else {
                format!("{} ({})", f.reference, f.value)
            }
        }
        Item::Pad(p) => {
            if let Some(fp) = board.footprints.nth(id.index as usize) {
                format!("{}.{}", fp.reference, p.number)
            } else {
                p.number.clone()
            }
        }
        _ => String::new(),
    }
}

fn probe_target(snap: &Snapshot, item: &Item, id: ItemId) -> (Point, Option<LayerId>) {
    match item {
        Item::Track(t) => {
            let pt = match t.geom {
                TrackGeom::Segment { a, b } => Point::new((a.x + b.x) / 2, (a.y + b.y) / 2),
                TrackGeom::Arc { mid, .. } => mid,
            };
            (pt, Some(t.layer))
        }
        Item::Via(v) => (v.pos, None),
        Item::Pad(p) => {
            let copper: Vec<LayerId> = p.layers.iter().filter(|l| l.is_copper()).collect();
            let layer = if copper.len() == 1 {
                Some(copper[0])
            } else {
                None
            };
            (p.pos, layer)
        }
        Item::Footprint(f) => (f.pos, None),
        Item::Zone(z) => {
            let pt = z
                .outline
                .first()
                .and_then(|r| r.first())
                .copied()
                .or_else(|| z.fills.first().and_then(|(_, pts)| pts.first().copied()))
                .unwrap_or(Point::ZERO);
            let copper: Vec<LayerId> = z.layers.iter().filter(|l| l.is_copper()).collect();
            let layer = if copper.len() == 1 {
                Some(copper[0])
            } else {
                None
            };
            (pt, layer)
        }
        Item::Graphic(g) => {
            let r = graphic_bbox(g);
            let pt = if r.is_empty() {
                Point::ZERO
            } else {
                Point::new((r.min.x + r.max.x) / 2, (r.min.y + r.max.y) / 2)
            };
            let layer = if g.layer.is_copper() {
                Some(g.layer)
            } else {
                None
            };
            (pt, layer)
        }
        Item::Text(t) => {
            let layer = if t.layer.is_copper() {
                Some(t.layer)
            } else {
                None
            };
            (t.at, layer)
        }
        _ => {
            let pt = match props::get(snap, id, "Position")
                .or_else(|_| props::get(snap, id, "Start"))
                .or_else(|_| props::get(snap, id, "Anchor_A"))
            {
                Ok(Value::Point(p)) => p,
                _ => Point::ZERO,
            };
            (pt, None)
        }
    }
}

fn item_net(item: &Item) -> Option<NetId> {
    match item {
        Item::Track(t) => Some(t.net),
        Item::Via(v) => Some(v.net),
        Item::Pad(p) => Some(p.net),
        Item::Zone(z) => Some(z.net),
        Item::Graphic(g) => Some(g.net),
        _ => None,
    }
}

fn geom_item_ref(id: ItemId) -> Option<GeomItemRef> {
    match id.kind {
        ItemKind::Track => Some(GeomItemRef::Track(id.index)),
        ItemKind::Via => Some(GeomItemRef::Via(id.index)),
        ItemKind::Pad => Some(GeomItemRef::Pad {
            fp: id.index,
            pad: id.sub,
        }),
        ItemKind::Zone => Some(GeomItemRef::ZoneFill {
            zone: id.index,
            fill: 0,
        }),
        ItemKind::Graphic => Some(GeomItemRef::Graphic(id.index)),
        _ => None,
    }
}

/// Build the detailed object information report for `target` (UUID, reference, or name).
pub fn build_report(engine: &mut Engine, target: &str, unit: LengthUnit) -> Result<String, String> {
    let snap = engine.snapshot().map_err(|e| e.0)?;
    let board = &snap.board;

    let item_ref = match resolve(board, target)? {
        Target::Object(r) => r,
        _ => {
            return Err(format!(
                "'{target}' is not a board object (give a UUID or reference such as U1 or U1.1)"
            ))
        }
    };

    let item_id = find_item_id(board, item_ref.kind, &item_ref.uuid)
        .ok_or_else(|| format!("no {} '{}'", item_ref.kind.name(), item_ref.uuid))?;
    let item = board
        .item(item_id)
        .ok_or_else(|| format!("no {} '{}'", item_ref.kind.name(), item_ref.uuid))?;

    let mut out = String::new();
    let label = item_label(board, &item, item_id);
    if label.is_empty() {
        let _ = writeln!(out, "Object: {} ({})", item_ref.kind.name(), item.uuid());
    } else {
        let _ = writeln!(
            out,
            "Object: {} {} ({})",
            item_ref.kind.name(),
            label,
            item.uuid()
        );
    }

    // 1. Property table sections (General, Geometry, Layers, Electrical, Manufacturing, Text).
    let descriptors = props::descriptors(item_ref.kind);
    let mut current_section: Option<&str> = None;
    for desc in &descriptors {
        let Ok(val) = props::get(&snap, item_id, desc.name) else {
            continue;
        };
        if current_section != Some(desc.section) {
            let _ = writeln!(out, "\n[{}]", desc.section);
            current_section = Some(desc.section);
        }
        let formatted = format_prop_value(board, desc.name, &val, unit);
        let _ = writeln!(out, "  {}: {formatted}", desc.title);
    }

    // 2. Rules section (resolved clearance + net rules where applicable).
    let resolved_clr = props::get(&snap, item_id, "Resolved_Clearance").ok();
    let single_net = item_net(&item);
    if resolved_clr.is_some() || single_net.is_some() {
        let _ = writeln!(out, "\n[Rules]");
        if let Some(Value::Length(clr)) = resolved_clr {
            let _ = writeln!(
                out,
                "  Resolved Clearance: {}",
                format_length_readout(clr, unit)
            );
        }
        if let Some(net_id) = single_net {
            let net_name = board.net_name(net_id);
            if !net_name.is_empty() {
                let _ = writeln!(
                    out,
                    "  Net Clearance: {}",
                    format_length_readout(board.net_clearance(net_id), unit)
                );
                let _ = writeln!(
                    out,
                    "  Net Track Width: {}",
                    format_length_readout(board.net_track_width(net_id), unit)
                );
            }
        }
    }

    // 3. Probe section (exact overlap with `query.probe` / tl `?p` / MCP `probe`).
    let (probe_pt, probe_layer) = probe_target(&snap, &item, item_id);
    if let Ok(probe_text) = engine.probe(probe_pt, probe_layer, 0) {
        let _ = writeln!(out, "\n[Probe]");
        for line in probe_text.lines() {
            let _ = writeln!(out, "  {line}");
        }
    }

    // 4. Net section (exact overlap with `query.net` / tl `?n` / MCP `net`).
    let mut net_names: BTreeSet<String> = BTreeSet::new();
    if let Some(net_id) = single_net {
        let name = board.net_name(net_id);
        if !name.is_empty() {
            net_names.insert(name.to_owned());
        }
    } else if let Item::Footprint(fp) = &item {
        for pad in &fp.pads {
            let name = board.net_name(pad.net);
            if !name.is_empty() {
                net_names.insert(name.to_owned());
            }
        }
    }
    let _ = writeln!(out, "\n[Net]");
    if net_names.is_empty() {
        let _ = writeln!(out, "  Net: (none)");
    } else {
        for name in &net_names {
            if let Ok(net_text) = engine.net(name) {
                for line in net_text.lines() {
                    let _ = writeln!(out, "  {line}");
                }
            }
        }
    }

    // 5. Connectivity section.
    let _ = writeln!(out, "\n[Connectivity]");
    if let Ok(conn) = engine.connectivity() {
        if let Some(gref) = geom_item_ref(item_id) {
            if let Ok(ix) = engine.item_index() {
                let idx = ix.copper();
                if let Some(pos) = idx.items.iter().position(|ci| ci.item == gref) {
                    let cluster_id = conn.cluster[pos];
                    let cluster_size = conn.cluster.iter().filter(|&&c| c == cluster_id).count();
                    let dangling = conn.dangling.binary_search(&(pos as u32)).is_ok();
                    let _ = writeln!(out, "  Connected cluster items: {cluster_size}");
                    let _ = writeln!(out, "  Dangling: {}", if dangling { "yes" } else { "no" });
                }
            }
            if let Some(net_id) = single_net {
                let unrouted = conn.ratsnest.iter().filter(|e| e.net == net_id).count();
                let _ = writeln!(out, "  Unrouted connections on net: {unrouted}");
            }
        } else if let Item::Footprint(fp) = &item {
            let pad_count = fp.pads.len();
            let unrouted: usize = conn
                .ratsnest
                .iter()
                .filter(|e| fp.pads.iter().any(|p| p.net == e.net && !board.net_name(p.net).is_empty()))
                .count();
            let _ = writeln!(out, "  Pads: {pad_count}");
            let _ = writeln!(out, "  Unrouted connections on footprint nets: {unrouted}");
        } else {
            let _ = writeln!(out, "  Non-copper item (no electrical connectivity)");
        }
    }

    Ok(out)
}

fn resolve_target_arg_or_selection(
    selection: &crate::selection::SelectionHandle,
    arg: Option<&str>,
    cmd: &str,
) -> Result<String, String> {
    if let Some(s) = arg.filter(|s| !s.trim().is_empty()) {
        return Ok(s.trim().to_owned());
    }
    let items = selection.items();
    let unique: Vec<&String> = {
        let mut seen = HashSet::new();
        items.iter().filter(|u| seen.insert(*u)).collect()
    };
    if unique.is_empty() {
        return Err(format!("{cmd}: no object selected"));
    }
    if unique.len() != 1 {
        return Err(format!(
            "{cmd}: select exactly 1 object (currently {})",
            unique.len()
        ));
    }
    Ok(unique[0].clone())
}

/// Register `inspect.report` and `inspect.report_copy`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let selection = r.selection();
    let units = r.units();

    let mut report_spec = CommandSpec::new("inspect.report", "Object Information Report");
    report_spec.description = "Show a detailed text report for the selected object covering geometry, layer, net, rule values and connectivity.".into();
    report_spec.keywords = vec![
        "inspect".into(),
        "report".into(),
        "object".into(),
        "info".into(),
        "properties".into(),
        "probe".into(),
        "connectivity".into(),
    ];
    report_spec.menu = Some("Tools/Inspect".into());
    report_spec.example = Some("inspect.report".into());
    report_spec.read_only = true;
    report_spec.params = vec![ParamSpec::optional_keep("item", ParamType::Text)
        .doc("Object UUID or reference (e.g. U1 or U1.1); defaults to the selected object.")];

    let sel_r = selection.clone();
    let units_r = units.clone();
    r.register(
        report_spec,
        Box::new(move |e: &mut Engine, p| {
            let target = match resolve_target_arg_or_selection(&sel_r, p.str("item"), "inspect.report") {
                Ok(t) => t,
                Err(err) => return Reply::error(err),
            };
            match build_report(e, &target, units_r.get().unit) {
                Ok(text) => Reply::text(text),
                Err(err) => Reply::error(format!("inspect.report: {err}")),
            }
        }),
    )?;

    let mut copy_spec =
        CommandSpec::new("inspect.report_copy", "Copy Object Information Report");
    copy_spec.description =
        "Copy the detailed text report for the selected object to the clipboard as text.".into();
    copy_spec.keywords = vec![
        "inspect".into(),
        "report".into(),
        "copy".into(),
        "clipboard".into(),
        "object".into(),
        "info".into(),
    ];
    copy_spec.menu = Some("Tools/Inspect".into());
    copy_spec.example = Some("inspect.report_copy".into());
    copy_spec.read_only = true;
    copy_spec.params = vec![ParamSpec::optional_keep("item", ParamType::Text)
        .doc("Object UUID or reference (e.g. U1 or U1.1); defaults to the selected object.")];

    r.register(
        copy_spec,
        Box::new(move |e: &mut Engine, p| {
            let target =
                match resolve_target_arg_or_selection(&selection, p.str("item"), "inspect.report_copy") {
                    Ok(t) => t,
                    Err(err) => return Reply::error(err),
                };
            match build_report(e, &target, units.get().unit) {
                Ok(text) => Reply::text(text),
                Err(err) => Reply::error(format!("inspect.report_copy: {err}")),
            }
        }),
    )?;

    let view_obj = r.view();
    let appearance_obj = r.appearance();
    let filter_obj = r.select_filter();
    let mut under_cursor_spec = CommandSpec::new("inspect.under_cursor", "Objects Under Cursor");
    under_cursor_spec.description =
        "Open a pop-up listing all objects under the cursor with select, zoom and inspect actions."
            .into();
    under_cursor_spec.keywords = vec![
        "inspect".into(),
        "cursor".into(),
        "objects".into(),
        "under".into(),
        "popup".into(),
    ];
    under_cursor_spec.menu = Some("Tools/Inspect".into());
    under_cursor_spec.example = Some("inspect.under_cursor".into());
    under_cursor_spec.read_only = true;
    under_cursor_spec.params = vec![
        ParamSpec::optional_keep("x", ParamType::Length)
            .unit("mm")
            .doc("Optional board X coordinate (defaults to cursor)."),
        ParamSpec::optional_keep("y", ParamType::Length)
            .unit("mm")
            .doc("Optional board Y coordinate (defaults to cursor)."),
    ];
    r.register(
        under_cursor_spec,
        Box::new(move |e: &mut Engine, p| {
            let point = match (p.length("x"), p.length("y")) {
                (Some(x), Some(y)) => Point::new(x, y),
                (None, None) => view_obj
                    .kbd_cursor()
                    .unwrap_or_else(|| view_obj.state().center),
                _ => {
                    return Reply::error(
                        "inspect.under_cursor: provide both x and y or omit both",
                    );
                }
            };
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(format!("inspect.under_cursor: {}", err.0)),
            };
            let candidates = crate::pick::pick(
                point,
                500_000,
                &filter_obj.get(),
                &appearance_obj.get(),
                &snap,
            );
            if candidates.is_empty() {
                Reply::text("no objects under cursor")
            } else {
                let ids: Vec<&str> = candidates.iter().map(|c| c.uuid.as_str()).collect();
                Reply::text(format!(
                    "{} objects under cursor: {}",
                    candidates.len(),
                    ids.join(", ")
                ))
            }
        }),
    )?;

    let view_drc = r.view();
    let mut drc_under_cursor_spec =
        CommandSpec::new("drc.under_cursor", "Violations Under Cursor");
    drc_under_cursor_spec.description =
        "Open a pop-up listing all rule violations under the cursor with select, zoom and inspect actions."
            .into();
    drc_under_cursor_spec.keywords = vec![
        "drc".into(),
        "violation".into(),
        "cursor".into(),
        "under".into(),
        "popup".into(),
    ];
    drc_under_cursor_spec.menu = Some("Tools/Inspect".into());
    drc_under_cursor_spec.example = Some("drc.under_cursor".into());
    drc_under_cursor_spec.read_only = true;
    drc_under_cursor_spec.params = vec![
        ParamSpec::optional_keep("x", ParamType::Length)
            .unit("mm")
            .doc("Optional board X coordinate (defaults to cursor)."),
        ParamSpec::optional_keep("y", ParamType::Length)
            .unit("mm")
            .doc("Optional board Y coordinate (defaults to cursor)."),
    ];
    r.register(
        drc_under_cursor_spec,
        Box::new(move |e: &mut Engine, p| {
            let point = match (p.length("x"), p.length("y")) {
                (Some(x), Some(y)) => Point::new(x, y),
                (None, None) => view_drc
                    .kbd_cursor()
                    .unwrap_or_else(|| view_drc.state().center),
                _ => {
                    return Reply::error("drc.under_cursor: provide both x and y or omit both");
                }
            };
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(format!("drc.under_cursor: {}", err.0)),
            };
            let region = ticad_model::Rect::from_points(point, point).inflate(500_000);
            let markers = crate::overlays::markers::collect_markers(&snap);
            let matching: Vec<String> = markers
                .iter()
                .filter(|m| m.in_region(&region))
                .map(|m| m.key.to_string())
                .collect();
            if matching.is_empty() {
                Reply::text("no violations under cursor")
            } else {
                Reply::text(format!(
                    "{} violations under cursor: {}",
                    matching.len(),
                    matching.join(", ")
                ))
            }
        }),
    )?;

    for (id, title, desc, kw, forward) in [
        (
            "drc.next",
            "Next Violation",
            "Step to the next DRC violation in the violation browser order, wrapping at the end.",
            vec!["drc", "violation", "next", "step", "navigate"],
            true,
        ),
        (
            "drc.prev",
            "Previous Violation",
            "Step to the previous DRC violation in the violation browser order, wrapping at the start.",
            vec!["drc", "violation", "previous", "prev", "step", "navigate"],
            false,
        ),
    ] {
        let mut spec = CommandSpec::new(id, title);
        spec.description = desc.into();
        spec.keywords = kw.into_iter().map(str::to_owned).collect();
        spec.menu = Some("Tools/Inspect".into());
        spec.example = Some(id.into());
        spec.read_only = true;
        let nav = r.violation_nav();
        let sel = r.selection();
        let view = r.view();
        r.register(
            spec,
            Box::new(move |e: &mut Engine, _p| {
                let snap = match e.snapshot() {
                    Ok(s) => s,
                    Err(err) => return Reply::error(format!("{id}: {}", err.0)),
                };
                let rows = nav.rows_for(snap.rev).unwrap_or_else(|| {
                    use crate::violation_view::{
                        effective_row_severity, SnapshotViolationSource, ViolationSource,
                    };
                    SnapshotViolationSource
                        .violations(&snap)
                        .into_iter()
                        .filter(|row| effective_row_severity(row, &snap.board).is_some())
                        .collect()
                });
                crate::violation_view::step_violation(&rows, &sel, &view, &snap, forward)
            }),
        )?;
    }

    let units_c = r.units();
    let mut courtyards_spec = CommandSpec::new("inspect.courtyards", "Courtyard Problems Report");
    courtyards_spec.description = "List the footprints with no courtyard and those whose courtyard is not closed or crosses itself.".into();
    courtyards_spec.keywords = vec!["inspect".into(), "courtyard".into(), "missing".into(), "malformed".into(), "report".into(), "footprint".into()];
    courtyards_spec.menu = Some("Tools/Inspect".into());
    courtyards_spec.example = Some("inspect.courtyards".into());
    courtyards_spec.read_only = true;
    r.register(
        courtyards_spec,
        Box::new(move |e: &mut Engine, _p| match e.snapshot() {
            Ok(snap) => Reply::text(courtyards_report(&snap.board, units_c.get().unit)),
            Err(err) => Reply::error(format!("inspect.courtyards: {}", err.0)),
        }),
    )?;

    Ok(())
}

/// The `inspect.courtyards` report (REQ_BRD_204): a count line, then one line per problem with
/// the footprint's reference, the kind (`missing_courtyard` or `malformed_courtyard`), the layer,
/// what is wrong and where. Missing courtyards are listed whatever severity the check has.
pub fn courtyards_report(b: &Board, unit: LengthUnit) -> String {
    use ticad_drc::checks::courtyard_valid::{courtyard_issues, MISSING};
    let issues = courtyard_issues(b);
    let missing = issues.iter().filter(|i| i.kind() == MISSING).count();
    let mut out = format!("courtyards: {missing} missing, {} malformed", issues.len() - missing);
    for i in &issues {
        let p = i.pos(b);
        let layer = i.layer().map_or("-".to_owned(), |l| l.name());
        let _ = write!(
            out,
            "\n{}\t{}\t{}\t{}\tat ({}, {})",
            b.footprints[i.footprint].reference,
            i.kind(),
            layer,
            i.text(),
            format_length_readout(p.x, unit),
            format_length_readout(p.y, unit)
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uig_124_to_126_formatting() {
        assert_eq!(format_length_readout(250_000, LengthUnit::Mm), "0.2500 mm");
        assert_eq!(format_length_readout(203_200, LengthUnit::Mil), "8.00 mil");
        assert_eq!(format_length_readout(25_400_000, LengthUnit::In), "1.00000 in");
        assert_eq!(format_length_readout(35_000, LengthUnit::Um), "35.0 µm");
        assert_eq!(format_angle_readout(90.0), "90.0°");
        assert_eq!(format_angle_readout(-0.0), "0.0°");
        assert_eq!(
            format_size_readout(50_000_000, 30_000_000, LengthUnit::Mm),
            "50.0000 × 30.0000 mm"
        );
    }
}
