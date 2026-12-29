//! Headless board clipboard format (T2.402, REQ_UI_168, ARCH_EDIT_004).
//!
//! Serializes selected board items as standard `.kicad_pcb` s-expression text
//! using the stage 1 file writers so the output is deterministic, parseable
//! back into equal items, and free of absolute paths or user names.
//!
//! Serialization starts from a fresh `base_tree` rather than the source board's
//! raw s-expression tree, so unmodeled source nodes (such as 3D `(model ...)`
//! paths on footprints) are omitted and cannot leak host paths or user names.

use std::collections::HashSet;
use ticad_core::save::update_tree;
use ticad_core::Snapshot;
use ticad_model::board::{Board, NetId};
use ticad_sexpr::{FormatMode, Sexpr};

/// Serialize the items in `selection` (by UUID) from `snapshot` as `.kicad_pcb`
/// board-file text, including the nets and footprint data they need.
pub fn copy(snapshot: &Snapshot, selection: &[String]) -> String {
    let sub = subset(&snapshot.board, selection, &str::to_owned);
    ticad_sexpr::to_kicad_string(&board_tree(&sub), FormatMode::Normal)
}

/// The items of `selection` (by UUID) as a board of their own, with each net they use named
/// `rename` of its name on `b`.
pub(crate) fn subset(b: &Board, selection: &[String], rename: &dyn Fn(&str) -> String) -> Board {
    let selected: HashSet<&str> = selection.iter().map(String::as_str).collect();
    let version = if b.version == 0 { 20260206 } else { b.version };

    let mut sub = Board::new();
    sub.version = version;
    sub.layers = b.layers.clone();
    sub.origins = b.origins;
    sub.stack = b.stack.clone();

    let remap_net = |dst: &mut Board, id: NetId| -> NetId { dst.intern_net(&rename(b.net_name(id))) };

    for f in &b.footprints {
        if selected.contains(f.uuid.as_str()) {
            let mut fc = f.clone();
            for p in &mut fc.pads {
                p.net = remap_net(&mut sub, p.net);
            }
            for z in &mut fc.zones {
                z.net = remap_net(&mut sub, z.net);
            }
            for g in &mut fc.graphics {
                g.net = remap_net(&mut sub, g.net);
            }
            if b.locks.contains(&fc.uuid) {
                sub.locks.insert(fc.uuid.clone());
            }
            sub.footprints.push(fc);
        }
    }
    for t in &b.tracks {
        if selected.contains(t.uuid.as_str()) {
            let mut tc = t.clone();
            tc.net = remap_net(&mut sub, tc.net);
            if b.locks.contains(&tc.uuid) {
                sub.locks.insert(tc.uuid.clone());
            }
            sub.tracks.push(tc);
        }
    }
    for v in &b.vias {
        if selected.contains(v.uuid.as_str()) {
            let mut vc = v.clone();
            vc.net = remap_net(&mut sub, vc.net);
            if b.locks.contains(&vc.uuid) {
                sub.locks.insert(vc.uuid.clone());
            }
            sub.vias.push(vc);
        }
    }
    for z in &b.zones {
        if selected.contains(z.uuid.as_str()) {
            let mut zc = z.clone();
            zc.net = remap_net(&mut sub, zc.net);
            if b.locks.contains(&zc.uuid) {
                sub.locks.insert(zc.uuid.clone());
            }
            sub.zones.push(zc);
        }
    }
    for g in &b.graphics {
        if selected.contains(g.uuid.as_str()) {
            let mut gc = g.clone();
            gc.net = remap_net(&mut sub, gc.net);
            if b.locks.contains(&gc.uuid) {
                sub.locks.insert(gc.uuid.clone());
            }
            sub.graphics.push(gc);
        }
    }
    for t in &b.texts {
        if selected.contains(t.uuid.as_str()) {
            if b.locks.contains(&t.uuid) {
                sub.locks.insert(t.uuid.clone());
            }
            sub.texts.push(t.clone());
        }
    }
    for d in &b.dimensions {
        if selected.contains(d.uuid.as_str()) {
            if b.locks.contains(&d.uuid) {
                sub.locks.insert(d.uuid.clone());
            }
            sub.dimensions.push(d.clone());
        }
    }
    for l in &b.leaders {
        if selected.contains(l.uuid.as_str()) {
            if b.locks.contains(&l.uuid) {
                sub.locks.insert(l.uuid.clone());
            }
            sub.leaders.push(l.clone());
        }
    }
    for t in &b.tables {
        if selected.contains(t.uuid.as_str()) {
            if b.locks.contains(&t.uuid) {
                sub.locks.insert(t.uuid.clone());
            }
            sub.tables.push(t.clone());
        }
    }
    for g in &b.groups {
        if selected.contains(g.uuid.as_str()) {
            let mut gc = g.clone();
            gc.members.retain(|m| selected.contains(m.as_str()));
            if b.locks.contains(&gc.uuid) {
                sub.locks.insert(gc.uuid.clone());
            }
            sub.groups.push(gc);
        }
    }
    for a in &b.areas {
        if selected.contains(a.uuid.as_str()) {
            sub.areas.push(a.clone());
        }
    }
    for bc in &b.barcodes {
        if selected.contains(bc.uuid.as_str()) {
            sub.barcodes.push(bc.clone());
        }
    }
    for fn_ in &b.fab_notes {
        if selected.contains(fn_.uuid.as_str()) {
            sub.fab_notes.push(fn_.clone());
        }
    }
    for r in &b.regions {
        if selected.contains(r.uuid.as_str()) {
            sub.regions.push(r.clone());
        }
    }

    sub
}

/// The tree of a board file holding `sub`, a board [`subset`] made.
pub(crate) fn board_tree(sub: &Board) -> Sexpr {
    let mut empty = Board::new();
    empty.version = sub.version;
    // Without the functions, so that they are written: paste pairs user layers by function.
    empty.layers = sub.layers.iter().cloned().map(|mut d| {
        d.function = None;
        d
    }).collect();
    empty.origins = sub.origins;
    empty.stack = sub.stack.clone();
    update_tree(&base_tree(sub), &empty, sub)
}

fn base_tree(b: &Board) -> Sexpr {
    let mut layers = vec![Sexpr::atom("layers")];
    if b.layers.is_empty() {
        layers.push(Sexpr::list(vec![Sexpr::atom("0"), Sexpr::string("F.Cu"), Sexpr::atom("signal")]));
        layers.push(Sexpr::list(vec![Sexpr::atom("2"), Sexpr::string("B.Cu"), Sexpr::atom("signal")]));
    } else {
        for d in &b.layers {
            let mut entry = vec![
                Sexpr::atom(d.id.0.to_string()),
                Sexpr::string(d.id.name()),
                Sexpr::atom(d.kind.clone()),
            ];
            if let Some(name) = d.user_name.as_deref().filter(|n| !n.is_empty()) {
                entry.push(Sexpr::string(name));
            }
            layers.push(Sexpr::list(entry));
        }
    }

    Sexpr::list(vec![
        Sexpr::atom("kicad_pcb"),
        Sexpr::list(vec![Sexpr::atom("version"), Sexpr::atom(b.version.to_string())]),
        Sexpr::list(vec![Sexpr::atom("generator"), Sexpr::string("ticad")]),
        Sexpr::list(vec![Sexpr::atom("generator_version"), Sexpr::string("0.1")]),
        Sexpr::list(layers),
    ])
}
