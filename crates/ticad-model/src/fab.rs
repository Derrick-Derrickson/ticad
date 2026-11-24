//! Fabrication note, and the board fabrication parameters (REQ_OUT_181).
//!
//! Each parameter is stored in one place only.
//!
//! - Surface finish, mask colour and legend colour belong to the layer stack: the finish is
//!   `copper_finish` and the colours are the `color` of the stackup layers `F.Mask` and `F.SilkS`.
//!   [`surface_finish`], [`mask_colour`] and [`legend_colour`] read them from `b.stack`; nothing
//!   in [`FabParams`] holds them.
//! - Plated board edge is `(edge_plating yes|no)`, castellation is `(castellated_pads yes|no)` and
//!   the edge connector is `(edge_connector yes|bevelled)`, all in the stackup node.
//! - KiCad has no node for the bevel angle or for press-fit, so those are the extension
//!   properties `fab_edge_bevel_deg` and `fab_press_fit`.
//!
//! An unset parameter writes nothing: its node or property is removed. `(edge_connector no)` reads
//! as unset, and so does an absent node.

use ticad_sexpr::Sexpr;

use crate::board::Board;
use crate::ext::{self, ExtError};

/// Fabrication note. Empty for now; later tasks add the fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FabNote {
    pub uuid: String,
}

/// Edge connector along the board edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EdgeConnector {
    /// `(edge_connector yes)`: a connector with a square edge.
    Plain,
    /// `(edge_connector bevelled)`, with the bevel angle in whole degrees when it is known.
    Bevelled { angle_deg: Option<i64> },
}

/// Board-level fabrication parameters that the stack does not hold. `None` means unset.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FabParams {
    /// Plated board edge.
    pub plated_edge: Option<bool>,
    /// Castellated pads present on the board.
    pub castellation: Option<bool>,
    /// Press-fit holes present on the board.
    pub press_fit: Option<bool>,
    /// Edge connector, plain or bevelled.
    pub edge_connector: Option<EdgeConnector>,
}

const EXT_PRESS_FIT: &str = "fab_press_fit";
const EXT_EDGE_BEVEL: &str = "fab_edge_bevel_deg";

/// Copper finish, e.g. "ENIG". KiCad's "None" and an empty value are unset.
pub fn surface_finish(b: &Board) -> Option<&str> {
    Some(b.stack.copper_finish.as_str()).filter(|f| !f.is_empty() && *f != "None")
}

/// Solder mask colour (front), from the stack layer `F.Mask`.
pub fn mask_colour(b: &Board) -> Option<&str> {
    layer_colour(b, "F.Mask")
}

/// Legend (silkscreen) colour (front), from the stack layer `F.SilkS`.
pub fn legend_colour(b: &Board) -> Option<&str> {
    layer_colour(b, "F.SilkS")
}

fn layer_colour<'a>(b: &'a Board, name: &str) -> Option<&'a str> {
    b.stack.layer(name).map(|l| l.slab.color.as_str()).filter(|c| !c.is_empty())
}

fn yes_no(v: bool) -> &'static str {
    if v {
        "yes"
    } else {
        "no"
    }
}

fn flag(head: &str, v: bool) -> Sexpr {
    Sexpr::list(vec![Sexpr::atom(head), Sexpr::atom(yes_no(v))])
}

/// Read the fabrication parameters of `root` (the `kicad_pcb` node) into `b.fab`. The stack must
/// already be read, because the finish and colours come from it.
pub fn read(b: &mut Board, root: &Sexpr) {
    let mut p = FabParams::default();
    let stackup = root.child("setup").and_then(|s| s.child("stackup"));
    if let Some(s) = stackup {
        p.plated_edge = s.child_str("edge_plating").map(|v| v == "yes");
        p.castellation = s.child_str("castellated_pads").map(|v| v == "yes");
        let angle = ext::get(root, EXT_EDGE_BEVEL).and_then(|v| v.parse().ok());
        p.edge_connector = match s.child_str("edge_connector") {
            Some("yes") => Some(EdgeConnector::Plain),
            Some("bevelled") => Some(EdgeConnector::Bevelled { angle_deg: angle }),
            _ => None,
        };
    }
    p.press_fit = ext::get(root, EXT_PRESS_FIT).map(|v| v == "yes");
    b.fab = p;
}

/// Whether the fabrication parameters differ between `a` and `b`.
pub fn changed(a: &Board, b: &Board) -> bool {
    a.fab != b.fab
}

fn stackup_mut(root: &mut Sexpr) -> Result<&mut Sexpr, ExtError> {
    if root.child("setup").is_none() {
        root.as_list_mut().ok_or(ExtError::NotAList)?.push(Sexpr::list(vec![Sexpr::atom("setup")]));
    }
    let setup = root.child_mut("setup").ok_or(ExtError::NotAList)?;
    if setup.child("stackup").is_none() {
        let items = setup.as_list_mut().ok_or(ExtError::NotAList)?;
        items.insert(1.min(items.len()), Sexpr::list(vec![Sexpr::atom("stackup")]));
    }
    setup.child_mut("stackup").ok_or(ExtError::NotAList)
}

/// Set the child `head` of `node` to `value`, or remove it when `value` is `None`.
fn set_child(node: &mut Sexpr, head: &str, value: Option<Sexpr>) {
    let Some(items) = node.as_list_mut() else { return };
    let pos = items.iter().position(|c| c.is(head));
    match (pos, value) {
        (Some(i), Some(v)) => items[i] = v,
        (None, Some(v)) => items.push(v),
        (Some(i), None) => {
            items.remove(i);
        }
        (None, None) => {}
    }
}

fn set_ext(root: &mut Sexpr, key: &str, value: Option<String>) -> Result<(), ExtError> {
    match value {
        Some(v) => ext::set(root, key, &v),
        None => {
            ext::remove(root, key);
            Ok(())
        }
    }
}

/// Write the fabrication parameters of `b` into `root` (the `kicad_pcb` node). Call after
/// [`crate::stack::write`], which rebuilds the stackup node from the stack; it keeps the nodes
/// written here (`edge_plating`, `castellated_pads`, `edge_connector`) as they are.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let p = &b.fab;
    let node = stackup_mut(root)?;
    set_child(node, "edge_plating", p.plated_edge.map(|v| flag("edge_plating", v)));
    set_child(node, "castellated_pads", p.castellation.map(|v| flag("castellated_pads", v)));
    let connector = match &p.edge_connector {
        None => None,
        Some(EdgeConnector::Plain) => Some(Sexpr::list(vec![Sexpr::atom("edge_connector"), Sexpr::atom("yes")])),
        Some(EdgeConnector::Bevelled { .. }) => Some(Sexpr::list(vec![Sexpr::atom("edge_connector"), Sexpr::atom("bevelled")])),
    };
    set_child(node, "edge_connector", connector);
    let angle = match p.edge_connector {
        Some(EdgeConnector::Bevelled { angle_deg: Some(d) }) => Some(d.to_string()),
        _ => None,
    };
    set_ext(root, EXT_PRESS_FIT, p.press_fit.map(|v| yes_no(v).to_string()))?;
    set_ext(root, EXT_EDGE_BEVEL, angle)?;
    Ok(())
}
