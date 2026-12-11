//! Layer stack, layer names, regions and bend lines (REQ_BRD_023, 024, 031, 032, 033, 040, 048,
//! 055). Each command builds the new value of one board part and applies it as one
//! `Op::SetBoardPart`, so one undo step restores the old part exactly. The other stack settings
//! are `object.set` in the `object` family: a layer's weight, roughness, thickness, colour and
//! dielectric values as `object.set stack:<layer>`, and `stack.copper_finish` and
//! `stack.via_plating` as `object.set design`.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::Path;
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::board::Board;
use ticad_model::item::Item;
use ticad_model::layer::LayerId;
use ticad_model::region::{self, BendLine, BoardRegion, RegionKind};
use ticad_model::stack::{LayerStack, LayerUid, SpanError, StackKind, StackLayer, ViaKind, ViaSpan};
use ticad_model::units::{Nm, Point};
use ticad_project::materials::Materials;

fn done(r: Result<String, String>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(s) => Reply::error(s),
    }
}

fn board(e: &Engine) -> Result<&Board, String> {
    e.board().map_err(|x| x.0)
}

fn apply(e: &mut Engine, part: BoardPart) -> Result<(), String> {
    e.apply(vec![Op::SetBoardPart(part)]).map_err(|x| x.0)
}

/// Position of the stack layer `name`, top to bottom.
fn position(s: &LayerStack, name: &str) -> Result<usize, String> {
    s.layers.iter().position(|l| l.name == name).ok_or_else(|| format!("no stack layer named {name}"))
}

fn uid_of(s: &LayerStack, name: &str) -> Result<LayerUid, String> {
    Ok(s.layers[position(s, name)?].uid)
}

fn stack_kind(name: &str) -> Result<StackKind, String> {
    Ok(match name {
        "copper" => StackKind::Copper,
        "dielectric" => StackKind::Dielectric,
        "solder_mask" => StackKind::SolderMask,
        "silkscreen" => StackKind::Silkscreen,
        "paste" => StackKind::Paste,
        "finish" => StackKind::SurfaceFinish,
        _ => return Err(format!("unknown layer kind '{name}' (copper, dielectric, solder_mask, silkscreen, paste, finish)")),
    })
}

fn span_message(e: SpanError) -> String {
    match e {
        SpanError::MissingLayer => "a span names a layer the stack does not have".into(),
        SpanError::NotCopper => "a via span joins copper layers only".into(),
        SpanError::SameLayer => "a via span needs two different layers".into(),
        SpanError::Geometry => "the layers do not fit the span kind in this stack".into(),
        SpanError::DuplicateName => "a span with that name exists".into(),
    }
}

/// Spans that `after` breaks and `before` does not, as one refusal naming them. A span that was
/// already broken is not this edit's business, so it does not block the edit.
fn broken_spans(before: &LayerStack, after: &LayerStack) -> Result<(), String> {
    let was: Vec<&str> = before.invalid_spans().iter().map(|(s, _)| s.name.as_str()).collect();
    let now: Vec<String> = after
        .invalid_spans()
        .into_iter()
        .filter(|(s, _)| !was.contains(&s.name.as_str()))
        .map(|(s, e)| format!("{} ({})", s.name, span_message(e)))
        .collect();
    if now.is_empty() {
        Ok(())
    } else {
        Err(format!("the edit would break via spans: {}; remove or change them first", now.join(", ")))
    }
}

/// Number of tracks, vias, zones, graphics and pads on the board layer named `name`. A via
/// counts on every copper layer from its first layer to its second in stack order, so a blind
/// or buried via counts on the inner layers it passes through.
fn objects_on(b: &Board, name: &str) -> usize {
    let Some(id) = b.layer_by_name(name) else { return 0 };
    let copper: Vec<LayerId> = b.stack.layers.iter().filter(|l| l.kind == StackKind::Copper).filter_map(|l| b.layer_by_name(&l.name)).collect();
    let pos = |l: LayerId| copper.iter().position(|c| *c == l);
    let through = |v: &ticad_model::board::Via| match (pos(v.layers.0), pos(v.layers.1), pos(id)) {
        (Some(a), Some(c), Some(i)) => a.min(c) <= i && i <= a.max(c),
        _ => v.layers.0 == id || v.layers.1 == id,
    };
    b.tracks.iter().filter(|t| t.layer == id).count()
        + b.vias.iter().filter(|v| through(v)).count()
        + b.zones.iter().filter(|z| z.layers.contains(id)).count()
        + b.graphics.iter().filter(|g| g.layer == id).count()
        + b.footprints.iter().map(|f| f.pads.iter().filter(|p| p.layers.contains(id)).count() + f.graphics.iter().filter(|g| g.layer == id).count()).sum::<usize>()
}

