//! Track and via cleanup command: `route.cleanup` (T3.015, REQ_RTE_095, REQ_RTE_096).

use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::lock::describe_item;
use ticad_core::Op;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_route::edit::cleanup::{
    cleanup_with_report, CleanupOptions, CleanupScope,
};

fn resolve_uuids(sel: &SelectionHandle, raw_target: &str) -> Vec<String> {
    let tokens: Vec<String> = raw_target
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if tokens.is_empty() {
        sel.items()
    } else {
        tokens
    }
}

fn run_cleanup(e: &mut Engine, sel: &SelectionHandle, p: &Params) -> Reply {
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(err.0),
    };

    if let Some(expected_rev) = p.int("expected_rev")
        && expected_rev >= 0
        && snap.rev != expected_rev as u64
    {
        return Reply::error(format!(
            "route.cleanup: board changed since preview (expected rev {expected_rev}, current rev {})",
            snap.rev
        ));
    }

    let scope_raw = p.str("scope").unwrap_or("board").trim().to_ascii_lowercase();
    let target = p.str("target").unwrap_or("").trim();
    let preview = p.bool("preview").unwrap_or(false);

    let scope = match scope_raw.as_str() {
        "" | "board" => CleanupScope::Board,
        "net" => {
            if target.is_empty() {
                return Reply::error("route.cleanup: net name is required");
            }
            let Some(net_id) = snap.board.net(target) else {
                return Reply::error(format!("route.cleanup: no net '{target}'"));
            };
            CleanupScope::Net(net_id)
        }
        "net_class" | "netclass" => {
            if target.is_empty() {
                return Reply::error("route.cleanup: net class name is required");
            }
            if !snap.board.rules.netclasses().iter().any(|nc| nc.name == target) {
                return Reply::error(format!("route.cleanup: no net class '{target}'"));
            }
            CleanupScope::NetClass(target.to_owned())
        }
        "layer" => {
            if target.is_empty() {
                return Reply::error("route.cleanup: layer name is required");
            }
            let Some(layer_id) = snap.board.layer_by_name(target) else {
                return Reply::error(format!("route.cleanup: unknown layer '{target}'"));
            };
            CleanupScope::Layer(layer_id)
        }
        "selection" => {
            let uuids = resolve_uuids(sel, target);
            CleanupScope::Selection(uuids)
        }
        other => {
            return Reply::error(format!(
                "route.cleanup: unknown scope '{other}' (expected board, net, net_class, layer, or selection)"
            ));
        }
    };

    let opts = CleanupOptions {
        remove_single_layer_vias: p.bool("single_layer_vias").unwrap_or(true),
        remove_dangling_tracks: p.bool("dangling_tracks").unwrap_or(true),
        remove_tracks_inside_pads: p.bool("tracks_inside_pads").unwrap_or(true),
        remove_duplicate_and_zero_length: p.bool("duplicates_and_zero").unwrap_or(true),
        merge_collinear: p.bool("collinear").unwrap_or(true),
        remove_shorting_tracks: p.bool("shorting_tracks").unwrap_or(true),
    };

    let report = cleanup_with_report(&snap, &scope, &opts);

    // What stays because it is locked or mechanically owned: said by the preview and the run.
    let mut kept = String::new();
    if !report.skipped_locked.is_empty() {
        kept.push_str(&format!(
            "; skipped {} locked item(s): {}",
            report.skipped_locked.len(),
            report.skipped_locked.join(", ")
        ));
    }
    if !report.skipped_owned.is_empty() {
        let names: Vec<String> =
            report.skipped_owned.iter().map(|u| describe_item(&snap.board, None, u)).collect();
        kept.push_str(&format!("; mechanically owned and left: {}", names.join(", ")));
    }

    if preview {
        let mut lines = Vec::with_capacity(report.items.len() + 1);
        lines.push(format!("cleanup preview: {} item(s){kept}", report.items.len()));
        for item in &report.items {
            lines.push(format!(
                "{} {} [{}] ({}, {}): {}",
                item.kind.label(),
                item.uuid,
                item.reason.label(),
                item.net,
                item.layer,
                item.summary,
            ));
        }
        return Reply::text(lines.join("\n"));
    }

    let n_tracks = report
        .ops
        .iter()
        .filter(|op| matches!(op, Op::RemoveTrack { .. }))
        .count();
    let n_vias = report
        .ops
        .iter()
        .filter(|op| matches!(op, Op::RemoveVia { .. }))
        .count();
    let n_merged = report
        .ops
        .iter()
        .filter(|op| matches!(op, Op::AddTrack(_)))
        .count();

    if !report.ops.is_empty()
        && let Err(err) = e.apply(report.ops)
    {
        return Reply::error(err.0);
    }

    let mut msg = format!("cleaned up {n_tracks} track(s) and {n_vias} via(s)");
    if n_merged > 0 {
        msg.push_str(&format!(" ({n_merged} merged segment(s))"));
    }
    msg.push_str(&kept);
    Reply::text(msg)
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel = r.selection();
    let mut s = CommandSpec::new("route.cleanup", "Clean Up Routing");
    s.description = "Remove redundant vias, dangling tracks, tracks inside pads, duplicates, collinear segments, and shorts.".into();
    s.keywords = vec![
        "route".into(),
        "cleanup".into(),
        "clean".into(),
        "via".into(),
        "dangling".into(),
        "redundant".into(),
        "prune".into(),
    ];
    s.menu = Some("Route/Clean Up Routing".into());
    s.mcp_name = Some("route_cleanup".into());
    s.example = Some("route.cleanup board".into());
    s.params = vec![
        ParamSpec::optional("scope", ParamType::Text, Value::Text("board".into()))
            .doc("Cleanup scope: \"board\", \"net\", \"net_class\", \"layer\", or \"selection\"."),
        ParamSpec::optional("target", ParamType::Text, Value::Text(String::new()))
            .doc("Target for the scope: net name, net class name, layer name, or item UUIDs."),
        ParamSpec::optional("preview", ParamType::Bool, Value::Bool(false))
            .doc("When true, list items to remove without committing changes."),
        ParamSpec::optional("single_layer_vias", ParamType::Bool, Value::Bool(true))
            .doc("Remove vias joining copper on one layer only."),
        ParamSpec::optional("dangling_tracks", ParamType::Bool, Value::Bool(true))
            .doc("Remove tracks with an unconnected endpoint."),
        ParamSpec::optional("tracks_inside_pads", ParamType::Bool, Value::Bool(true))
            .doc("Remove tracks lying wholly inside a pad."),
        ParamSpec::optional("duplicates_and_zero", ParamType::Bool, Value::Bool(true))
            .doc("Remove duplicate and zero-length track segments."),
        ParamSpec::optional("collinear", ParamType::Bool, Value::Bool(true))
            .doc("Merge collinear track segments."),
        ParamSpec::optional("shorting_tracks", ParamType::Bool, Value::Bool(true))
            .doc("Remove tracks shorting different nets."),
        ParamSpec::optional("expected_rev", ParamType::Int, Value::Int(-1))
            .doc("Expected board revision from preview; fails if the board changed."),
    ];
    r.register(s, Box::new(move |e, p| run_cleanup(e, &sel, p)))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use ticad_core::{new_uuid, Op};
    use ticad_engine::command::{Params, Value};
    use ticad_engine::Engine;
    use ticad_model::board::{Track, TrackGeom, Via};
    use ticad_model::{LayerId, NetId, Nm, Point, UnusedLayers};

    use crate::commands::registry;

    const MM: Nm = 1_000_000;

    fn seg(a: Point, b: Point, layer: LayerId, net: NetId) -> Track {
        Track {
            geom: TrackGeom::Segment { a, b },
            width: 250_000,
            layer,
            net,
            locked: false,
            uuid: new_uuid(),
        }
    }

    fn via_at(pos: Point, net: NetId) -> Via {
        Via {
            pos,
            size: 600_000,
            drill: 300_000,
            layers: (LayerId::F_CU, LayerId::B_CU),
            net,
            locked: false,
            unused: UnusedLayers::default(),
            padstack: Default::default(),
            uuid: new_uuid(),
            drill_info: Default::default(),
        }
    }

    #[test]
    fn command_preview_matches_apply_including_collinear() {
        let mut engine = Engine::new();
        let reg = registry();
        let dir = std::env::temp_dir().join(format!("ticad-cleanup-cmd-{}", new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("board.kicad_pcb");
        let r_new = reg.invoke(
            &mut engine,
            "board.new",
            Params::new().text("path", path.to_string_lossy().as_ref()),
        );
        assert!(!r_new.is_error, "board.new failed: {}", r_new.text);

        let sig = NetId(0);

        // Anchor endpoints at (0,0) and (20mm,0) with two-layer vias + B.Cu return track
        // so the F.Cu collinear pair is valid copper that merges without being dangling.
        let v_a = via_at(Point::new(0, 0), sig);
        let v_b = via_at(Point::new(20 * MM, 0), sig);
        let t_back = seg(Point::new(0, 0), Point::new(20 * MM, 0), LayerId::B_CU, sig);

        // Collinear pair on F.Cu
        let t1 = seg(Point::new(0, 0), Point::new(10 * MM, 0), LayerId::F_CU, sig);
        let t2 = seg(Point::new(10 * MM, 0), Point::new(20 * MM, 0), LayerId::F_CU, sig);
        // Dangling stub + single-layer via
        let t_dang = seg(Point::new(0, 0), Point::new(0, 5 * MM), LayerId::F_CU, sig);
        let v_single = via_at(Point::new(0, 5 * MM), sig);

        let expected_rm: HashSet<String> = [
            t1.uuid.clone(),
            t2.uuid.clone(),
            t_dang.uuid.clone(),
            v_single.uuid.clone(),
        ]
        .into_iter()
        .collect();

        let ops = vec![
            Op::AddVia(v_a),
            Op::AddVia(v_b),
            Op::AddTrack(t_back),
            Op::AddTrack(t1),
            Op::AddTrack(t2),
            Op::AddTrack(t_dang),
            Op::AddVia(v_single),
        ];
        engine.apply(ops).unwrap();

        let snap_before = engine.snapshot().unwrap();
        let preview_reply = reg.invoke(
            &mut engine,
            "route.cleanup",
            Params::new().with("preview", Value::Bool(true)),
        );
        assert!(!preview_reply.is_error, "{}", preview_reply.text);
        assert_eq!(engine.snapshot().unwrap().rev, snap_before.rev);

        let preview_uuids: HashSet<String> = preview_reply
            .text
            .lines()
            .skip(1)
            .filter_map(|line| line.split_whitespace().nth(1).map(str::to_owned))
            .collect();
        assert_eq!(preview_uuids, expected_rm);

        // Stale expected_rev must be rejected.
        let stale_reply = reg.invoke(
            &mut engine,
            "route.cleanup",
            Params::new().with("expected_rev", Value::Int((snap_before.rev + 99) as i64)),
        );
        assert!(stale_reply.is_error);
        assert_eq!(engine.snapshot().unwrap().rev, snap_before.rev);

        // Apply with matching expected_rev.
        let apply_reply = reg.invoke(
            &mut engine,
            "route.cleanup",
            Params::new().with("expected_rev", Value::Int(snap_before.rev as i64)),
        );
        assert!(!apply_reply.is_error, "{}", apply_reply.text);

        let snap_after = engine.snapshot().unwrap();
        for uuid in &preview_uuids {
            assert!(
                !snap_after.board.tracks.iter().any(|t| &t.uuid == uuid)
                    && !snap_after.board.vias.iter().any(|v| &v.uuid == uuid),
                "previewed uuid {uuid} must be removed after apply"
            );
        }
        assert_eq!(
            snap_after.board.tracks.len(),
            2,
            "expected B.Cu return track + 1 merged F.Cu track"
        );
        assert_eq!(snap_after.board.vias.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn command_selection_empty_returns_zero_items_without_error() {
        let mut engine = Engine::new();
        let reg = registry();
        let dir = std::env::temp_dir().join(format!("ticad-cleanup-sel-{}", new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("board.kicad_pcb");
        let r_new = reg.invoke(
            &mut engine,
            "board.new",
            Params::new().text("path", path.to_string_lossy().as_ref()),
        );
        assert!(!r_new.is_error, "board.new failed: {}", r_new.text);

        let r_prev = reg.invoke(
            &mut engine,
            "route.cleanup",
            Params::new()
                .text("scope", "selection")
                .with("preview", Value::Bool(true)),
        );
        assert!(!r_prev.is_error, "{}", r_prev.text);
        assert!(r_prev.text.contains("0 item(s)"));

        let r_apply = reg.invoke(
            &mut engine,
            "route.cleanup",
            Params::new().text("scope", "selection"),
        );
        assert!(!r_apply.is_error, "{}", r_apply.text);
        assert!(r_apply.text.contains("0 track(s) and 0 via(s)"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
