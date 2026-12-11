//! Placement commands whose parameters are more than properties (T1.143): `text.add`, `table.add`,
//! `table.add_generated`, `barcode.add`, `dimension.add`, `dimension.centre_mark` and `leader.add`.
//! Each builds one item and applies it as one commit, so it is one undo step. The uuid is derived
//! from the command, its arguments and the history length, so one command on one board writes the
//! same file through the registry, tl and MCP.

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::Op;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::annot::{
    Anchor, Barcode, BarcodeKind, Cell, DimKind, Dimension, Leader, Table, TableSource, TextItem,
};
use ticad_model::board::Board;
use ticad_model::item::Item;
use ticad_model::units::{Nm, Point};

fn done(r: Result<String, String>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(m) => Reply::error(m),
    }
}

/// 64-bit FNV-1a over `bytes` from the offset basis. The algorithm is fixed here, unlike the
/// std hashers, so a uuid does not change with the Rust toolchain.
fn fnv1a(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    bytes.iter().fold(OFFSET, |h, b| (h ^ u64::from(*b)).wrapping_mul(PRIME))
}

/// A fixed text form of a parameter value; floats by their bit pattern.
fn canonical(v: &Value) -> String {
    match v {
        Value::Text(s) => format!("text:{s}"),
        Value::Int(n) => format!("int:{n}"),
        Value::Num(x) => format!("num:{:016x}", x.to_bits()),
        Value::Bool(b) => format!("bool:{b}"),
        Value::Length(n) => format!("length:{n}"),
        Value::Angle(a) => format!("angle:{:016x}", a.to_bits()),
    }
}

/// A uuid that depends only on the command, its arguments and the history length. The arguments
/// are in name order (`Params` is a `BTreeMap`), so the text hashed is the same on every run.
fn derived_uuid(e: &Engine, id: &str, p: &Params) -> String {
    let len = e.s().map(|s| s.history().len()).unwrap_or(0);
    let mut text = format!("{id}\u{1}{len}");
    for (k, v) in &p.0 {
        text.push('\u{1}');
        text.push_str(k);
        text.push('=');
        text.push_str(&canonical(v));
    }
    let first = fnv1a(text.as_bytes());
    let second = fnv1a(format!("{first:016x}{id}").as_bytes());
    let s = format!("{first:016x}{second:016x}");
    format!(
        "{}-{}-{}-{}-{}",
        &s[0..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..32]
    )
}

/// An anchor written `REF.PAD` (a pad centre), `UUID.start` or `UUID.end` (a track end),
/// `UUID.centre` (an arc or circle centre) or `UUID.N` (vertex N of a graphic). It must name a
/// feature on the board now. Free points are not accepted yet.
fn parse_anchor(b: &Board, cmd: &str, s: &str) -> Result<Anchor, String> {
    let trimmed = s.trim();
    if let Some(prefix) = trimmed.get(..4)
        && prefix.eq_ignore_ascii_case("ref:")
    {
        let name = trimmed[4..].trim();
        if name.is_empty() {
            return Err(format!("{cmd}: reference point name after 'ref:' cannot be empty"));
        }
        if b.guides.point(name).is_none() {
            return Err(format!("{cmd}: unknown reference point '{name}'"));
        }
        return Ok(Anchor::RefPoint {
            name: name.to_string(),
        });
    }
    let bad = || {
        format!(
            "{cmd}: '{s}' is not an anchor (REF.PAD, UUID.start, UUID.end, UUID.centre, UUID.N or ref:NAME)"
        )
    };
    let (head, tail) = s.split_once('.').ok_or_else(bad)?;
    let anchor = match b.footprint(head) {
        Some(fp) => {
            let pad = fp
                .pads
                .iter()
                .find(|p| p.number == tail)
                .ok_or_else(|| format!("{cmd}: {head} has no pad {tail}"))?;
            Anchor::Pad {
                uuid: pad.uuid.clone(),
            }
        }
        None => {
            let uuid = head.to_owned();
            match tail {
                "start" => Anchor::TrackEnd { uuid, end: 0 },
                "end" => Anchor::TrackEnd { uuid, end: 1 },
                "centre" => Anchor::ArcCentre { uuid },
                n => Anchor::Vertex {
                    uuid,
                    index: n.parse().map_err(|_| bad())?,
                },
            }
        }
    };
    anchor
        .resolve(b)
        .ok_or_else(|| format!("{cmd}: {s} does not name a feature on the board"))?;
    Ok(anchor)
}

