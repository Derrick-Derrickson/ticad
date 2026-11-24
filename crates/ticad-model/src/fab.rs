//! Fabrication note, and the board fabrication parameters (REQ_OUT_181).
//!
//! Where KiCad's board file has a node for a parameter, the parameter is read from and written
//! to it: the surface finish is `copper_finish` in the stackup, the mask and legend colours are
//! the `color` of the stackup layers `F.Mask` and `F.SilkS`, and castellation is
//! `castellated_pads`. The rest (plated board edge, press-fit, edge-connector bevel angle) have
//! no node and use extension properties. An unset parameter writes nothing.
//!
//! The surface finish and colours are also held by the layer stack. [`read`] fills both from the
//! file; [`write`] runs after the stack is written and sets the stackup node from `FabParams`
//! whenever `FabParams` changed, so the file reflects `FabParams`.

use ticad_sexpr::Sexpr;

use crate::board::Board;
use crate::ext::{self, ExtError};

/// Fabrication note. Empty for now; later tasks add the fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FabNote {
    pub uuid: String,
}

/// Board-level fabrication parameters. `None` means unset: nothing is written for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FabParams {
    /// Copper finish, e.g. "ENIG". KiCad's "None" is read as unset.
    pub surface_finish: Option<String>,
    /// Solder mask colour (front).
    pub mask_colour: Option<String>,
    /// Legend (silkscreen) colour (front).
    pub legend_colour: Option<String>,
    /// Plated board edge.
    pub plated_edge: Option<bool>,
    /// Castellated pads present on the board.
    pub castellation: Option<bool>,
    /// Press-fit holes present on the board.
    pub press_fit: Option<bool>,
    /// Edge-connector bevel angle in whole degrees; `Some` means the connector is bevelled.
    pub edge_bevel_deg: Option<i64>,
}

const EXT_PLATED_EDGE: &str = "fab_plated_edge";
const EXT_PRESS_FIT: &str = "fab_press_fit";
const EXT_EDGE_BEVEL: &str = "fab_edge_bevel_deg";

fn layer_colour(stackup: &Sexpr, name: &str) -> Option<String> {
    stackup
        .children("layer")
        .find(|l| l.arg(0).and_then(Sexpr::as_str) == Some(name))
        .and_then(|l| l.child_str("color"))
        .filter(|c| !c.is_empty())
        .map(str::to_owned)
}

fn ext_bool(root: &Sexpr, key: &str) -> Option<bool> {
    ext::get(root, key).map(|v| v == "yes")
}

fn yes_no(v: bool) -> &'static str {
    if v {
        "yes"
    } else {
        "no"
    }
}

/// Read the fabrication parameters of `root` (the `kicad_pcb` node) into `b.fab`.
pub fn read(b: &mut Board, root: &Sexpr) {
    let mut p = FabParams::default();
    if let Some(s) = root.child("setup").and_then(|s| s.child("stackup")) {
        p.surface_finish = s.child_str("copper_finish").filter(|f| *f != "None").map(str::to_owned);
        p.mask_colour = layer_colour(s, "F.Mask");
        p.legend_colour = layer_colour(s, "F.SilkS");
        p.castellation = s.child_str("castellated_pads").map(|v| v == "yes");
    }
    p.plated_edge = ext_bool(root, EXT_PLATED_EDGE);
    p.press_fit = ext_bool(root, EXT_PRESS_FIT);
    p.edge_bevel_deg = ext::get(root, EXT_EDGE_BEVEL).and_then(|v| v.parse().ok());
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

/// Set the child `head` of `node` to `(head value)`, or remove it when `value` is `None`.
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

/// Set `(layer name (color ...))` in the stackup, or remove the colour when `colour` is `None`.
fn set_layer_colour(stackup: &mut Sexpr, name: &str, colour: Option<&str>) {
    let Some(layer) = stackup.as_list_mut().and_then(|items| {
        items.iter_mut().find(|l| l.is("layer") && l.arg(0).and_then(Sexpr::as_str) == Some(name))
    }) else {
        return;
    };
    set_child(layer, "color", colour.map(|c| Sexpr::list(vec![Sexpr::atom("color"), Sexpr::string(c)])));
}

/// Write the fabrication parameters of `b` into `root` (the `kicad_pcb` node). Call after
/// [`crate::stack::write`], which rebuilds the stackup from the stack.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let p = &b.fab;
    let node = stackup_mut(root)?;
    set_child(node, "copper_finish", Some(Sexpr::list(vec![Sexpr::atom("copper_finish"), Sexpr::string(p.surface_finish.as_deref().unwrap_or("None"))])));
    set_child(node, "castellated_pads", p.castellation.map(|v| Sexpr::list(vec![Sexpr::atom("castellated_pads"), Sexpr::atom(yes_no(v))])));
    set_layer_colour(node, "F.Mask", p.mask_colour.as_deref());
    set_layer_colour(node, "F.SilkS", p.legend_colour.as_deref());
    for (key, v) in [(EXT_PLATED_EDGE, p.plated_edge), (EXT_PRESS_FIT, p.press_fit)] {
        match v {
            Some(v) => ext::set(root, key, yes_no(v))?,
            None => {
                ext::remove(root, key);
            }
        }
    }
    match p.edge_bevel_deg {
        Some(d) => ext::set(root, EXT_EDGE_BEVEL, &d.to_string())?,
        None => {
            ext::remove(root, EXT_EDGE_BEVEL);
        }
    }
    Ok(())
}