fn insert_layer(e: &mut Engine, name: &str, kind: &str, thickness: Nm, at: i64) -> Result<String, String> {
    let kind = stack_kind(kind)?;
    let b = board(e)?;
    if name.is_empty() {
        return Err("a layer needs a name".into());
    }
    let mut s = b.stack.clone();
    if s.layers.iter().any(|l| l.name == name) {
        return Err(format!("a stack layer named {name} exists"));
    }
    if kind == StackKind::Copper && b.layer_by_name(name).is_none() {
        return Err(format!("copper layer {name} is not a board layer (name it F.Cu, In1.Cu, B.Cu ...)"));
    }
    let old_len = s.layers.len();
    let at = usize::try_from(at.max(0)).unwrap_or(usize::MAX).min(old_len);
    if s.symmetric && at * 2 != old_len {
        if kind == StackKind::Copper {
            return Err(format!(
                "cannot insert copper layer {name} at a non-centre position while stack.symmetric is on; turn stack.symmetric off or insert at the centre"
            ));
        }
        let mirror_name = format!("{name}_mirror");
        if s.layers.iter().any(|l| l.name == mirror_name) {
            return Err(format!(
                "cannot mirror insert of {name}: a stack layer named {mirror_name} already exists"
            ));
        }
        s.insert_layer(at, StackLayer::new(name, kind, thickness));
        let mirror_at = if at <= old_len / 2 { old_len + 1 - at } else { old_len - at };
        s.insert_layer(mirror_at, StackLayer::new(&mirror_name, kind, thickness));
    } else {
        s.insert_layer(at, StackLayer::new(name, kind, thickness));
    }
    broken_spans(&b.stack, &s)?;
    apply(e, BoardPart::Stack(Box::new(s)))?;
    Ok(format!("inserted layer {name} at position {at}"))
}

fn remove_layer(e: &mut Engine, name: &str) -> Result<String, String> {
    let b = board(e)?;
    let mut s = b.stack.clone();
    let i = position(&s, name)?;
    let n = objects_on(b, name);
    if n > 0 {
        return Err(format!("layer {name} carries {n} object(s); remove or move them before removing the layer"));
    }
    let mirror = ticad_engine::setup::symmetry::mirror_index(&s, i);
    if let Some(m) = mirror {
        let mirror_name = &s.layers[m].name;
        let mn = objects_on(b, mirror_name);
        if mn > 0 {
            return Err(format!("mirror layer {mirror_name} carries {mn} object(s); remove or move them before removing the layer"));
        }
        let (hi, lo) = if i > m { (i, m) } else { (m, i) };
        s.layers.remove(hi);
        s.layers.remove(lo);
    } else {
        s.layers.remove(i);
    }
    broken_spans(&b.stack, &s)?;
    apply(e, BoardPart::Stack(Box::new(s)))?;
    Ok(format!("removed layer {name}"))
}

fn move_layer(e: &mut Engine, name: &str, to: i64) -> Result<String, String> {
    let b = board(e)?;
    let mut s = b.stack.clone();
    let i = position(&s, name)?;
    let n = s.layers.len();
    let to = usize::try_from(to).ok().filter(|t| *t < n).ok_or_else(|| format!("position {to} is outside 0..{}", n - 1))?;
    let mirror = ticad_engine::setup::symmetry::mirror_index(&s, i);
    if s.symmetric && mirror.is_some() && to == n - 1 - to {
        return Err(format!(
            "cannot move mirrored layer {name} to the centre position {to} while stack.symmetric is on"
        ));
    }
    let mirror_uid = mirror.map(|m| s.layers[m].uid);
    let l = s.layers.remove(i);
    s.layers.insert(to, l);
    if let Some(uid) = mirror_uid {
        let m_to = n - 1 - to;
        if let Some(m_cur) = s.layers.iter().position(|x| x.uid == uid) && m_cur != m_to {
            let ml = s.layers.remove(m_cur);
            s.layers.insert(m_to, ml);
        }
    }
    broken_spans(&b.stack, &s)?;
    apply(e, BoardPart::Stack(Box::new(s)))?;
    Ok(format!("moved layer {name} to position {to}"))
}

