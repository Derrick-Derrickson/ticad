//! `place.footprint` (T3.140, REQ_BRD_085, ARCH_PLACE_001, ARCH_LIB_001): put a footprint
//! chosen from a library on the board as a board-only component.
//!
//! The command places at a position. Without one the editor starts
//! [`crate::tools::PlaceFootprintTool`], which carries the footprint on the cursor and runs this
//! command on the click.

use super::lib_recent::noting_placed;
use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use std::path::Path;
use ticad_core::{field_uuid, new_uuid, ops::flip_footprint_in_place, ops::place_footprint_in_place, Op};
use ticad_engine::command::Params;
use ticad_engine::flip::parse_flip_axis;
use ticad_engine::{Engine, EngineError};
use ticad_lib::{stamp_identity, LibId, Resolver};
use ticad_model::item::Item;
use ticad_model::numeric::LengthUnit;
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, Footprint, GraphicGeom, LayerId, NetId};
use ticad_sexpr::Sexpr;

/// The command's ID.
pub const COMMAND_ID: &str = "place.footprint";

/// The axis a footprint is mirrored about to put it on the other side, that of `edit.flip`.
pub(crate) const FLIP_AXIS: &str = "x";

/// The copper layer the `side` parameter names.
pub fn parse_side(side: &str) -> Result<LayerId, String> {
    match side.trim().to_ascii_lowercase().as_str() {
        "front" => Ok(LayerId::F_CU),
        "back" => Ok(LayerId::B_CU),
        other => Err(format!("side must be 'front' or 'back', not '{other}'")),
    }
}

/// Read the footprint `id` through the library tables of `board` and stamp its identity. It reads
/// files: call it off the UI thread.
pub fn load_footprint(board: Option<&Path>, id: &LibId) -> Result<Footprint, String> {
    if id.nickname.is_empty() {
        return Err(format!("'{id}' names no library: give LIB:NAME"));
    }
    let (resolver, _) = Resolver::for_board(board);
    let file = resolver.find(id).map_err(|e| format!("footprint {id} not found: {e}"))?;
    let source = std::fs::read_to_string(&file).map_err(|e| format!("footprint {id}: {e}"))?;
    let mut tree = ticad_sexpr::parse(&source).map_err(|e| format!("footprint {id}: {e}"))?;
    ensure_property(&mut tree, "Reference", "REF**", "F.SilkS", -1.5)?;
    ensure_property(&mut tree, "Value", &id.name, "F.Fab", 1.5)?;
    let (mut fp, _) = ticad_model::read::read_footprint_file(&ticad_sexpr::to_compact(&tree))
        .map_err(|e| format!("footprint {id}: {e}"))?;
    stamp_identity(&mut fp, id, None);
    Ok(fp)
}

/// Make sure the library footprint `tree` has the property `name`: the board keeps the reference
/// and value only as properties. The old `fp_text reference` form becomes one; a footprint with
/// neither gets one with `text` on `layer`, `y` mm from its origin.
fn ensure_property(tree: &mut Sexpr, name: &str, text: &str, layer: &str, y: f64) -> Result<(), String> {
    let Some(list) = tree.as_list_mut() else {
        return Err("not a footprint file".into());
    };
    if list.iter().any(|c| c.is("property") && c.arg(0).and_then(Sexpr::as_str) == Some(name)) {
        return Ok(());
    }
    let old = name.to_ascii_lowercase();
    let legacy = list.iter_mut().find(|c| c.is("fp_text") && c.arg(0).and_then(Sexpr::as_str) == Some(old.as_str()));
    if let Some(node) = legacy.and_then(Sexpr::as_list_mut) {
        node[0] = Sexpr::atom("property");
        node[1] = Sexpr::string(name);
        return Ok(());
    }
    let quoted = Sexpr::string(text);
    let property = format!(
        "(property \"{name}\" {} (at 0 {y} 0) (layer \"{layer}\") (effects (font (size 1 1) (thickness 0.15))))",
        ticad_sexpr::to_compact(&quoted)
    );
    // Properties come before the texts and shapes, as the board file has them.
    let at = list
        .iter()
        .rposition(|c| c.is("property"))
        .or_else(|| list.iter().rposition(|c| c.is("layer")))
        .map_or(list.len(), |i| i + 1);
    list.insert(at, ticad_sexpr::parse(&property).map_err(|e| e.to_string())?);
    Ok(())
}

/// The first free reference after the library's own, `REF1` for `REF**`.
fn next_reference(board: &Board, library: &str) -> String {
    let prefix = library.trim_end_matches(|c: char| c == '*' || c == '?' || c.is_ascii_digit());
    let prefix = if prefix.is_empty() { "REF" } else { prefix };
    (1u32..)
        .map(|n| format!("{prefix}{n}"))
        .find(|r| board.footprint(r).is_none())
        .expect("a board cannot hold every reference")
}

