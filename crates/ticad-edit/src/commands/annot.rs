//! Placement commands whose parameters are more than properties (T1.143): `text.add`, `table.add`,
//! `table.add_generated`, `barcode.add`, `dimension.add` and `dimension.centre_mark`. Each builds
//! one item and applies it as one commit, so it is one undo step. The uuid is derived from the
//! command, its arguments and the history length, so one command on one board writes the same
//! file through the registry, tl and MCP.

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use ticad_core::Op;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::annot::{
    Anchor, Barcode, BarcodeKind, Cell, DimKind, Dimension, Table, TableSource, TextItem,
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

/// A uuid that depends only on the command, its arguments and the history length.
fn derived_uuid(e: &Engine, id: &str, p: &Params) -> String {
    let len = e.s().map(|s| s.history().len()).unwrap_or(0);
    let mut h = DefaultHasher::new();
    (id, len).hash(&mut h);
    for (k, v) in &p.0 {
        format!("{k}={v:?}").hash(&mut h);
    }
    let first = h.finish();
    let mut h2 = DefaultHasher::new();
    (first, id).hash(&mut h2);
    let s = format!("{first:016x}{:016x}", h2.finish());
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
    let bad = || {
        format!(
            "{cmd}: '{s}' is not an anchor (REF.PAD, UUID.start, UUID.end, UUID.centre or UUID.N)"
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
    let size = nm(p, "size");
    let item = TextItem {
        uuid: uuid.clone(),
        text: p.str("text").unwrap_or("").to_owned(),
        at: Point::new(nm(p, "x"), nm(p, "y")),
        angle: p.num("rotation").unwrap_or(0.0),
        layer,
        size: (size, size),
        thickness: size / 8,
        ..Default::default()
    };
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
            Dimension::radial(&uuid, kind, a, rim, height)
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

fn centre_mark_add(e: &mut Engine, id: &str, p: &Params) -> Result<String, String> {
    let uuid = derived_uuid(e, id, p);
    let item = {
        let b = e.board().map_err(|x| x.0)?;
        let centre = parse_anchor(b, id, p.str("centre").unwrap_or(""))?;
        let mut d = Dimension::radial(&uuid, DimKind::CentreMark, centre, None, nm(p, "arm"));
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
        "Add a text",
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
        length("size", 1_000_000),
        ParamSpec::optional("rotation", ParamType::Angle, Value::Angle(0.0)).unit("deg"),
    ];
    r.register(s, Box::new(|e, p| done(text_add(e, "text.add", &p))))?;

    let mut s = spec(
        "table.add",
        "Add a table",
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
                &p,
                p.int("rows").unwrap_or(0),
                p.int("cols").unwrap_or(0),
                TableSource::None,
            ))
        }),
    )?;

    let mut s = spec(
        "table.add_generated",
        "Add a generated table",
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
            done(table_add(e, "table.add_generated", &p, 0, 0, source))
        }),
    )?;

    let mut s = spec("barcode.add", "Add a barcode", "Place a barcode or QR code on silkscreen or copper, with fixed text or text variables as its content.", "Place/Barcode", "barcode.add kind=qrcode content=\"SN-${serial}\" x=2mm y=2mm", &["barcode", "qr", "code", "datamatrix"]);
    s.params = vec![
        ParamSpec::required("kind", ParamType::Text).doc("code39, code128, datamatrix or qrcode"),
        ParamSpec::required("content", ParamType::Text),
        length("x", 0),
        length("y", 0),
        ParamSpec::optional("layer", ParamType::Text, Value::Text("F.SilkS".into())),
    ];
    r.register(s, Box::new(|e, p| done(barcode_add(e, "barcode.add", &p))))?;

    let mut s = spec("dimension.add", "Add a dimension", "Place a linear, ordinate, radius or diameter dimension between two anchors, each a pad or a feature of a board item.", "Place/Dimension", "dimension.add kind=aligned from=U1.1 to=U1.2", &["dimension", "measure", "linear", "radius"]);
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
        Box::new(|e, p| done(dimension_add(e, "dimension.add", &p))),
    )?;

    let mut s = spec(
        "dimension.centre_mark",
        "Add a centre mark",
        "Place a centre mark at the centre of an arc, a circle or a pad.",
        "Place/Centre mark",
        "dimension.centre_mark centre=<uuid>.centre",
        &["centre", "mark", "arc", "circle"],
    );
    s.params = vec![
        ParamSpec::required("centre", ParamType::Text).doc("UUID.centre or REF.PAD"),
        length("arm", 1_000_000),
    ];
    r.register(
        s,
        Box::new(|e, p| done(centre_mark_add(e, "dimension.centre_mark", &p))),
    )?;
    Ok(())
}