fn set_material(e: &mut Engine, name: &str, material: &str, library: &str) -> Result<String, String> {
    let lib = Materials::load(Path::new(library)).map_err(|x| x.to_string())?;
    let sel = lib.select(material).ok_or_else(|| format!("no material {material} in {library}"))?;
    let mut s = board(e)?.stack.clone();
    let i = position(&s, name)?;
    ticad_engine::setup::symmetry::edit_layer_and_mirror(&mut s, i, |l| {
        l.apply_material(&sel);
        Ok(())
    })?;
    apply(e, BoardPart::Stack(Box::new(s)))?;
    Ok(format!("layer {name} is {material}"))
}

fn add_span(e: &mut Engine, name: &str, kind: &str, from: &str, to: &str) -> Result<String, String> {
    let kind = ViaKind::parse(kind).ok_or_else(|| format!("unknown via span kind '{kind}'"))?;
    let mut s = board(e)?.stack.clone();
    let span = ViaSpan { name: name.to_owned(), kind, from: uid_of(&s, from)?, to: uid_of(&s, to)? };
    s.add_span(span).map_err(span_message)?;
    apply(e, BoardPart::Stack(Box::new(s)))?;
    Ok(format!("added via span {name}"))
}

fn rename_layer(e: &mut Engine, layer: &str, name: &str) -> Result<String, String> {
    let b = board(e)?;
    let id = b.layer_by_name(layer).ok_or_else(|| format!("unknown layer {layer}"))?;
    let mut next = b.clone();
    next.set_layer_name(id, name).map_err(|x| x.to_string())?;
    let layers = next.layers;
    apply(e, BoardPart::Layers(layers))?;
    Ok(format!("layer {layer} is named {name}"))
}

fn add_user(e: &mut Engine, name: &str, function: &str) -> Result<String, String> {
    let mut next = board(e)?.clone();
    let id = next.add_user_layer(name, function).map_err(|x| x.to_string())?;
    let layers = next.layers;
    apply(e, BoardPart::Layers(layers))?;
    Ok(format!("added user layer {name} as {}", id.name()))
}

/// Four numbers in mm (`x0,y0,x1,y1` or `x0 y0 x1 y1`) as nanometres.
fn mm_quad(s: &str) -> Result<[Nm; 4], String> {
    let bad = || format!("'{s}' is not four numbers in mm");
    let v: Vec<f64> = s.split(|c: char| c == ',' || c.is_whitespace()).filter(|x| !x.is_empty()).map(|x| x.parse::<f64>()).collect::<Result<_, _>>().map_err(|_| bad())?;
    match v.as_slice() {
        [a, b, c, d] => Ok([*a, *b, *c, *d].map(|x| (x * 1_000_000.0).round() as Nm)),
        _ => Err(bad()),
    }
}

/// The UUID of a region, derived from its name. Region names are unique on a board, and a
/// derived UUID gives the same board through every front end, where a random one would differ.
fn region_uuid(name: &str) -> String {
    let fnv = |seed: u64| name.bytes().fold(seed, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3));
    let hex = format!("{:016x}{:016x}", fnv(0xcbf2_9ce4_8422_2325), fnv(0x6c62_272e_07bb_0142));
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

