//! The footprint checker (REQ_LIB_056, ARCH_LIB_008): the `footprint_definition` DRC check run
//! on one footprint, with library rules.
//! The user's own library rules are those of [`crate::lib_check`].

use std::collections::BTreeMap;

use ticad_drc::checks::footprint_def::{run_definitions, FootprintDefect, RunAs};
use ticad_drc::{DrcMode, Severity, Violation};
use ticad_geom::par::NoCtx;
use ticad_model::{Board, Footprint, LayerDef, LayerId, NetId};

use crate::lib_check::{LibraryRule, rule_violations};
use crate::library::LibId;

/// The rules a library's footprints are checked against.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LibRules {
    /// Severities that replace a defect's default; `Ignore` turns the defect off.
    pub severities: BTreeMap<FootprintDefect, Severity>,
    /// The user's own rules, in the order of their rule file.
    pub rules: Vec<LibraryRule>,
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

/// Every defect of `footprint` and every violation of the library rules, each at its place in the
/// footprint's coordinates. Items refer to the footprint as footprint 0.
pub fn check_footprint(footprint: &Footprint, rules: &LibRules) -> Vec<Violation> {
    check_named(footprint, LibId::split(&footprint.lib_id).1, rules)
}

/// As [`check_footprint`], for the footprint a library holds under `name`.
pub(crate) fn check_named(footprint: &Footprint, name: &str, rules: &LibRules) -> Vec<Violation> {
    let b = footprint_board(footprint);
    let run = run_definitions(&b, DrcMode::Batch, RunAs::FootprintChecker, &NoCtx);
    let mut out = run.expect("no cancellation").violations;
    out.retain_mut(|v| {
        if let Some(s) = FootprintDefect::of(v).and_then(|d| rules.severities.get(&d)) {
            v.severity = *s;
        }
        v.severity != Severity::Ignore
    });
    out.extend(rule_violations(&b, name, rules));
    out
}
