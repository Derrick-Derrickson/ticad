//! Padstack library commands (T3.094, REQ_LIB_032, REQ_LIB_037, REQ_LIB_038): `padstack.new`,
//! `padstack.save`, `padstack.delete` and `padstack.list` work on the definition files of the
//! project and global padstack libraries and make no history entry; `padstack.apply` puts a
//! definition on pads or vias in one commit. `padstack.update` (T3.148, REQ_LIB_033,
//! REQ_LIB_034) gives the pads and vias that record a padstack its definition again, in one
//! commit, and reports what changes.

use super::object::{resolve, Target};
use super::reply;
use super::transform::resolve_uuids;
use crate::context::{ContextSpec, SelectionState};
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::selection::SelectionHandle;
use std::collections::HashSet;
use ticad_core::ops::Op;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, EngineError};
use ticad_lib::padstack_lib::{pad_type_name, parse_copper, parse_pad_type, parse_via_kind};
use ticad_lib::padstack_update::{update_padstacks, UpdateScope};
use ticad_lib::{Disposal, DrillDef, PadstackDef, PadstackError, PadstackKind, PadstackLibs, PadstackScope, ViaLayers};
use ticad_model::board::{Board, PadKind, PadShape};
use ticad_model::layer::LayerId;
use ticad_model::padstack::{Dependent, HoleSlot, SlotShape};
use ticad_model::stack::ViaKind;
use ticad_model::units::{fmt_mm, Nm};
use ticad_model::{Item, ItemKind};

type R<T> = Result<T, EngineError>;

fn fail(m: impl Into<String>) -> EngineError {
    EngineError(m.into())
}

fn lib_error(e: PadstackError) -> EngineError {
    EngineError(e.to_string())
}

fn text<'a>(p: &'a Params, name: &str) -> Option<&'a str> {
    p.str(name).map(str::trim).filter(|s| !s.is_empty())
}

fn length(p: &Params, name: &str) -> Option<Nm> {
    match p.get(name) {
        Some(Value::Length(v)) => Some(*v),
        _ => None,
    }
}

fn number(p: &Params, name: &str) -> Option<f64> {
    match p.get(name) {
        Some(Value::Num(v) | Value::Angle(v)) => Some(*v),
        _ => None,
    }
}

fn libs(e: &Engine) -> PadstackLibs {
    PadstackLibs::for_board(e.board_path().as_deref())
}

fn scope_of(s: &str) -> R<PadstackScope> {
    match s {
        "project" => Ok(PadstackScope::Project),
        "global" => Ok(PadstackScope::Global),
        other => Err(fail(format!("unknown scope `{other}`: use project or global"))),
    }
}

/// The library a change goes to: the one named, else the project's when a board is open.
fn target_scope(e: &Engine, p: &Params) -> R<PadstackScope> {
    match text(p, "scope") {
        Some(s) => scope_of(s),
        None if e.board_path().is_some() => Ok(PadstackScope::Project),
        None => Ok(PadstackScope::Global),
    }
}

/// The definition of the pad or via `token` of the open board.
fn taken_from(e: &Engine, name: &str, token: &str) -> R<PadstackDef> {
    let b = e.board()?;
    let Target::Object(r) = resolve(b, token).map_err(EngineError)? else { return Err(fail(format!("'{token}' is not a pad or via"))) };
    match r.kind {
        ItemKind::Via => {
            let via = b.vias.iter().find(|v| v.uuid == r.uuid).ok_or_else(|| fail(format!("no via {token}")))?;
            PadstackDef::from_via(name, via, b).map_err(lib_error)
        }
        ItemKind::Pad => {
            let found = b.footprints.iter().find_map(|f| f.pads.iter().find(|p| p.uuid == r.uuid).map(|p| (f, p)));
            let (f, p) = found.ok_or_else(|| fail(format!("no pad {token}")))?;
            PadstackDef::from_pad(name, f, p, b).map_err(lib_error)
        }
        _ => Err(fail(format!("'{token}' is not a pad or via"))),
    }
}

const VIA_ONLY: [&str; 7] = ["via_type", "start", "end", "slot", "slot_length", "slot_width", "slot_rotation"];
const PAD_ONLY: [&str; 4] = ["pad_type", "shape", "corner_ratio", "drill_height"];

