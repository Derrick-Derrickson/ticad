//! Unplaced component list, pick-to-cursor, and find-by-reference commands:
//! `place.unplaced`, `place.pick`, `place.find`
//! (T2.550, REQ_BRD_086, REQ_BRD_087).

use super::lib_recent::noting_placed;
use crate::tools::place::{
    is_unplaced_on_board, unplaced_components, PlaceAttachHandle, PlaceAttachRequest,
};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Params;
use ticad_engine::eco::ChangeKind;
use ticad_engine::{Engine, EngineError, Reply};
use ticad_model::numeric::LengthUnit;
use ticad_model::units::{Nm, Point};
use ticad_model::Board;

fn nm_to_mm(nm: Nm) -> f64 {
    nm as f64 / 1_000_000.0
}

fn mm_to_nm(mm: f64) -> Nm {
    (mm * 1_000_000.0).round() as Nm
}

fn parse_optional_target(
    cmd: &str,
    board: &Board,
    p: &Params,
    fallback: Option<Point>,
) -> Result<Option<Point>, EngineError> {
    let has_x = p.length("x").is_some();
    let has_y = p.length("y").is_some();
    if let Some(at_raw) = p.str("at").map(str::trim).filter(|s| !s.is_empty()) {
        if has_x || has_y {
            return Err(EngineError(format!(
                "{cmd}: pass either 'at' or 'x'/'y', not both"
            )));
        }
        let (ax, ay) = crate::guides::parse_typed_point_mm(board, at_raw, LengthUnit::Mm)
            .map_err(EngineError)?;
        return Ok(Some(Point::new(mm_to_nm(ax), mm_to_nm(ay))));
    }
    if has_x || has_y {
        let base = fallback.unwrap_or(Point::ZERO);
        let x = p.length("x").unwrap_or(base.x);
        let y = p.length("y").unwrap_or(base.y);
        return Ok(Some(Point::new(x, y)));
    }
    Ok(None)
}

fn has_pending_addition(e: &Engine, reference: &str) -> bool {
    e.pending_eco.as_ref().is_some_and(|eco| {
        eco.changes.iter().any(|c| {
            c.included
                && matches!(
                    &c.kind,
                    ChangeKind::AddFootprint { reference: r, .. } if r == reference
                )
        })
    })
}

fn finish_attach(
    reference: &str,
    uuid: String,
    selection: &crate::selection::SelectionHandle,
    view: &crate::view_zoom::ViewHandle,
    place_attach: &PlaceAttachHandle,
    msg: String,
) -> Reply {
    selection.replace([uuid.clone()]);
    let cursor = view.board_cursor();
    place_attach.set(PlaceAttachRequest {
        uuid,
        reference: reference.to_owned(),
        cursor,
    });
    view.set_status_message(&msg);
    Reply::text(msg)
}