/// The library footprint as the board-only component to add: new uuids, no nets, and on `side`
/// (the library's own when none is given) at `pos`, rotated to `angle` degrees.
pub(crate) fn instantiate(
    board: &Board,
    library: &Footprint,
    reference: &str,
    pos: Point,
    angle: f64,
    side: Option<LayerId>,
) -> Footprint {
    let mut fp = library.clone();
    let old_reference = std::mem::replace(&mut fp.reference, reference.to_owned());
    if let Some(field) = fp.field_mut("Reference") {
        field.text = reference.to_owned();
    }
    fp.uuid = new_uuid();
    fp.locked = false;
    fp.attrs.board_only = true;
    fp.sheet_path.clear();
    fp.symbol_path.clear();
    for pad in &mut fp.pads {
        pad.uuid = new_uuid();
        pad.net = NetId::NONE;
    }
    for graphic in &mut fp.graphics {
        graphic.uuid = new_uuid();
        graphic.net = NetId::NONE;
        // A text is saved under its own copy of the uuid.
        if let GraphicGeom::Text { item, .. } = &mut graphic.geom {
            item.uuid = graphic.uuid.clone();
            if !old_reference.is_empty() && item.text == old_reference {
                item.text = reference.to_owned();
            }
        }
    }
    for zone in &mut fp.zones {
        zone.uuid = new_uuid();
        zone.net = NetId::NONE;
    }
    for barcode in &mut fp.barcodes {
        barcode.uuid = new_uuid();
    }
    if side.is_some_and(|layer| layer != fp.layer)
        && let Ok(axis) = parse_flip_axis(FLIP_AXIS)
    {
        flip_footprint_in_place(&mut fp, axis, &board.layer_pairs);
    }
    place_footprint_in_place(&mut fp, pos, angle);
    name_field_texts(&mut fp);
    fp
}

/// A visible field is also a text of the footprint. The board file keeps no uuid of its own for
/// it: it is read back under the uuid of its property, so it has that one from the start.
fn name_field_texts(fp: &mut Footprint) {
    let fields = fp.fields_for_save();
    let mut taken = vec![false; fields.len()];
    for graphic in &mut fp.graphics {
        let GraphicGeom::Text { item, .. } = &mut graphic.geom else { continue };
        let found = (0..fields.len()).find(|&i| {
            !taken[i] && fields[i].visible && fields[i].text == item.text && fields[i].layer == graphic.layer
        });
        if let Some(i) = found {
            taken[i] = true;
            graphic.uuid = field_uuid(&fp.uuid, i);
            item.uuid = graphic.uuid.clone();
        }
    }
}

fn text<'a>(p: &'a Params, name: &str) -> Option<&'a str> {
    p.str(name).map(str::trim).filter(|s| !s.is_empty())
}

fn place(e: &mut Engine, p: &Params) -> Result<String, String> {
    let id = LibId::parse(text(p, "footprint").unwrap_or_default()).map_err(|e| e.to_string())?;
    let board = e.board().map_err(|x| x.0)?;
    let at = text(p, "at").ok_or_else(|| {
        "give a position, at=X,Y (in the editor, a footprint with no position follows the pointer)".to_owned()
    })?;
    let (x, y) = crate::guides::parse_typed_point_mm(board, at, LengthUnit::Mm)?;
    let pos = Point::new((x * 1_000_000.0).round() as Nm, (y * 1_000_000.0).round() as Nm);
    let angle = p.num("rot").unwrap_or(0.0);
    let side = text(p, "side").map(parse_side).transpose()?;
    let asked = text(p, "ref");
    if let Some(r) = asked
        && board.footprint(r).is_some()
    {
        return Err(format!("reference {r} is already on the board"));
    }
    let library = load_footprint(e.board_path().as_deref(), &id)?;
    let board = e.board().map_err(|x| x.0)?;
    let reference = asked.map_or_else(|| next_reference(board, &library.reference), str::to_owned);
    let fp = instantiate(board, &library, &reference, pos, angle, side);
    let done = format!("placed {id} as {reference} @{} r{}", fp.pos, fp.angle);
    e.apply(vec![Op::Add(Item::Footprint(fp))]).map_err(|x| x.0)?;
    Ok(done)
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new(COMMAND_ID, "Place Footprint");
    s.description = "Place a footprint chosen from a library on the board as a board-only component, at a position or, in the editor, on the cursor.".into();
    s.keywords = ["place", "footprint", "library", "add", "component", "part"].map(str::to_owned).to_vec();
    s.menu = Some("Place/Footprint…".into());
    s.mcp_name = Some("place_footprint".into());
    s.example = Some("place.footprint Device:R_0603 25,30 ref=R1".into());
    s.params = vec![
        ParamSpec::required("footprint", ParamType::Text).doc("The library footprint, as LIB:NAME."),
        ParamSpec::optional_keep("at", ParamType::Text)
            .doc("The position 'X,Y' or 'ref:NAME'; required except in the editor, where the footprint then follows the pointer."),
        ParamSpec::optional_keep("ref", ParamType::Text)
            .doc("The reference designator; the first free one when not given."),
        ParamSpec::optional_keep("rot", ParamType::Angle)
            .unit("deg")
            .doc("The rotation in degrees, counter-clockwise; default 0."),
        ParamSpec::optional_keep("side", ParamType::Text)
            .doc("The board side; the library footprint's own when not given.")
            .choices(["front", "back"]),
    ];
    let user = reg.user_libraries();
    let prefs = reg.prefs();
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p: &Params| {
            reply(noting_placed(&user, &prefs, e, |e| place(e, p)).map_err(EngineError))
        }),
    )
}
