//! Outline from selection (`outline.from_selection`), outline validation (`outline.validate`),
//! and multi-body query (`bodies`) (T2.426, REQ_BRD_003).

use std::collections::HashSet;
use std::fmt::Write as _;

use ticad_core::{Op, Snapshot};
use ticad_geom::contour::{chain, chain_graphics, Body, Defect, DefectKind};
use ticad_model::board::Graphic;
use ticad_model::layer::LayerId;
use ticad_model::Item;

use crate::{Engine, EngineError};

/// All closed board bodies on `snapshot`'s `Edge.Cuts` layer (outer contour with its holes).
/// Each disjoint closed outline is returned as a separate [`Body`].
pub fn bodies(snapshot: &Snapshot) -> Vec<Body> {
    chain(&snapshot.board).bodies
}

fn defect_label(kind: DefectKind) -> &'static str {
    match kind {
        DefectKind::OpenEnd => "open end",
        DefectKind::SelfIntersection => "self-intersection",
        DefectKind::Overlap => "overlapping segments",
    }
}

/// Format a [`Defect`] with its kind and exact `(x, y)` position in millimetres.
pub fn format_defect(d: &Defect) -> String {
    format!(
        "{} at ({:.3}, {:.3}) mm",
        defect_label(d.kind),
        d.pos.x / 1e6,
        d.pos.y / 1e6
    )
}

impl Engine {
    /// Validate the board's `Edge.Cuts` outline and return a summary of bodies and any defects.
    pub fn outline_validate(&self) -> Result<String, EngineError> {
        let snap = self.snapshot()?;
        let out = chain(&snap.board);
        let body_word = if out.bodies.len() == 1 { "body" } else { "bodies" };
        if out.defects.is_empty() {
            return Ok(format!(
                "outline valid: {} {body_word}, 0 defects",
                out.bodies.len()
            ));
        }
        let defect_word = if out.defects.len() == 1 { "defect" } else { "defects" };
        let mut msg = format!(
            "outline invalid: {} {defect_word}, {} {body_word}",
            out.defects.len(),
            out.bodies.len()
        );
        for d in &out.defects {
            let _ = write!(msg, "\n  - {}", format_defect(d));
        }
        Ok(msg)
    }

    /// Move or copy selected graphic objects onto `Edge.Cuts` if they form a closed contour;
    /// otherwise refuse with the defect position(s).
    pub fn outline_from_selection(&mut self, uuids: &[String], copy: bool) -> Result<String, EngineError> {
        if uuids.is_empty() {
            return Err(EngineError(
                "select graphics that form a closed contour or pass their UUIDs".into(),
            ));
        }

        let b = self.board()?;
        let mut seen = HashSet::new();
        let mut selected: Vec<&Graphic> = Vec::with_capacity(uuids.len());
        for raw in uuids {
            let uuid = raw.trim();
            if uuid.is_empty() || !seen.insert(uuid.to_owned()) {
                continue;
            }
            let Some(g) = b.graphics.iter().find(|g| g.uuid == uuid) else {
                return Err(EngineError(format!("graphic '{uuid}' not found")));
            };
            selected.push(g);
        }

        if selected.is_empty() {
            return Err(EngineError(
                "select graphics that form a closed contour or pass their UUIDs".into(),
            ));
        }

        let out = chain_graphics(b, selected.iter().copied());
        if !out.defects.is_empty() {
            let details: Vec<String> = out.defects.iter().map(format_defect).collect();
            return Err(EngineError(format!(
                "selected graphics do not form a closed contour: {}",
                details.join("; ")
            )));
        }
        if out.bodies.is_empty() {
            return Err(EngineError(
                "selected graphics do not form a closed contour".into(),
            ));
        }

        let body_count = out.bodies.len();
        let mut ops = Vec::with_capacity(selected.len());
        for g in selected {
            let mut next = g.clone();
            next.layer = LayerId::EDGE_CUTS;
            if copy {
                next.uuid = ticad_core::new_uuid();
                ops.push(Op::Add(Item::Graphic(next)));
            } else if g.layer != LayerId::EDGE_CUTS {
                ops.push(Op::Replace(Item::Graphic(next)));
            }
        }

        let count = ops.len();
        if !ops.is_empty() {
            self.apply(ops)?;
            self.scene = None;
            self.discard_route();
            self.invalidate_drc();
        }

        let verb = if copy { "copied" } else { "moved" };
        let body_word = if body_count == 1 { "body" } else { "bodies" };
        Ok(format!(
            "outline set from selection: {count} graphic(s) {verb} to Edge.Cuts ({body_count} {body_word})"
        ))
    }
}
