//! The tool readout of the uncoupled lengths while one leg of a differential pair is routed or
//! dragged (T3.129, REQ_RTE_050). The figures are [`LegReadout`]'s, computed by the tool's
//! preview and step jobs, never on the UI thread (UIG-107); this only writes them out, at the
//! fixed precision of the other readouts so that their width holds still (UIG-034, UIG-126).

use crate::tool::{OverlayColor, OverlayPrimitive};
use crate::units::DisplayUnits;
use ticad_model::Point;
use ticad_route::LegReadout;

const TEXT_COLOR: OverlayColor = OverlayColor::rgba(240, 240, 245, 240);
const OVER_COLOR: OverlayColor = OverlayColor::rgba(235, 70, 70, 235);

/// The readout line: the uncoupled length of each leg and the rule's maximum.
pub fn format_leg_readout(r: &LegReadout, units: DisplayUnits) -> String {
    let max = r.max.map_or("no maximum".to_owned(), |m| format!("max {}", units.format_readout(m)));
    let [p, n] = &r.nets;
    format!("Uncoupled {p} {}, {n} {} · {max}", units.format_readout(r.uncoupled[0]), units.format_readout(r.uncoupled[1]))
}

/// The readout beside the pointer at `at`, marked when a leg is over the maximum.
pub(super) fn primitive(at: Point, r: &LegReadout, units: DisplayUnits) -> OverlayPrimitive {
    OverlayPrimitive::Text {
        at,
        text: format_leg_readout(r, units),
        color: if r.over_limit() { OVER_COLOR } else { TEXT_COLOR },
        cursor_anchored: true,
    }
}