fn nm(p: &Params, name: &str) -> Nm {
    p.length(name).unwrap_or(0)
}

fn layer_of(e: &Engine, p: &Params) -> Result<ticad_model::layer::LayerId, String> {
    e.layer(p.str("layer").unwrap_or("Cmts.User"))
        .map_err(|x| x.0)
}

fn text_add(e: &mut Engine, id: &str, p: &Params) -> Result<String, String> {
    let uuid = derived_uuid(e, id, p);
    let layer = layer_of(e, p)?;
    let mut item = e
        .new_text_with_defaults(&uuid, p.str("text").unwrap_or(""), Point::new(nm(p, "x"), nm(p, "y")), layer)
        .map_err(|x| x.0)?;
    item.angle = p.num("rotation").unwrap_or(0.0);
    if let Some(s) = p.length("size") {
        item.size = (s, s);
        item.thickness = s / 8;
    }
    e.apply(vec![Op::Add(Item::Text(item))]).map_err(|x| x.0)?;
    Ok(format!("added text {uuid}"))
}

fn table_add(
    e: &mut Engine,
    id: &str,
    p: &Params,
    rows: i64,
    cols: i64,
    source: TableSource,
) -> Result<String, String> {
    let uuid = derived_uuid(e, id, p);
    let layer = layer_of(e, p)?;
    let table = if source == TableSource::None {
        if rows < 1 || cols < 1 {
            return Err(format!(
                "{id}: a table needs at least one row and one column"
            ));
        }
        let (r, c) = (rows as usize, cols as usize);
        Table {
            uuid: uuid.clone(),
            at: Point::new(nm(p, "x"), nm(p, "y")),
            layer,
            column_widths: vec![10_000_000; c],
            row_heights: vec![5_000_000; r],
            cells: (0..r * c).map(|_| Cell::new("")).collect(),
            ..Default::default()
        }
    } else {
        // A generated table takes its cells from its source when they are refreshed (T1.137).
        Table {
            uuid: uuid.clone(),
            at: Point::new(nm(p, "x"), nm(p, "y")),
            layer,
            source,
            ..Default::default()
        }
    };
    e.apply(vec![Op::Add(Item::Table(table))])
        .map_err(|x| x.0)?;
    Ok(format!("added table {uuid}"))
}

fn barcode_add(e: &mut Engine, id: &str, p: &Params) -> Result<String, String> {
    let uuid = derived_uuid(e, id, p);
    let kind = p.str("kind").unwrap_or("");
    let kind = BarcodeKind::from_name(kind).ok_or_else(|| {
        format!("{id}: unknown barcode kind '{kind}' (code39, code128, datamatrix or qrcode)")
    })?;
    let layer = e
        .layer(p.str("layer").unwrap_or("F.SilkS"))
        .map_err(|x| x.0)?;
    let item = Barcode {
        uuid: uuid.clone(),
        kind,
        content: p.str("content").unwrap_or("").to_owned(),
        at: Point::new(nm(p, "x"), nm(p, "y")),
        layer,
        ..Default::default()
    };
    item.check().map_err(|x| format!("{id}: {x:?}"))?;
    e.apply(vec![Op::Add(Item::Barcode(item))])
        .map_err(|x| x.0)?;
    Ok(format!("added barcode {uuid}"))
}

/// The dimension kind a `dimension.add` name stands for.
fn dim_kind(name: &str) -> Option<DimKind> {
    Some(match name {
        "aligned" => DimKind::Aligned,
        "horizontal" => DimKind::Horizontal,
        "vertical" => DimKind::Vertical,
        "ordinate_x" => DimKind::OrdinateX,
        "ordinate_y" => DimKind::OrdinateY,
        "radius" => DimKind::Radius,
        "diameter" => DimKind::Diameter,
        _ => return None,
    })
}

