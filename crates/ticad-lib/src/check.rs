//! The footprint checker (REQ_LIB_056, ARCH_LIB_008): the `footprint_definition` DRC check run
//! on one footprint, with library rules.

use std::collections::BTreeMap;

use ticad_drc::checks::footprint_def::{run_definitions, FootprintDefect};
use ticad_drc::{DrcMode, Severity, Violation};
use ticad_geom::par::NoCtx;
use ticad_model::{Board, Footprint, LayerDef, LayerId, NetId};

/// The rules a library's footprints are checked against.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LibRules {
    /// Severities that replace a defect's default; `Ignore` turns the defect off.
    pub severities: BTreeMap<FootprintDefect, Severity>,
}

/// A board holding only `footprint`, with every copper layer so that pads on inner layers show.
fn footprint_board(footprint: &Footprint) -> Board {
    let mut b = Board::new();
    let inner = (1..=30).map(LayerId::inner);
    let other = ticad_model::integrity::library_layers();
    b.layers = other
        .into_iter()
        .filter(|l| !l.is_copper())
        .chain([LayerId::F_CU])
        .chain(inner)
        .chain([LayerId::B_CU])
        .map(|id| LayerDef { id, kind: "signal".into(), user_name: None, function: None })
        .collect();
    let mut f = footprint.clone();
    // Nets belong to the board the footprint came from, not to its definition.
    f.pads.iter_mut().for_each(|p| p.net = NetId::NONE);
    f.graphics.iter_mut().for_each(|g| g.net = NetId::NONE);
    b.footprints.push(f);
    b
}

/// Every defect of `footprint`, each at its place in the footprint's coordinates. Items refer to
/// the footprint as footprint 0.
pub fn check_footprint(footprint: &Footprint, rules: &LibRules) -> Vec<Violation> {
    let b = footprint_board(footprint);
    let run = run_definitions(&b, DrcMode::Batch, FootprintDefect::default_severity, &NoCtx);
    let mut out = run.expect("no cancellation").violations;
    out.retain_mut(|v| {
        if let Some(s) = FootprintDefect::of(v).and_then(|d| rules.severities.get(&d)) {
            v.severity = *s;
        }
        v.severity != Severity::Ignore
    });
    out
}