/// A new definition from the parameters alone, before the fields are set on it.
fn blank(name: &str, p: &Params) -> R<PadstackDef> {
    let via = match text(p, "kind") {
        Some("via") => true,
        Some("pad") => false,
        Some(other) => return Err(fail(format!("unknown kind `{other}`: use pad or via"))),
        None => VIA_ONLY.iter().any(|k| p.get(k).is_some()),
    };
    let size = length(p, "size").ok_or_else(|| fail("give the pad `size`, or `from` a pad or via to take it from"))?;
    if via {
        let layers = ViaLayers { kind: ViaKind::Through, start: LayerId::F_CU, end: LayerId::B_CU };
        let drill = length(p, "drill").or_else(|| length(p, "slot_width")).ok_or_else(|| fail("give the via's `drill`"))?;
        return Ok(PadstackDef::via(name, layers, size, drill));
    }
    let height = length(p, "height").unwrap_or(size);
    let kind = if length(p, "drill").is_some() { PadKind::ThruHole } else { PadKind::Smd };
    let shape = if size == height { PadShape::Circle } else { PadShape::Rect };
    Ok(PadstackDef::pad(name, kind, shape, (size, height), None))
}

/// Set the fields the parameters give on `def`, which is otherwise left as it is.
fn set_fields(def: &mut PadstackDef, p: &Params) -> R<()> {
    let is_via = matches!(def.kind, PadstackKind::Via(_));
    let what = if is_via { "via" } else { "pad" };
    match text(p, "kind") {
        Some(k) if k != what => return Err(fail(format!("padstack `{}` is a {what} padstack, not a {k} one", def.name))),
        _ => {}
    }
    let other: &[&str] = if is_via { &PAD_ONLY } else { &VIA_ONLY };
    if let Some(name) = other.iter().find(|k| p.get(k).is_some()) {
        return Err(fail(format!("`{name}` does not apply to a {what} padstack")));
    }
    if let Some(size) = length(p, "size") {
        def.size = (size, if is_via { size } else { length(p, "height").unwrap_or(size) });
    } else if let Some(height) = length(p, "height") {
        if is_via {
            return Err(fail("a via pad is round: give `size`"));
        }
        def.size.1 = height;
    }
    match &mut def.kind {
        PadstackKind::Pad(kind) => {
            if let Some(k) = text(p, "pad_type") {
                *kind = parse_pad_type(k).map_err(lib_error)?;
            }
            let surface = matches!(kind, PadKind::Smd | PadKind::Connect);
            if let Some(shape) = text(p, "shape") {
                def.shape = match shape {
                    "circle" => PadShape::Circle,
                    "rect" => PadShape::Rect,
                    "oval" => PadShape::Oval,
                    "roundrect" => PadShape::RoundRect { rratio: 0.25 },
                    other => return Err(fail(format!("unknown shape `{other}`: use circle, rect, oval or roundrect"))),
                };
            }
            if let Some(r) = number(p, "corner_ratio") {
                if !(0.0..=0.5).contains(&r) {
                    return Err(fail("`corner_ratio` is from 0 to 0.5"));
                }
                def.shape = PadShape::RoundRect { rratio: r };
            }
            // A change to a surface type drops the drill the definition had.
            if surface && text(p, "pad_type").is_some() {
                def.drill = None;
            }
            let (width, height) = (length(p, "drill"), length(p, "drill_height"));
            if width.is_some() || height.is_some() {
                let old = def.drill.take();
                let w = width.or_else(|| old.as_ref().map(|d| d.size.0)).ok_or_else(|| fail("give `drill` with `drill_height`"))?;
                let size = (w, height.unwrap_or(w));
                def.drill = Some(match old {
                    Some(d) => DrillDef { size, ..d },
                    None => DrillDef { size, ..DrillDef::round(w) },
                });
            }
        }
        PadstackKind::Via(v) => {
            if let Some(k) = text(p, "via_type") {
                v.kind = parse_via_kind(k).map_err(lib_error)?;
            }
            if let Some(l) = text(p, "start") {
                v.start = parse_copper(l).map_err(lib_error)?;
            }
            if let Some(l) = text(p, "end") {
                v.end = parse_copper(l).map_err(lib_error)?;
            }
            set_via_hole(def, p)?;
        }
    }
    let fields = [
        ("mask_margin", Some(Dependent::Mask), &mut def.mask_margin),
        ("paste_margin", Some(Dependent::Paste), &mut def.paste_margin),
        ("thermal_gap", Some(Dependent::ThermalGap), &mut def.thermal_gap),
        ("thermal_width", None, &mut def.thermal_bridge_width),
    ];
    for (name, dependent, field) in fields {
        if let Some(v) = length(p, name) {
            *field = Some(v);
            // A number given here is fixed (REQ_LIB_035).
            if let Some(d) = dependent {
                def.padstack.sizing.remove(&d);
            }
        }
    }
    Ok(())
}