fn add_region(e: &mut Engine, name: &str, kind: &str, rect: &str) -> Result<String, String> {
    let kind = match kind {
        "rigid" => RegionKind::Rigid,
        "flex" => RegionKind::Flex,
        _ => return Err(format!("unknown region kind '{kind}' (rigid, flex)")),
    };
    let [x0, y0, x1, y1] = mm_quad(rect)?;
    if x0 == x1 || y0 == y1 {
        return Err("a region needs a rectangle with area".into());
    }
    let b = board(e)?;
    if name.is_empty() || b.regions.iter().any(|r| r.name == name) {
        return Err(format!("region name '{name}' is empty or in use"));
    }
    let outline = vec![Point::new(x0, y0), Point::new(x1, y0), Point::new(x1, y1), Point::new(x0, y1)];
    if let Some(r) = b.regions.iter().find(|r| region::outlines_overlap(&r.outline, &outline)) {
        return Err(format!("region {name} overlaps region {}", r.name));
    }
    let r = BoardRegion { uuid: region_uuid(name), name: name.to_owned(), outline, stack: b.stack.clone(), kind };
    e.apply(vec![Op::Add(Item::Region(r))]).map_err(|x| x.0)?;
    Ok(format!("added {} region {name}", kind.as_str()))
}

fn add_bend_line(e: &mut Engine, region_name: &str, line: &str, angle: f64, radius: Nm, sequence: i64) -> Result<String, String> {
    let b = board(e)?;
    let r = b.regions.iter().find(|r| r.name == region_name || r.uuid == region_name).ok_or_else(|| format!("no region named {region_name}"))?;
    let [x0, y0, x1, y1] = mm_quad(line)?;
    let sequence = u32::try_from(sequence).map_err(|_| "the sequence must be zero or more".to_string())?;
    let bl = BendLine { region: r.uuid.clone(), line: (Point::new(x0, y0), Point::new(x1, y1)), angle, radius, sequence };
    if let Some(problem) = region::bend_line_problem(b, &bl) {
        return Err(format!("region {region_name}: {problem}"));
    }
    let mut lines = b.bend_lines.clone();
    lines.push(bl);
    apply(e, BoardPart::BendLines(lines))?;
    Ok(format!("added a bend line in {region_name}"))
}