fn dimension_add(e: &mut Engine, id: &str, p: &Params) -> Result<String, String> {
    let uuid = derived_uuid(e, id, p);
    let name = p.str("kind").unwrap_or("");
    let kind = dim_kind(name).ok_or_else(|| format!("{id}: unknown dimension kind '{name}' (aligned, horizontal, vertical, ordinate_x, ordinate_y, radius or diameter)"))?;
    let height = nm(p, "height");
    let from = p.str("from").unwrap_or("");
    let to = p.str("to").unwrap_or("");
    let item = {
        let b = e.board().map_err(|x| x.0)?;
        let a = parse_anchor(b, id, from)?;
        let mut d = if matches!(kind, DimKind::Radius | DimKind::Diameter) {
            let rim = if to.is_empty() {
                None
            } else {
                Some(parse_anchor(b, id, to)?)
            };
            Dimension::radial_in(b, &uuid, kind, a, rim, height)
        } else {
            if to.is_empty() {
                return Err(format!("{id}: a {name} dimension needs two ends"));
            }
            let c = parse_anchor(b, id, to)?;
            Dimension::new_in(b, &uuid, kind, a, c, height)
        };
        d.refresh(b);
        Item::Dimension(d)
    };
    e.apply(vec![Op::Add(item)]).map_err(|x| x.0)?;
    Ok(format!("added dimension {uuid}"))
}

/// A leader: an arrow from the callout text at `x`, `y` to the target anchor, one commit.
fn leader_add(e: &mut Engine, id: &str, p: &Params) -> Result<String, String> {
    let uuid = derived_uuid(e, id, p);
    let layer = layer_of(e, p)?;
    let size = nm(p, "size");
    let item = {
        let b = e.board().map_err(|x| x.0)?;
        let target = parse_anchor(b, id, p.str("target").unwrap_or(""))?;
        let callout = TextItem {
            uuid: uuid.clone(),
            text: p.str("text").unwrap_or("").to_owned(),
            at: Point::new(nm(p, "x"), nm(p, "y")),
            layer,
            size: (size, size),
            thickness: size / 8,
            ..Default::default()
        };
        Item::Leader(Leader::new(&uuid, target, callout, b))
    };
    e.apply(vec![Op::Add(item)]).map_err(|x| x.0)?;
    Ok(format!("added leader {uuid}"))
}

fn centre_mark_add(e: &mut Engine, id: &str, p: &Params) -> Result<String, String> {
    let uuid = derived_uuid(e, id, p);
    let item = {
        let b = e.board().map_err(|x| x.0)?;
        let centre = parse_anchor(b, id, p.str("centre").unwrap_or(""))?;
        let mut d = Dimension::radial_in(b, &uuid, DimKind::CentreMark, centre, None, nm(p, "arm"));
        d.refresh(b);
        Item::Dimension(d)
    };
    e.apply(vec![Op::Add(item)]).map_err(|x| x.0)?;
    Ok(format!("added centre mark {uuid}"))
}

fn length(name: &str, default: Nm) -> ParamSpec {
    ParamSpec::optional(name, ParamType::Length, Value::Length(default)).unit("mm")
}