/// The drill or slot of a via definition.
fn set_via_hole(def: &mut PadstackDef, p: &Params) -> R<()> {
    let old = def.padstack.slot;
    let shape = match text(p, "slot") {
        Some("none") => None,
        Some(s) => Some(SlotShape::from_name(s).ok_or_else(|| fail(format!("unknown slot `{s}`: use oval, rect or none")))?),
        None => old.map(|s| s.shape),
    };
    let drill = length(p, "drill");
    let Some(shape) = shape else {
        def.padstack.slot = None;
        if let (Some(d), Some(hole)) = (drill, def.drill.as_mut()) {
            hole.size = (d, d);
        }
        if ["slot_length", "slot_width", "slot_rotation"].iter().any(|k| p.get(k).is_some()) {
            return Err(fail("give `slot=oval` or `slot=rect` with the slot's measures"));
        }
        return Ok(());
    };
    let slot = HoleSlot {
        shape,
        length: length(p, "slot_length").or(old.map(|s| s.length)).ok_or_else(|| fail("give `slot_length`"))?,
        width: length(p, "slot_width").or(old.map(|s| s.width)).ok_or_else(|| fail("give `slot_width`"))?,
        rotation: number(p, "slot_rotation").or(old.map(|s| s.rotation)).unwrap_or(0.0),
    };
    if drill.is_some_and(|d| d != slot.width) {
        return Err(fail("a slotted hole is drilled with its width; leave `drill` out"));
    }
    def.set_slot(slot);
    Ok(())
}

/// A definition in one line.
fn describe(def: &PadstackDef) -> String {
    let size = if def.size.0 == def.size.1 { fmt_mm(def.size.0) } else { format!("{}x{}", fmt_mm(def.size.0), fmt_mm(def.size.1)) };
    let kind = match def.kind {
        PadstackKind::Pad(k) => format!("pad {}", pad_type_name(k)),
        PadstackKind::Via(v) => format!("via {} {}..{}", v.kind.as_str(), v.start.name(), v.end.name()),
    };
    let hole = match (def.padstack.slot, &def.drill) {
        (Some(s), _) => format!(", {} slot {}x{} at {} deg", s.shape.name(), fmt_mm(s.length), fmt_mm(s.width), s.rotation),
        (None, Some(d)) if d.size.0 == d.size.1 => format!(", drill {}", fmt_mm(d.size.0)),
        (None, Some(d)) => format!(", drill {}x{}", fmt_mm(d.size.0), fmt_mm(d.size.1)),
        (None, None) => String::new(),
    };
    format!("{kind}, size {size}{hole}")
}

/// `padstack.new` (`create`) and `padstack.save`.
fn store(e: &Engine, p: &Params, create: bool) -> R<String> {
    let name = text(p, "name").ok_or_else(|| fail("give the padstack's name"))?;
    let scope = target_scope(e, p)?;
    let libs = libs(e);
    let lib = libs.library(scope).map_err(lib_error)?;
    if create && lib.contains(name) {
        return Err(lib_error(PadstackError::Exists(name.to_owned())));
    }
    let mut def = match (text(p, "definition"), text(p, "from")) {
        (Some(_), Some(_)) => return Err(fail("give `definition` or `from`, not both")),
        // The name given names it, whatever the text says.
        (Some(src), None) => PadstackDef { name: name.to_owned(), ..PadstackDef::from_text(src).map_err(lib_error)? },
        (None, Some(token)) => taken_from(e, name, token)?,
        (None, None) if !create && lib.contains(name) => lib.load(name).map_err(lib_error)?,
        (None, None) => blank(name, p)?,
    };
    set_fields(&mut def, p)?;
    def.resolve_sizing().map_err(lib_error)?;
    let file = if create { lib.create(&def) } else { lib.save(&def) }.map_err(lib_error)?;
    Ok(format!("saved padstack `{name}` ({}) in the {} library {}", describe(&def), scope.as_str(), file.display()))
}