fn fail_status(view: &crate::view_zoom::ViewHandle, msg: impl Into<String>) -> Reply {
    let msg = msg.into();
    view.set_status_message(&msg);
    Reply::error(msg)
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    // place.unplaced
    let mut s = CommandSpec::new("place.unplaced", "List Unplaced Components");
    s.description =
        "List components not yet placed on the board and footprint additions from a pending netlist plan."
            .into();
    s.keywords = vec![
        "place".into(),
        "unplaced".into(),
        "list".into(),
        "netlist".into(),
        "eco".into(),
    ];
    s.menu = Some("Place/Unplaced Components".into());
    s.mcp_name = Some("place_unplaced".into());
    s.read_only = true;
    s.example = Some("place.unplaced".into());
    r.register(
        s,
        Box::new(|e, _p| {
            let board = match e.board() {
                Ok(b) => b,
                Err(err) => return Reply::error(err.0),
            };
            let entries = unplaced_components(board, e.pending_eco.as_deref());
            if entries.is_empty() {
                return Reply::text("no unplaced components");
            }
            let lines: Vec<String> = entries
                .iter()
                .map(|entry| {
                    format!(
                        "{}\t{}\t{}\t{}\t{}",
                        entry.reference,
                        entry.value,
                        entry.footprint,
                        entry.sheet,
                        entry.reason.label()
                    )
                })
                .collect();
            Reply::text(lines.join("\n"))
        }),
    )?;

    // place.pick
    let sel_pick = r.selection();
    let view_pick = r.view();
    let attach_pick = r.place_attach();
    let user_pick = r.user_libraries();
    let prefs_pick = r.prefs();
    let mut s = CommandSpec::new("place.pick", "Pick Unplaced Component");
    s.description =
        "Attach an unplaced component or pending netlist addition to the cursor in the move tool."
            .into();
    s.keywords = vec![
        "place".into(),
        "pick".into(),
        "unplaced".into(),
        "component".into(),
        "move".into(),
    ];
    s.menu = Some("Place/Pick Unplaced Component".into());
    s.mcp_name = Some("place_pick".into());
    s.example = Some("place.pick R1".into());
    s.params = vec![
        ParamSpec::required("reference", ParamType::Text)
            .doc("Reference designator of the unplaced component or pending netlist addition."),
        ParamSpec::optional_keep("x", ParamType::Length)
            .unit("mm")
            .doc("Optional target X coordinate in mm (places without a pointer)."),
        ParamSpec::optional_keep("y", ParamType::Length)
            .unit("mm")
            .doc("Optional target Y coordinate in mm (places without a pointer)."),
        ParamSpec::optional_keep("at", ParamType::Text)
            .doc("Optional target point 'X,Y' or 'ref:NAME' (places without a pointer)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let reference = p.str("reference").unwrap_or("").trim();
            if reference.is_empty() {
                return fail_status(&view_pick, "place.pick: component reference is required");
            }

            if has_pending_addition(e, reference) {
                let target = {
                    let board = match e.board() {
                        Ok(b) => b,
                        Err(err) => return fail_status(&view_pick, err.0),
                    };
                    match parse_optional_target("place.pick", board, p, None) {
                        Ok(t) => t,
                        Err(err) => return fail_status(&view_pick, err.0),
                    }
                };
                let placed = noting_placed(&user_pick, &prefs_pick, e, |e| e.apply_pending_footprint(reference, target));
                let uuid = match placed {
                    Ok(u) => u,
                    Err(err) => return fail_status(&view_pick, err.0),
                };
                if let Some(pt) = target {
                    sel_pick.replace([uuid]);
                    view_pick.set_board_cursor(Some(pt));
                    let msg = format!("placed {reference}");
                    view_pick.set_status_message(&msg);
                    return Reply::text(msg);
                }
                return finish_attach(
                    reference,
                    uuid,
                    &sel_pick,
                    &view_pick,
                    &attach_pick,
                    format!("attached {reference} to cursor"),
                );
            }

            let (uuid, fp_pos, unplaced) = {
                let board = match e.board() {
                    Ok(b) => b,
                    Err(err) => return fail_status(&view_pick, err.0),
                };
                let Some(fp) = board.footprint(reference) else {
                    return fail_status(
                        &view_pick,
                        format!("unknown component reference '{reference}'"),
                    );
                };
                (fp.uuid.clone(), fp.pos, is_unplaced_on_board(board, fp))
            };
            if !unplaced {
                return fail_status(
                    &view_pick,
                    format!("component '{reference}' is already placed on the board; use place.find"),
                );
            }
            let target = {
                let board = match e.board() {
                    Ok(b) => b,
                    Err(err) => return fail_status(&view_pick, err.0),
                };
                match parse_optional_target("place.pick", board, p, Some(fp_pos)) {
                    Ok(t) => t,
                    Err(err) => return fail_status(&view_pick, err.0),
                }
            };
            if let Some(pt) = target {
                if let Err(err) = e.place(
                    reference,
                    Some(nm_to_mm(pt.x)),
                    Some(nm_to_mm(pt.y)),
                    None,
                ) {
                    return fail_status(&view_pick, err.0);
                }
                sel_pick.replace([uuid]);
                view_pick.set_board_cursor(Some(pt));
                let msg = format!("placed {reference}");
                view_pick.set_status_message(&msg);
                return Reply::text(msg);
            }
            finish_attach(
                reference,
                uuid,
                &sel_pick,
                &view_pick,
                &attach_pick,
                format!("attached {reference} to cursor"),
            )
        }),
    )?;

    // place.find
    let sel_find = r.selection();
    let view_find = r.view();
    let attach_find = r.place_attach();
    let mut s = CommandSpec::new("place.find", "Find and Move Component");
    s.description =
        "Find a placed component by reference designator and attach it to the cursor at the target position."
            .into();
    s.keywords = vec![
        "place".into(),
        "find".into(),
        "reference".into(),
        "move".into(),
        "component".into(),
    ];
    s.menu = Some("Place/Find Component…".into());
    s.mcp_name = Some("place_find".into());
    s.example = Some("place.find U1".into());
    s.params = vec![
        ParamSpec::required("reference", ParamType::Text)
            .doc("Reference designator of the component to find (e.g. \"U1\")."),
        ParamSpec::optional_keep("x", ParamType::Length)
            .unit("mm")
            .doc("Optional target/cursor X coordinate in mm (places without a pointer)."),
        ParamSpec::optional_keep("y", ParamType::Length)
            .unit("mm")
            .doc("Optional target/cursor Y coordinate in mm (places without a pointer)."),
        ParamSpec::optional_keep("at", ParamType::Text)
            .doc("Optional target/cursor point 'X,Y' or 'ref:NAME' (places without a pointer)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let reference = p.str("reference").unwrap_or("").trim();
            if reference.is_empty() {
                return fail_status(&view_find, "place.find: component reference is required");
            }
            let (uuid, fp_pos) = {
                let board = match e.board() {
                    Ok(b) => b,
                    Err(err) => return fail_status(&view_find, err.0),
                };
                let Some(fp) = board.footprint(reference) else {
                    return fail_status(
                        &view_find,
                        format!("component '{reference}' not found"),
                    );
                };
                (fp.uuid.clone(), fp.pos)
            };
            let target = {
                let board = match e.board() {
                    Ok(b) => b,
                    Err(err) => return fail_status(&view_find, err.0),
                };
                match parse_optional_target("place.find", board, p, Some(fp_pos)) {
                    Ok(t) => t,
                    Err(err) => return fail_status(&view_find, err.0),
                }
            };
            if let Some(pt) = target {
                if let Err(err) = e.place(
                    reference,
                    Some(nm_to_mm(pt.x)),
                    Some(nm_to_mm(pt.y)),
                    None,
                ) {
                    return fail_status(&view_find, err.0);
                }
                sel_find.replace([uuid]);
                view_find.set_board_cursor(Some(pt));
                let msg = format!("moved {reference} to cursor");
                view_find.set_status_message(&msg);
                return Reply::text(msg);
            }
            finish_attach(
                reference,
                uuid,
                &sel_find,
                &view_find,
                &attach_find,
                format!("found {reference}; attached to cursor"),
            )
        }),
    )?;

    Ok(())
}