fn text(name: &str) -> ParamSpec {
    ParamSpec::required(name, ParamType::Text)
}

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some(
        match id.split('.').next() {
            Some("layer") => "Setup/Layers",
            Some("region") => "Setup/Regions",
            _ => "Setup/Layer stack",
        }
        .into(),
    );
    s.keywords = id.split(['.', '_']).chain(title.split_whitespace()).map(|k| k.to_lowercase()).collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register(
        spec(
            "stack.insert_layer",
            "Insert Stack Layer",
            "Insert a layer of kind copper, dielectric, solder_mask, silkscreen, paste or finish with the given thickness at position `at` (0 is the top); copper layers must be named as board layers.",
            vec![text("name"), text("kind"), ParamSpec::required("thickness", ParamType::Length).unit("mm"), ParamSpec::optional("at", ParamType::Int, Value::Int(0))],
            "stack.insert_layer In1.Cu copper 0.035mm 1",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            done(insert_layer(e, p.str("name").unwrap_or_default(), p.str("kind").unwrap_or_default(), p.length("thickness").unwrap_or(0), p.int("at").unwrap_or(0)))
        }),
    )?;
    reg.register(
        spec(
            "stack.remove_layer",
            "Remove Stack Layer",
            "Remove a stack layer, which is refused with the count while objects (tracks, vias, zones, graphics, pads) are on it.",
            vec![text("name")],
            "stack.remove_layer In2.Cu",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(remove_layer(e, p.str("name").unwrap_or_default()))),
    )?;
    reg.register(
        spec(
            "stack.move_layer",
            "Move Stack Layer",
            "Move a stack layer to position `to` (0 is the top).",
            vec![text("name"), ParamSpec::required("to", ParamType::Int)],
            "stack.move_layer In1.Cu 2",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(move_layer(e, p.str("name").unwrap_or_default(), p.int("to").unwrap_or(-1)))),
    )?;
    reg.register(
        spec(
            "stack.set_material",
            "Set Layer Material",
            "Select a material from the materials library file `library` into a stack layer: its name, permittivity, loss tangent and copper weight.",
            vec![text("name"), text("material"), text("library")],
            "stack.set_material dielectric1 \"Generic FR-4\" examples/materials/generic.toml",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            done(set_material(e, p.str("name").unwrap_or_default(), p.str("material").unwrap_or_default(), p.str("library").unwrap_or_default()))
        }),
    )?;
    reg.register(
        spec(
            "stack.add_span",
            "Add Via Span",
            "Permit a via span `name` of `kind` (through, blind, buried, micro, stacked_micro, staggered_micro) between two copper stack layers.",
            vec![text("name"), text("kind"), text("from"), text("to")],
            "stack.add_span blind1 blind F.Cu In1.Cu",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            done(add_span(e, p.str("name").unwrap_or_default(), p.str("kind").unwrap_or_default(), p.str("from").unwrap_or_default(), p.str("to").unwrap_or_default()))
        }),
    )?;
    reg.register(
        spec(
            "layer.rename",
            "Rename Layer",
            "Give a board layer a user name that the user interface and the outputs show, and clear it with an empty name.",
            vec![text("layer"), ParamSpec::optional("name", ParamType::Text, Value::Text(String::new()))],
            "layer.rename F.Cu Top",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(rename_layer(e, p.str("layer").unwrap_or_default(), p.str("name").unwrap_or_default()))),
    )?;
    reg.register(
        spec(
            "layer.add_user",
            "Add User Layer",
            "Add the next free mechanical user layer with a name and a function.",
            vec![text("name"), text("function")],
            "layer.add_user Courtyard courtyard",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(add_user(e, p.str("name").unwrap_or_default(), p.str("function").unwrap_or_default()))),
    )?;
    reg.register(
        spec(
            "region.add",
            "Add Region",
            "Add a named rigid or flex region with the rectangle `rect` [x0, y0, x1, y1] in mm, which takes a copy of the board stack and may not overlap another region.",
            vec![text("name"), text("kind"), ParamSpec::required("rect", ParamType::NumList)],
            "region.add flex_tail flex 10,10,40,30",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(add_region(e, p.str("name").unwrap_or_default(), p.str("kind").unwrap_or_default(), p.str("rect").unwrap_or_default()))),
    )?;
    reg.register(
        spec(
            "region.bend_line",
            "Add Bend Line",
            "Add a bend line in the flex region `region` (name or UUID): the line `line` [x0, y0, x1, y1] in mm, the bend angle in degrees, the radius and the fold sequence.",
            vec![
                text("region"),
                ParamSpec::required("line", ParamType::NumList),
                ParamSpec::required("angle", ParamType::Angle).unit("deg"),
                ParamSpec::required("radius", ParamType::Length).unit("mm"),
                ParamSpec::required("sequence", ParamType::Int),
            ],
            "region.bend_line flex_tail 20,10,20,30 90 1mm 1",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            done(add_bend_line(
                e,
                p.str("region").unwrap_or_default(),
                p.str("line").unwrap_or_default(),
                p.num("angle").unwrap_or(0.0),
                p.length("radius").unwrap_or(0),
                p.int("sequence").unwrap_or(0),
            ))
        }),
    )?;
    reg.register(
        spec(
            "stack.set_copper_count",
            "Set Copper Layer Count",
            "Set the number of copper layers (1 to 32); raising inserts inner copper and dielectric layers, and lowering removes inner layers or moves their items to `move_to`.",
            vec![
                ParamSpec::required("count", ParamType::Int).doc("Number of copper layers (1 to 32)."),
                ParamSpec::optional("move_to", ParamType::Text, Value::Text(String::new()))
                    .doc("Remaining copper layer to move items to when reducing count."),
            ],
            "stack.set_copper_count 4",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            let count = usize::try_from(p.int("count").unwrap_or(0)).unwrap_or(0);
            let move_to = p.str("move_to").filter(|s| !s.is_empty());
            done(e.stack_set_copper_count(count, move_to).map_err(|x| x.0))
        }),
    )?;
    reg.register(
        spec(
            "stack.set_layer_type",
            "Set Copper Layer Type",
            "Set a copper layer's type to signal, plane, mixed or jumper.",
            vec![
                text("layer").doc("Copper layer name."),
                text("kind").doc("Layer type: signal, plane, mixed or jumper."),
            ],
            "stack.set_layer_type F.Cu plane",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            done(
                e.stack_set_layer_type(
                    p.str("layer").unwrap_or_default(),
                    p.str("kind").unwrap_or_default(),
                )
                .map_err(|x| x.0),
            )
        }),
    )?;
    Ok(())
}