fn delete(e: &Engine, p: &Params) -> R<String> {
    let name = text(p, "name").ok_or_else(|| fail("give the padstack's name"))?;
    let scope = target_scope(e, p)?;
    let permanent = p.bool("permanent").unwrap_or(false);
    let disposal = if permanent { Disposal::Permanent } else { Disposal::desktop() };
    let libs = libs(e);
    libs.library(scope).map_err(lib_error)?.delete(name, disposal).map_err(|err| match err {
        PadstackError::Io(..) if !permanent => fail(format!("{err}; pass permanent=true to delete for good")),
        PadstackError::NotFound(_) => fail(format!("no padstack `{name}` in the {} library: see padstack.list", scope.as_str())),
        err => lib_error(err),
    })?;
    let gone = if permanent { "deleted for good" } else { "moved to the trash" };
    Ok(format!("padstack `{name}` of the {} library {gone}", scope.as_str()))
}

/// How many pads and vias of the board record the name.
fn users(b: &Board, name: &str) -> usize {
    let pads = b.footprints.iter().flat_map(|f| f.pads.iter()).filter(|p| p.padstack.library == name).count();
    pads + b.vias.iter().filter(|v| v.padstack.library == name).count()
}

fn list(e: &Engine, p: &Params) -> R<String> {
    let libs = libs(e);
    let only = text(p, "scope").map(scope_of).transpose()?;
    let kind = text(p, "kind");
    if kind.is_some_and(|k| k != "pad" && k != "via") {
        return Err(fail("unknown kind: use pad or via"));
    }
    let mut lines = Vec::new();
    for (scope, name, shadowed) in libs.list().map_err(lib_error)? {
        if only.is_some_and(|s| s != scope) {
            continue;
        }
        let def = libs.library(scope).and_then(|l| l.load(&name));
        let is_via = def.as_ref().ok().map(|d| matches!(d.kind, PadstackKind::Via(_)));
        if kind.is_some_and(|k| is_via != Some(k == "via")) {
            continue;
        }
        let mut line = match &def {
            Ok(d) => format!("{name}\t{}\t{}", scope.as_str(), describe(d)),
            Err(err) => format!("{name}\t{}\t{err}", scope.as_str()),
        };
        if shadowed {
            line.push_str("\toverridden by the project's");
        } else if let Ok(b) = e.board() {
            let n = users(b, &name);
            if n > 0 {
                line.push_str(&format!("\tused {n}"));
            }
        }
        lines.push(line);
    }
    Ok(if lines.is_empty() { "no padstacks".to_owned() } else { lines.join("\n") })
}

/// `padstack.apply`: with `items` every one must be able to take the definition; from the
/// selection, what cannot is left alone.
fn apply(e: &mut Engine, selection: &SelectionHandle, name: &str, items: &str) -> R<String> {
    let (scope, def) = libs(e).resolve(name).map_err(lib_error)?;
    let explicit = !items.trim().is_empty();
    let uuids = resolve_uuids(e, selection, items)?;
    let want: HashSet<&str> = uuids.iter().map(String::as_str).collect();
    let is_via = matches!(def.kind, PadstackKind::Via(_));
    let b = e.board()?;
    let mut ops = Vec::new();
    let mut taken: HashSet<&str> = HashSet::new();
    let (mut pads, mut vias) = (0usize, 0usize);
    if is_via {
        for v in b.vias.iter().filter(|v| want.contains(v.uuid.as_str())) {
            let mut next = v.clone();
            def.apply_to_via(&mut next, b).map_err(lib_error)?;
            taken.insert(v.uuid.as_str());
            vias += 1;
            if next != *v {
                ops.push(Op::Replace(Item::Via(next)));
            }
        }
    } else {
        for f in b.footprints.iter() {
            let whole = want.contains(f.uuid.as_str());
            for pad in &f.pads {
                if !(want.contains(pad.uuid.as_str()) || whole && !pad.kind.is_aperture_only()) {
                    continue;
                }
                let next = def.apply_to_footprint_pad(f, pad, b).map_err(lib_error)?;
                taken.insert(pad.uuid.as_str());
                if whole {
                    taken.insert(f.uuid.as_str());
                }
                pads += 1;
                if next != *pad {
                    ops.push(Op::Replace(Item::Pad(next)));
                }
            }
        }
    }
    let wanted = if is_via { "vias" } else { "pads" };
    if explicit && let Some(left) = uuids.iter().find(|u| !taken.contains(u.as_str())) {
        return Err(fail(format!("padstack `{name}` applies to {wanted}, which {left} is not")));
    }
    if pads + vias == 0 {
        return Err(fail(format!("no {wanted} in the selection for padstack `{name}`")));
    }
    let changed = ops.len();
    if !ops.is_empty() {
        e.apply(ops)?;
    }
    Ok(format!("applied the {} padstack `{name}` to {} {wanted} ({changed} changed)", scope.as_str(), pads + vias))
}

