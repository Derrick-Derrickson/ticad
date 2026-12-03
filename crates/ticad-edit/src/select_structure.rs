//! Structure-based selection commands (`select.footprint_items`, `select.group`,
//! `select.block`, `select.sheet`, `select.component_class`) for REQ_UI_119,
//! REQ_BRD_129, REQ_BRD_130, and REQ_BRD_131 (ARCH_UI_008).

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::select_filter::{filter_uuids, SelectFilterHandle};
use crate::selection::SelectionHandle;
use std::collections::HashSet;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::board::{Board, Footprint};

fn dedup_preserve_order(items: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::with_capacity(items.len());
    items
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect()
}

/// Normalize a schematic sheet/block path to `/.../` (with `"/"` for the root sheet).
fn normalize_sheet_path(name: &str) -> String {
    let trimmed = name.trim().trim_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        format!("/{trimmed}/")
    }
}

fn footprint_of_uuid<'a>(board: &'a Board, uuid: &str) -> Option<&'a Footprint> {
    board.footprints.iter().find(|fp| {
        fp.uuid == uuid
            || fp.pads.iter().any(|p| p.uuid == uuid)
            || fp.graphics.iter().any(|g| g.uuid == uuid)
            || fp.barcodes.iter().any(|bc| bc.uuid == uuid)
            || fp.zones.iter().any(|z| z.uuid == uuid)
    })
}

fn collect_footprint_items(fp: &Footprint, out: &mut Vec<String>) {
    out.push(fp.uuid.clone());
    out.extend(fp.pads.iter().map(|p| p.uuid.clone()));
    out.extend(fp.graphics.iter().map(|g| g.uuid.clone()));
    out.extend(fp.barcodes.iter().map(|bc| bc.uuid.clone()));
    out.extend(fp.zones.iter().map(|z| z.uuid.clone()));
}

fn apply_filtered_selection(
    board: &Board,
    selection: &SelectionHandle,
    filter: &SelectFilterHandle,
    uuids: Vec<String>,
) -> Reply {
    let items = filter_uuids(board, &filter.get(), dedup_preserve_order(uuids));
    let count = items.len();
    selection.replace(items);
    Reply::text(format!("selected {count} item(s)"))
}

fn run_select_footprint_items(
    e: &mut Engine,
    p: &Params,
    selection: &SelectionHandle,
    filter: &SelectFilterHandle,
) -> Reply {
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(format!("select.footprint_items: {}", err.0)),
    };
    let mut footprints: Vec<&Footprint> = Vec::new();
    if let Some(arg) = p.str("footprint").map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(fp) = snap.board.footprints.iter().find(|f| f.uuid == arg) {
            footprints.push(fp);
        } else {
            footprints.extend(snap.board.footprints.iter().filter(|f| f.reference == arg));
        }
        if footprints.is_empty() {
            return Reply::error(format!("select.footprint_items: unknown footprint '{arg}'"));
        }
    } else {
        let current = selection.items();
        if current.is_empty() {
            return Reply::error("select.footprint_items: nothing selected");
        }
        for id in &current {
            if let Some(fp) = footprint_of_uuid(&snap.board, id) {
                footprints.push(fp);
            }
        }
        if footprints.is_empty() {
            return Reply::error("select.footprint_items: selection has no footprint");
        }
    }

    let mut out = Vec::new();
    for fp in footprints {
        collect_footprint_items(fp, &mut out);
    }
    apply_filtered_selection(&snap.board, selection, filter, out)
}

fn run_select_group(
    e: &mut Engine,
    p: &Params,
    selection: &SelectionHandle,
    filter: &SelectFilterHandle,
) -> Reply {
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(format!("select.group: {}", err.0)),
    };
    let mut groups: Vec<usize> = Vec::new();
    if let Some(arg) = p.str("group").map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(idx) = snap.board.group_index_of_uuid(arg) {
            groups.push(idx);
        } else {
            groups.extend(
                snap.board
                    .groups
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| g.name == arg)
                    .map(|(i, _)| i),
            );
        }
        if groups.is_empty() {
            return Reply::error(format!("select.group: unknown group '{arg}'"));
        }
    } else {
        let current = selection.items();
        if current.is_empty() {
            return Reply::error("select.group: nothing selected");
        }
        for id in &current {
            if let Some(idx) = snap
                .board
                .group_index_of_uuid(id)
                .or_else(|| snap.board.group_of_uuid(id))
            {
                groups.push(idx);
            }
        }
        if groups.is_empty() {
            return Reply::error("select.group: selection is not in a group");
        }
    }

    let mut out = Vec::new();
    for idx in groups {
        out.extend(snap.board.members_deep(idx));
    }
    apply_filtered_selection(&snap.board, selection, filter, out)
}

fn select_footprints_by<F>(
    e: &mut Engine,
    selection: &SelectionHandle,
    filter: &SelectFilterHandle,
    cmd: &str,
    pred: F,
) -> Reply
where
    F: Fn(&Footprint) -> bool,
{
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(format!("{cmd}: {}", err.0)),
    };
    let uuids: Vec<String> = snap
        .board
        .footprints
        .iter()
        .filter(|fp| pred(fp))
        .map(|fp| fp.uuid.clone())
        .collect();
    apply_filtered_selection(&snap.board, selection, filter, uuids)
}