fn spec(
    id: &str,
    title: &str,
    description: &str,
    menu: &str,
    example: &str,
    keywords: &[&str],
) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = keywords.iter().map(|k| (*k).to_owned()).collect();
    s.menu = Some(menu.into());
    s.example = Some(example.into());
    s
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let layer = || ParamSpec::optional("layer", ParamType::Text, Value::Text("Cmts.User".into()));

    let mut s = spec(
        "text.add",
        "Add a Text",
        "Place a text string on a mechanical or documentation layer at a position.",
        "Place/Text",
        "text.add text=\"REV A\" x=10mm y=5mm",
        &["text", "string", "label"],
    );
    s.params = vec![
        ParamSpec::required("text", ParamType::Text),
        length("x", 0),
        length("y", 0),
        layer(),
        ParamSpec::optional_keep("size", ParamType::Length).unit("mm"),
        ParamSpec::optional("rotation", ParamType::Angle, Value::Angle(0.0)).unit("deg"),
    ];
    r.register(s, Box::new(|e, p| done(text_add(e, "text.add", p))))?;

    let mut s = spec(
        "table.add",
        "Add a Table",
        "Place an empty table of rows and columns on a mechanical or documentation layer.",
        "Place/Table",
        "table.add rows=3 cols=2 x=0mm y=0mm",
        &["table", "grid", "cells"],
    );
    s.params = vec![
        ParamSpec::required("rows", ParamType::Int),
        ParamSpec::required("cols", ParamType::Int),
        length("x", 0),
        length("y", 0),
        layer(),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            done(table_add(
                e,
                "table.add",
                p,
                p.int("rows").unwrap_or(0),
                p.int("cols").unwrap_or(0),
                TableSource::None,
            ))
        }),
    )?;

    let mut s = spec(
        "table.add_generated",
        "Add a Generated Table",
        "Place a table whose cells come from the board: its layer stack or its characteristics.",
        "Place/Table generated",
        "table.add_generated stack x=0mm y=0mm",
        &["table", "stack", "characteristics", "generated"],
    );
    s.params = vec![
        ParamSpec::required("source", ParamType::Text).doc("stack or characteristics"),
        length("x", 0),
        length("y", 0),
        layer(),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let source =
                match p.str("source").unwrap_or("") {
                    "stack" => TableSource::LayerStack,
                    "characteristics" => TableSource::BoardCharacteristics,
                    other => return done(Err(format!(
                        "table.add_generated: unknown source '{other}' (stack or characteristics)"
                    ))),
                };
            done(table_add(e, "table.add_generated", p, 0, 0, source))
        }),
    )?;

    let mut s = spec("barcode.add", "Add a Barcode", "Place a barcode or QR code on silkscreen or copper, with fixed text or text variables as its content.", "Place/Barcode", "barcode.add kind=qrcode content=\"SN-${serial}\" x=2mm y=2mm", &["barcode", "qr", "code", "datamatrix"]);
    s.params = vec![
        ParamSpec::required("kind", ParamType::Text).doc("code39, code128, datamatrix or qrcode"),
        ParamSpec::required("content", ParamType::Text),
        length("x", 0),
        length("y", 0),
        ParamSpec::optional("layer", ParamType::Text, Value::Text("F.SilkS".into())),
    ];
    r.register(s, Box::new(|e, p| done(barcode_add(e, "barcode.add", p))))?;

    let mut s = spec("dimension.add", "Add a Dimension", "Place a linear, ordinate, radius or diameter dimension between two anchors, each a pad or a feature of a board item.", "Place/Dimension", "dimension.add kind=aligned from=U1.1 to=U1.2", &["dimension", "measure", "linear", "radius"]);
    s.params = vec![
        ParamSpec::required("kind", ParamType::Text)
            .doc("aligned, horizontal, vertical, ordinate_x, ordinate_y, radius or diameter"),
        ParamSpec::required("from", ParamType::Text)
            .doc("REF.PAD, UUID.start, UUID.end, UUID.centre or UUID.N"),
        ParamSpec::optional("to", ParamType::Text, Value::Text(String::new()))
            .doc("the other anchor; for radius and diameter, empty for the default rim"),
        length("height", 3_000_000),
    ];
    r.register(
        s,
        Box::new(|e, p| done(dimension_add(e, "dimension.add", p))),
    )?;

    let mut s = spec(
        "dimension.centre_mark",
        "Add a Centre Mark",
        "Place a centre mark at the centre of an arc, a circle or a pad.",
        "Place/Centre mark",
        "dimension.centre_mark U1.1",
        &["centre", "mark", "arc", "circle"],
    );
    s.params = vec![
        ParamSpec::required("centre", ParamType::Text).doc("UUID.centre or REF.PAD"),
        length("arm", 1_000_000),
    ];
    r.register(
        s,
        Box::new(|e, p| done(centre_mark_add(e, "dimension.centre_mark", p))),
    )?;

    let mut s = spec(
        "leader.add",
        "Add a Leader",
        "Place a leader: an arrow from the callout text at x, y to a board object, a pad, a track end, a graphic vertex or an arc centre, with a callout that may contain text variables.",
        "Place/Leader",
        "leader.add target=U1.1 text=\"Pin 1\" x=10mm y=5mm",
        &["leader", "callout", "arrow", "pointer"],
    );
    s.params = vec![
        ParamSpec::required("target", ParamType::Text)
            .doc("REF.PAD, UUID.start, UUID.end, UUID.centre or UUID.N"),
        ParamSpec::required("text", ParamType::Text),
        length("x", 0),
        length("y", 0),
        layer(),
        length("size", 1_000_000),
    ];
    r.register(s, Box::new(|e, p| done(leader_add(e, "leader.add", p))))?;
    Ok(())
}