/// `padstack.update`: the board's pads and vias, or those of `items`, follow their library
/// definitions again. The reply is the report, the same for a preview as for the change.
fn update(e: &mut Engine, selection: &SelectionHandle, items: &str, keep_overrides: bool, preview: bool) -> R<String> {
    let scope = if items.trim().is_empty() {
        UpdateScope::Board
    } else {
        let uuids = resolve_uuids(e, selection, items)?;
        let b = e.board()?;
        let held: HashSet<&str> = b.footprints.iter().flat_map(|f| std::iter::once(f.uuid.as_str()).chain(f.pads.iter().map(|p| p.uuid.as_str()))).chain(b.vias.iter().map(|v| v.uuid.as_str())).collect();
        if let Some(other) = uuids.iter().find(|u| !held.contains(u.as_str())) {
            return Err(fail(format!("padstacks are on pads and vias, which {other} is not")));
        }
        UpdateScope::Items(uuids.into_iter().collect())
    };
    let libs = libs(e);
    let (ops, report) = update_padstacks(e.board()?, &libs, &scope, keep_overrides);
    if !preview && !ops.is_empty() {
        e.apply(ops)?;
    }
    Ok(report.to_string())
}

fn spec(id: &str, title: &str, description: &str, menu: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some(menu.into());
    s.keywords = id.split(['.', '_']).chain(title.split_whitespace()).chain(["padstack", "library", "pad", "via"]).map(str::to_lowercase).collect();
    s.mcp_name = Some(id.replace('.', "_"));
    s.params = params;
    s.example = Some(example.into());
    s
}

fn name_param() -> ParamSpec {
    ParamSpec::required("name", ParamType::Text).doc("The padstack's name, which is also its file name.")
}

fn scope_param() -> ParamSpec {
    ParamSpec::optional_keep("scope", ParamType::Text)
        .doc("The library: project (the padstacks directory beside the open board; the default when a board is open) or global (the user's).")
        .choices(["project", "global"])
}