fn run_select_block(
    e: &mut Engine,
    p: &Params,
    selection: &SelectionHandle,
    filter: &SelectFilterHandle,
) -> Reply {
    let name = p.str("name").map(str::trim).unwrap_or("");
    if name.is_empty() {
        return Reply::error("select.block: block name cannot be empty");
    }
    let target = normalize_sheet_path(name);
    select_footprints_by(e, selection, filter, "select.block", |fp| {
        fp.sheet_path()
            .is_some_and(|path| normalize_sheet_path(&path).starts_with(&target))
    })
}

fn run_select_sheet(
    e: &mut Engine,
    p: &Params,
    selection: &SelectionHandle,
    filter: &SelectFilterHandle,
) -> Reply {
    let name = p.str("name").map(str::trim).unwrap_or("");
    if name.is_empty() {
        return Reply::error("select.sheet: sheet name cannot be empty");
    }
    let target = normalize_sheet_path(name);
    select_footprints_by(e, selection, filter, "select.sheet", |fp| {
        fp.sheet_path()
            .is_some_and(|path| normalize_sheet_path(&path) == target)
    })
}

fn run_select_component_class(
    e: &mut Engine,
    p: &Params,
    selection: &SelectionHandle,
    filter: &SelectFilterHandle,
) -> Reply {
    let name = p.str("name").map(str::trim).unwrap_or("");
    if name.is_empty() {
        return Reply::error("select.component_class: component class name cannot be empty");
    }
    select_footprints_by(e, selection, filter, "select.component_class", |fp| {
        fp.component_class.iter().any(|c| c == name)
    })
}

fn structure_spec(id: &str, title: &str, desc: &str, extra_kw: &[&str]) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = desc.into();
    let mut keywords: Vec<String> = vec!["select".into(), "selection".into()];
    keywords.extend(extra_kw.iter().map(|k| (*k).to_string()));
    s.keywords = keywords;
    s.menu = Some("Edit/Select".into());
    s.read_only = true;
    s
}

/// Register `select.footprint_items`, `select.group`, `select.block`, `select.sheet`,
/// and `select.component_class`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let selection = r.selection();
    let filter = r.select_filter();
    let mut spec = structure_spec(
        "select.footprint_items",
        "Select footprint items",
        "Select all items belonging to the named footprint or the footprints of the current selection.",
        &["footprint", "component", "pads", "items"],
    );
    spec.params = vec![
        ParamSpec::optional_keep("footprint", ParamType::Text)
            .doc("Footprint reference or UUID; defaults to the footprints of the current selection."),
    ];
    spec.example = Some("select.footprint_items U1".into());
    r.register(
        spec,
        Box::new(move |e: &mut Engine, p| run_select_footprint_items(e, p, &selection, &filter)),
    )?;

    let selection = r.selection();
    let filter = r.select_filter();
    let mut spec = structure_spec(
        "select.group",
        "Select group",
        "Select all members of the named group or of the groups of the current selection.",
        &["group", "members"],
    );
    spec.params = vec![
        ParamSpec::optional_keep("group", ParamType::Text)
            .doc("Group name or UUID; defaults to the groups of the current selection."),
    ];
    spec.example = Some("select.group pair".into());
    r.register(
        spec,
        Box::new(move |e: &mut Engine, p| run_select_group(e, p, &selection, &filter)),
    )?;

    let selection = r.selection();
    let filter = r.select_filter();
    let mut spec = structure_spec(
        "select.block",
        "Select by hierarchical block",
        "Select all components belonging to the named hierarchical block and its child blocks.",
        &["block", "hierarchy", "sheet"],
    );
    spec.params = vec![
        ParamSpec::required("name", ParamType::Text)
            .doc("Hierarchical block path or name (e.g. /Ch1/ or Ch1)."),
    ];
    spec.example = Some("select.block /Ch1/".into());
    r.register(
        spec,
        Box::new(move |e: &mut Engine, p| run_select_block(e, p, &selection, &filter)),
    )?;

    let selection = r.selection();
    let filter = r.select_filter();
    let mut spec = structure_spec(
        "select.sheet",
        "Select by schematic sheet",
        "Select all components belonging to the named schematic sheet.",
        &["sheet", "schematic"],
    );
    spec.params = vec![
        ParamSpec::required("name", ParamType::Text)
            .doc("Schematic sheet path or name (e.g. /Ch1/ or Ch1)."),
    ];
    spec.example = Some("select.sheet /Ch1/".into());
    r.register(
        spec,
        Box::new(move |e: &mut Engine, p| run_select_sheet(e, p, &selection, &filter)),
    )?;

    let selection = r.selection();
    let filter = r.select_filter();
    let mut spec = structure_spec(
        "select.component_class",
        "Select by component class",
        "Select all components belonging to the named component class.",
        &["class", "component_class", "component"],
    );
    spec.params = vec![
        ParamSpec::required("name", ParamType::Text).doc("Component class name."),
    ];
    spec.example = Some("select.component_class Power".into());
    r.register(
        spec,
        Box::new(move |e: &mut Engine, p| run_select_component_class(e, p, &selection, &filter)),
    )
}