fn definition_params() -> Vec<ParamSpec> {
    let t = |n: &str, doc: &str| ParamSpec::optional_keep(n, ParamType::Text).doc(doc);
    let l = |n: &str, doc: &str| ParamSpec::optional_keep(n, ParamType::Length).unit("mm").doc(doc);
    vec![
        name_param(),
        t("kind", "pad or via. Default: via when a via field is given, else pad.").choices(["pad", "via"]),
        t("from", "A pad (U1.1) or via (uuid) of the board to take the definition from, per-layer shapes included."),
        t("pad_type", "Pad type: smd, thru_hole, np_thru_hole or connect. Default: thru_hole with a drill, else smd.").choices(["smd", "thru_hole", "np_thru_hole", "connect"]),
        t("shape", "Pad shape. Default: circle when width and height are equal, else rect.").choices(["circle", "rect", "oval", "roundrect"]),
        ParamSpec::optional_keep("corner_ratio", ParamType::Num).doc("Corner radius of a rounded rectangle as a part of the shorter side, 0 to 0.5."),
        l("size", "Pad width, or via pad diameter."),
        l("height", "Pad height. Default: the width."),
        l("drill", "Hole diameter, or the width of a pad's oval hole."),
        l("drill_height", "Height of a pad's oval hole."),
        t("via_type", "Via type: through, blind, buried, micro, stacked_micro or staggered_micro.").choices(["through", "blind", "buried", "micro", "stacked_micro", "staggered_micro"]),
        t("start", "The via's first copper layer, e.g. F.Cu."),
        t("end", "The via's last copper layer, e.g. In1.Cu."),
        t("slot", "Hole shape of a micro via: oval or rect slot, or none for a round hole.").choices(["oval", "rect", "none"]),
        l("slot_length", "Length of the slot."),
        l("slot_width", "Width of the slot."),
        ParamSpec::optional_keep("slot_rotation", ParamType::Angle).unit("deg").doc("Direction of the slot's length in degrees; 0 is along x."),
        l("mask_margin", "Solder mask expansion."),
        l("paste_margin", "Solder paste expansion (negative shrinks)."),
        l("thermal_gap", "Thermal relief gap."),
        l("thermal_width", "Thermal relief spoke width."),
        scope_param(),
        t("definition", "A whole definition as the text of a padstack file, which replaces a stored one; the other fields given change it."),
    ]
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    const MENU: &str = "File/Padstacks";
    reg.register(
        spec("padstack.new", "New Padstack", "Define a named pad or via padstack in the project or global padstack library.", MENU, definition_params(), "padstack.new V04 kind=via size=0.45 drill=0.2"),
        Box::new(|e: &mut Engine, p: &Params| reply(store(e, p, true))),
    )?;
    reg.register(
        spec("padstack.save", "Save Padstack", "Write a padstack definition to a library, changing the fields given and replacing a definition of the same name.", MENU, definition_params(), "padstack.save V04 kind=via size=0.45 drill=0.2"),
        Box::new(|e: &mut Engine, p: &Params| reply(store(e, p, false))),
    )?;
    let permanent = ParamSpec::optional("permanent", ParamType::Bool, Value::Bool(false)).doc("Delete for good instead of moving the file to the trash.");
    reg.register(
        spec("padstack.delete", "Delete Padstack", "Delete a padstack definition from a library; pads and vias keep their shapes.", MENU, vec![name_param(), scope_param(), permanent], "padstack.delete V04"),
        Box::new(|e: &mut Engine, p: &Params| reply(delete(e, p))),
    )?;
    let kind = ParamSpec::optional_keep("kind", ParamType::Text).doc("Only pad or only via padstacks.").choices(["pad", "via"]);
    let mut s = spec("padstack.list", "List Padstacks", "List the padstacks of the project and global libraries and how many pads and vias use each.", MENU, vec![kind, scope_param()], "padstack.list");
    s.read_only = true;
    reg.register(s, Box::new(|e: &mut Engine, p: &Params| reply(list(e, p))))?;

    let sel = reg.selection();
    let items = ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
        .rest()
        .doc("Space-separated pad, via or footprint references or UUIDs; a footprint stands for its pads. Default: the selection.");
    let mut s = spec("padstack.apply", "Apply Padstack", "Give the selected pads or vias the shapes, drill and layers of a library padstack and record its name.", "Edit/Apply Padstack…", vec![name_param(), items], "padstack.apply V04");
    s.acts_on_selection = true;
    s.context = Some(ContextSpec { selection: SelectionState::NonEmpty, ..Default::default() });
    reg.register(s, Box::new(move |e: &mut Engine, p: &Params| reply(apply(e, &sel, text(p, "name").unwrap_or_default(), p.str("items").unwrap_or_default()))))?;

    let sel = reg.selection();
    let items = ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
        .rest()
        .doc("Space-separated pad, via or footprint references or UUIDs; a footprint stands for its pads. Default: every pad and via of the board.");
    let keep = ParamSpec::optional("keep_overrides", ParamType::Bool, Value::Bool(true))
        .doc("Keep the properties changed on a pad or via since it was given its padstack; false replaces them with the definition's.");
    let preview = ParamSpec::optional("preview", ParamType::Bool, Value::Bool(false)).doc("Give the report alone and change nothing.");
    let s = spec("padstack.update", "Update Padstacks from Library", "Give the pads and vias that record a library padstack its definition again and report each padstack changed, its items and the properties, and each name not found.", "Edit/Update Padstacks from Library", vec![items, keep, preview], "padstack.update preview=true");
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p: &Params| reply(update(e, &sel, p.str("items").unwrap_or_default(), p.bool("keep_overrides").unwrap_or(true), p.bool("preview").unwrap_or(false)))),
    )
}
