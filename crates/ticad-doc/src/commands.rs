//! The operations of the drawing editor (ARCH_OUT_007).
//!
//! An open drawing is edited on the board canvas, so that the board's tools, selection,
//! properties, commits and undo apply to it unchanged. [`to_board`] lays the sheets out side by
//! side on a board and [`from_board`] reads them back:
//!
//! * a sheet is a locked frame on `Dwgs.User` with its name above it, and a view is a frame on a
//!   sheet (moving or deleting the frame moves or deletes the view);
//! * what the canvas holds nowhere else (sheet names, view settings, table sources, nodes this
//!   version does not know) is in `generated` records, which the history carries like any item;
//! * annotations and tables are the board's own items. Each belongs to the sheet whose column it
//!   stands in, and is stored relative to that sheet's top left corner. A lock on one, or on a
//!   view, is stored with its sheet.
//!
//! Anything else the canvas can be given has no place in the file, so [`from_board`] refuses it.
//!
//! The operations only return [`Op`]s, so each command is one commit of the open document.

use crate::drawing::{Annotation, DocError, Drawing, DrawingSheet, Scale, ViewRef};
use crate::file;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::ops::{BoardPart, ItemRef};
use ticad_core::{Op, new_uuid};
use ticad_model::annot::{HAlign, Table, TableSource, TextItem, VAlign};
use ticad_model::compare::{Change, Section, compare};
use ticad_model::group::Generated;
use ticad_model::sheet::Sheet as Paper;
use ticad_model::{Board, Graphic, GraphicGeom, Item, ItemKind, LayerId, NetId, Nm, Point, Rect, Shape, fmt_mm, parse_mm};
use ticad_project::write_atomic;
use ticad_sexpr::Sexpr;

/// The record that marks a canvas as a drawing.
const DRAWING: &str = "ticad_drawing";
const SHEET: &str = "ticad_drawing_sheet";
const VIEW: &str = "ticad_drawing_view";
const DRAWING_UUID: &str = "ticad-drawing";
/// The space between two sheets on the canvas.
const GAP: Nm = 20_000_000;
/// The height of a sheet's name above its frame.
const NAME_SIZE: Nm = 4_000_000;
const FRAME_WIDTH: Nm = 250_000;
/// The size of a view of the whole board when there is no board to measure.
const UNKNOWN_EXTENTS: (Nm, Nm) = (100_000_000, 80_000_000);

/// The empty canvas: the layers annotations and tables can stand on.
const CANVAS: &str = r#"(kicad_pcb (version 20260206) (generator "ticad")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal)
    (9 "F.Adhes" user "F.Adhesive") (11 "B.Adhes" user "B.Adhesive") (13 "F.Paste" user) (15 "B.Paste" user)
    (5 "F.SilkS" user "F.Silkscreen") (7 "B.SilkS" user "B.Silkscreen") (1 "F.Mask" user) (3 "B.Mask" user)
    (17 "Dwgs.User" user "User.Drawings") (19 "Cmts.User" user "User.Comments") (21 "Eco1.User" user "User.Eco1")
    (23 "Eco2.User" user "User.Eco2") (25 "Edge.Cuts" user) (27 "Margin" user) (31 "F.CrtYd" user "F.Courtyard")
    (29 "B.CrtYd" user "B.Courtyard") (35 "F.Fab" user) (33 "B.Fab" user)))"#;

fn fail<T>(message: impl Into<String>) -> Result<T, DocError> {
    Err(DocError(message.into()))
}

/// Whether `path` names a drawing file.
pub fn is_drawing_path(path: &Path) -> bool {
    path.extension().is_some_and(|x| x == file::EXTENSION)
}

/// Whether the canvas holds a drawing.
pub fn is_drawing(board: &Board) -> bool {
    board.generated.iter().any(|g| g.kind == DRAWING)
}

/// One sheet as it stands on the canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetInfo {
    pub uuid: String,
    pub name: String,
    pub paper: Paper,
    /// The canvas position of the sheet's top left corner.
    pub origin: Point,
    /// How many views stand on the sheet.
    pub views: usize,
}

impl SheetInfo {
    /// The sheet's frame on the canvas.
    pub fn frame(&self) -> Rect {
        let (w, h) = self.paper.effective_size();
        Rect { min: self.origin, max: self.origin + Point::new(w, h) }
    }
}

/// A view to place on a sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewSpec {
    /// The top left corner, from the sheet's.
    pub at: Point,
    /// The part of the board shown; None shows the whole board.
    pub region: Option<Rect>,
    pub layers: BTreeSet<LayerId>,
    pub scale: Scale,
}

fn atom(name: &str, args: Vec<Sexpr>) -> Sexpr {
    let mut v = vec![Sexpr::atom(name)];
    v.extend(args);
    Sexpr::list(v)
}

fn record(kind: &str, uuid: String, name: String, params: Vec<Sexpr>, members: Vec<String>) -> Generated {
    Generated { uuid, kind: kind.to_owned(), name, params, members }
}

fn param<'a>(g: &'a Generated, head: &str) -> impl Iterator<Item = &'a Sexpr> {
    g.params.iter().filter(move |p| p.head() == Some(head))
}

fn frame_graphic(uuid: &str, rect: Rect) -> Graphic {
    Graphic {
        geom: GraphicGeom::Simple(Shape::Rect { a: rect.min, b: rect.max }),
        layer: LayerId::DWGS_USER,
        width: FRAME_WIDTH,
        filled: false,
        net: NetId::NONE,
        uuid: uuid.to_owned(),
    }
}

/// The top left corner of a frame, ignoring its line width.
fn corner(g: &Graphic) -> Option<Point> {
    let min = |pts: &[Point]| pts.iter().copied().reduce(|a, b| Point::new(a.x.min(b.x), a.y.min(b.y)));
    match &g.geom {
        GraphicGeom::Simple(Shape::Rect { a, b }) => min(&[*a, *b]),
        GraphicGeom::Poly(pts) => min(pts),
        _ => None,
    }
}

fn graphic<'a>(board: &'a Board, uuid: &str) -> Option<&'a Graphic> {
    board.graphics.iter().find(|g| g.uuid == uuid)
}

fn name_uuid(sheet: &str) -> String {
    format!("{sheet}-name")
}

fn name_text(sheet: &str, name: &str, origin: Point) -> TextItem {
    TextItem {
        uuid: name_uuid(sheet),
        text: name.to_owned(),
        at: origin - Point::new(0, 1_000_000),
        layer: LayerId::CMTS_USER,
        size: (NAME_SIZE, NAME_SIZE),
        thickness: NAME_SIZE / 8,
        h: HAlign::Left,
        v: VAlign::Bottom,
        ..Default::default()
    }
}

fn sheet_record(sheet: &str, name: &str, paper: &Paper, extra: &[Sexpr], sources: Vec<Sexpr>) -> Generated {
    let mut params = vec![atom("paper", vec![Sexpr::string(paper.format())])];
    params.extend(extra.iter().map(|e| atom("extra", vec![e.clone()])));
    params.extend(sources);
    record(SHEET, format!("sheet:{sheet}"), name.to_owned(), params, vec![sheet.to_owned(), name_uuid(sheet)])
}

fn view_record(view: &ViewRef) -> Generated {
    record(VIEW, format!("view:{}", view.uuid), String::new(), vec![file::view_node(view)], vec![view.uuid.clone()])
}

/// The size a view takes on its sheet.
fn view_size(region: Option<Rect>, scale: Scale, extents: Option<Rect>) -> (Nm, Nm) {
    let (w, h) = region.or(extents).map_or(UNKNOWN_EXTENTS, |r| (r.width(), r.height()));
    let scaled = |v: Nm| (i128::from(v) * i128::from(scale.paper) / i128::from(scale.board.max(1))).clamp(1, 1_000_000_000_000) as Nm;
    (scaled(w), scaled(h))
}

fn shift_text(t: &mut TextItem, by: Point) {
    t.at = t.at + by;
    t.outline = None;
}

fn shift(a: &mut Annotation, by: Point) {
    match a {
        Annotation::Text(t) => shift_text(t, by),
        Annotation::Dimension(d) => {
            d.last = [d.last[0] + by, d.last[1] + by];
            d.last_c = d.last_c + by;
        }
        Annotation::Leader(l) => {
            shift_text(&mut l.callout, by);
            l.last = l.last + by;
        }
        Annotation::Barcode(b) => b.at = b.at + by,
        Annotation::RefPoint(p) => p.pos = p.pos + by,
    }
}

/// Where an annotation stands: the point that decides which sheet holds it.
fn stands_at(a: &Annotation) -> Point {
    match a {
        Annotation::Text(t) => t.at,
        Annotation::Dimension(d) => d.last[0],
        Annotation::Leader(l) => l.callout.at,
        Annotation::Barcode(b) => b.at,
        Annotation::RefPoint(p) => p.pos,
    }
}

/// The canvas of a drawing. `extents` is the size of the board its views show, when known.
pub fn to_board(drawing: &Drawing, extents: Option<Rect>) -> Result<Board, DocError> {
    let mut left = 0;
    let origins: Vec<Point> = drawing
        .sheets
        .iter()
        .map(|sheet| {
            let origin = Point::new(left, 0);
            left += sheet.paper.effective_size().0 + GAP;
            origin
        })
        .collect();
    lay_out(drawing, extents, &origins)
}

/// The canvas of a drawing whose sheets have their top left corners at `origins`, one for each.
fn lay_out(drawing: &Drawing, extents: Option<Rect>, origins: &[Point]) -> Result<Board, DocError> {
    let tree = ticad_sexpr::parse(CANVAS).map_err(|e| DocError(e.to_string()))?;
    let mut b = ticad_model::read::board_from_tree(&tree, None).map_err(|e| DocError(e.to_string()))?;
    let mut params = Vec::new();
    if let Some(r) = &drawing.board_revision {
        params.push(atom("board_revision", vec![Sexpr::string(r)]));
    }
    params.extend(drawing.extra.iter().map(|e| atom("extra", vec![e.clone()])));
    b.generated.push(record(DRAWING, DRAWING_UUID.to_owned(), String::new(), params, Vec::new()));

    for (sheet, &origin) in drawing.sheets.iter().zip(origins) {
        let (w, h) = sheet.paper.effective_size();
        b.graphics.push(frame_graphic(&sheet.uuid, Rect { min: origin, max: origin + Point::new(w, h) }));
        b.texts.push(name_text(&sheet.uuid, &sheet.name, origin));
        b.locks.insert(sheet.uuid.clone());
        b.locks.insert(name_uuid(&sheet.uuid));

        for view in &sheet.views {
            let min = origin + view.at;
            let (w, h) = view_size(view.region, view.scale, extents);
            b.graphics.push(frame_graphic(&view.uuid, Rect { min, max: min + Point::new(w, h) }));
            b.generated.push(view_record(view));
        }
        for annotation in &sheet.annotations {
            let mut a = annotation.clone();
            shift(&mut a, origin);
            match a {
                Annotation::Text(t) => {
                    b.texts.push(t);
                }
                Annotation::Dimension(d) => {
                    b.dimensions.push(d);
                }
                Annotation::Leader(l) => {
                    b.leaders.push(l);
                }
                Annotation::Barcode(c) => {
                    b.barcodes.push(c);
                }
                Annotation::RefPoint(p) => b.guides.points.push(p),
            }
        }
        let mut sources = Vec::new();
        for table in &sheet.tables {
            let mut t = table.clone();
            t.at = t.at + origin;
            // A generated table would be rebuilt from the canvas, which has nothing to report:
            // its rows are kept as they are and its source is remembered.
            if t.source != TableSource::None {
                sources.push(atom("table_source", vec![Sexpr::string(&t.uuid), Sexpr::string(t.source.name())]));
                t.source = TableSource::None;
            }
            b.tables.push(t);
        }
        b.generated.push(sheet_record(&sheet.uuid, &sheet.name, &sheet.paper, &sheet.extra, sources));
        b.locks.extend(sheet.locked.iter().cloned());
    }
    Ok(b)
}

/// The sheets of a canvas, left to right.
pub fn sheets(board: &Board) -> Vec<SheetInfo> {
    let mut out: Vec<SheetInfo> = board
        .generated
        .iter()
        .filter(|g| g.kind == SHEET)
        .filter_map(|g| {
            let uuid = g.members.first()?;
            let origin = corner(graphic(board, uuid)?)?;
            let paper = param(g, "paper").next().and_then(|p| p.arg(0)).and_then(Sexpr::as_str).and_then(|p| Paper::parse(p).ok())?;
            Some(SheetInfo { uuid: uuid.clone(), name: g.name.clone(), paper, origin, views: 0 })
        })
        .collect();
    out.sort_by_key(|s| (s.origin.x, s.origin.y));
    for (_, at) in views(board) {
        if let Some(i) = holding(&out, at) {
            out[i].views += 1;
        }
    }
    out
}

/// The view records whose frame is on the canvas, with the frame's corner.
fn views(board: &Board) -> impl Iterator<Item = (&Generated, Point)> {
    board
        .generated
        .iter()
        .filter(|g| g.kind == VIEW)
        .filter_map(|g| Some((g, corner(graphic(board, g.members.first()?)?)?)))
}

/// The sheet whose column `p` stands in, or else the nearest one.
fn holding(sheets: &[SheetInfo], p: Point) -> Option<usize> {
    let distance = |s: &SheetInfo| {
        let f = s.frame();
        let (left, right) = (f.min.x - GAP / 2, f.max.x + GAP / 2);
        if p.x < left { left - p.x } else { (p.x - right + 1).max(0) }
    };
    (0..sheets.len()).min_by_key(|i| distance(&sheets[*i]))
}

/// The sheet `key` names: its number from the left (from 1), its name or its UUID.
pub fn find_sheet(board: &Board, key: &str) -> Result<SheetInfo, DocError> {
    if !is_drawing(board) {
        return fail("no drawing is open");
    }
    let all = sheets(board);
    let found = match key.parse::<usize>() {
        Ok(n) => n.checked_sub(1).and_then(|i| all.get(i)),
        Err(_) => all.iter().find(|s| s.name == key || s.uuid == key),
    };
    found.cloned().ok_or_else(|| DocError(format!("no sheet `{key}`: the drawing has {} sheet(s)", all.len())))
}

/// A sheet name no other sheet of `all` holds, that cannot be taken for a sheet number.
fn check_name(all: &[SheetInfo], name: &str) -> Result<(), DocError> {
    if name.trim().is_empty() || name != name.trim() || name.chars().any(char::is_control) {
        return fail("a sheet name must not be empty, start or end with a space, or hold control characters");
    }
    if name.parse::<usize>().is_ok() {
        return fail(format!("`{name}` is not a sheet name: a number names a sheet by its position"));
    }
    if all.iter().any(|s| s.name == name) {
        return fail(format!("the drawing already has a sheet `{name}`"));
    }
    Ok(())
}

/// A UUID no item of the canvas holds.
fn fresh_uuid(board: &Board) -> String {
    let taken: HashSet<&str> = board
        .graphics
        .iter()
        .map(|g| g.uuid.as_str())
        .chain(board.texts.iter().map(|x| x.uuid.as_str()))
        .chain(board.dimensions.iter().map(|x| x.uuid.as_str()))
        .chain(board.leaders.iter().map(|x| x.uuid.as_str()))
        .chain(board.barcodes.iter().map(|x| x.uuid.as_str()))
        .chain(board.tables.iter().map(|x| x.uuid.as_str()))
        .collect();
    loop {
        let id = new_uuid();
        if !taken.contains(id.as_str()) {
            return id;
        }
    }
}

/// The commit that adds a sheet after the last one. Returns it with the sheet's name.
pub fn add_sheet(board: &Board, name: Option<&str>, paper: Paper) -> Result<(Vec<Op>, String), DocError> {
    if !is_drawing(board) {
        return fail("no drawing is open");
    }
    let all = sheets(board);
    let name = match name {
        Some(n) => n.to_owned(),
        None => (all.len() + 1..).map(|n| format!("Sheet {n}")).find(|n| all.iter().all(|s| &s.name != n)).unwrap_or_default(),
    };
    check_name(&all, &name)?;
    let origin = Point::new(all.iter().map(|s| s.frame().max.x + GAP).max().unwrap_or(0), 0);
    let uuid = fresh_uuid(board);
    let (w, h) = paper.effective_size();
    let ops = vec![
        Op::Add(Item::Graphic(frame_graphic(&uuid, Rect { min: origin, max: origin + Point::new(w, h) }))),
        Op::Add(Item::Text(name_text(&uuid, &name, origin))),
        Op::Add(Item::Generated(sheet_record(&uuid, &name, &paper, &[], Vec::new()))),
        Op::SetLocked { items: vec![ItemRef::new(ItemKind::Graphic, &uuid), ItemRef::new(ItemKind::Text, name_uuid(&uuid))], locked: true },
    ];
    Ok((ops, name))
}

fn sheet_of<'a>(board: &'a Board, sheet: &str) -> Result<&'a Generated, DocError> {
    board
        .generated
        .iter()
        .find(|g| g.kind == SHEET && g.members.first().is_some_and(|m| m == sheet))
        .ok_or_else(|| DocError("the sheet has no record".to_owned()))
}

/// The commit that removes a sheet with everything on it. The other sheets stay where they are.
pub fn remove_sheet(board: &Board, key: &str) -> Result<(Vec<Op>, String), DocError> {
    let sheet = find_sheet(board, key)?;
    let all = sheets(board);
    let here = |p: Point| holding(&all, p).is_some_and(|i| all[i].uuid == sheet.uuid);
    let mut items: Vec<ItemRef> = Vec::new();
    for (g, at) in views(board) {
        if here(at) {
            items.push(ItemRef::new(ItemKind::Graphic, &g.members[0]));
            items.push(ItemRef::new(ItemKind::Generated, &g.uuid));
        }
    }
    let names: HashSet<String> = all.iter().map(|s| name_uuid(&s.uuid)).collect();
    items.extend(board.texts.iter().filter(|t| !names.contains(&t.uuid) && here(t.at)).map(|t| ItemRef::new(ItemKind::Text, &t.uuid)));
    items.extend(board.dimensions.iter().filter(|d| here(d.last[0])).map(|d| ItemRef::new(ItemKind::Dimension, &d.uuid)));
    items.extend(board.leaders.iter().filter(|l| here(l.callout.at)).map(|l| ItemRef::new(ItemKind::Leader, &l.uuid)));
    items.extend(board.barcodes.iter().filter(|c| here(c.at)).map(|c| ItemRef::new(ItemKind::Barcode, &c.uuid)));
    items.extend(board.tables.iter().filter(|t| here(t.at)).map(|t| ItemRef::new(ItemKind::Table, &t.uuid)));
    items.push(ItemRef::new(ItemKind::Generated, &sheet_of(board, &sheet.uuid)?.uuid));
    items.push(ItemRef::new(ItemKind::Text, name_uuid(&sheet.uuid)));
    items.push(ItemRef::new(ItemKind::Graphic, &sheet.uuid));

    let locked: Vec<ItemRef> = items.iter().filter(|r| board.locks.contains(&r.uuid)).cloned().collect();
    let mut ops = vec![Op::SetLocked { items: locked, locked: false }];
    ops.extend(items.into_iter().map(Op::Remove));
    if board.guides.points.iter().any(|p| here(p.pos)) {
        let mut guides = board.guides.clone();
        guides.points.retain(|p| !here(p.pos));
        ops.push(Op::SetBoardPart(BoardPart::Guides(guides)));
    }
    Ok((ops, sheet.name))
}

/// The commit that renames a sheet. Returns it with the old name.
pub fn rename_sheet(board: &Board, key: &str, name: &str) -> Result<(Vec<Op>, String), DocError> {
    let sheet = find_sheet(board, key)?;
    if sheet.name == name {
        return Ok((Vec::new(), sheet.name));
    }
    check_name(&sheets(board), name)?;
    let mut record = sheet_of(board, &sheet.uuid)?.clone();
    record.name = name.to_owned();
    let label = name_uuid(&sheet.uuid);
    let locked = vec![ItemRef::new(ItemKind::Text, &label)];
    let ops = vec![
        Op::SetLocked { items: locked.clone(), locked: false },
        Op::Replace(Item::Text(name_text(&sheet.uuid, name, sheet.origin))),
        Op::Replace(Item::Generated(record)),
        Op::SetLocked { items: locked, locked: true },
    ];
    Ok((ops, sheet.name))
}

/// The commit that places a view of the board on a sheet. `extents` is the size of the board.
pub fn place_view(board: &Board, key: &str, spec: ViewSpec, extents: Option<Rect>) -> Result<(Vec<Op>, String), DocError> {
    let sheet = find_sheet(board, key)?;
    if spec.scale.paper == 0 || spec.scale.board == 0 {
        return fail("a view's scale must not be zero");
    }
    if spec.region.is_some_and(|r| r.width() <= 0 || r.height() <= 0) {
        return fail("a view's region must not be empty");
    }
    if spec.region.is_none() && extents.is_none() {
        return fail("there is no board beside the drawing to measure: give region=x0,y0,x1,y1");
    }
    if spec.layers.is_empty() {
        return fail("a view shows at least one layer");
    }
    let (w, h) = sheet.paper.effective_size();
    if spec.at.x < 0 || spec.at.y < 0 || spec.at.x >= w || spec.at.y >= h {
        return fail(format!("{},{} mm is not on the sheet", fmt_mm(spec.at.x), fmt_mm(spec.at.y)));
    }
    let view = ViewRef { uuid: fresh_uuid(board), at: spec.at, region: spec.region, layers: spec.layers, appearance: String::new(), scale: spec.scale };
    let min = sheet.origin + view.at;
    let (w, h) = view_size(view.region, view.scale, extents);
    let ops = vec![
        Op::Add(Item::Graphic(frame_graphic(&view.uuid, Rect { min, max: min + Point::new(w, h) }))),
        Op::Add(Item::Generated(view_record(&view))),
    ];
    Ok((ops, sheet.name))
}

/// Refuses a canvas holding what the file of `drawing`, read from it, cannot, rather than losing
/// it. The canvas is compared with the one that file holds, laid out with each sheet where it
/// stands now (removing or moving a sheet leaves the others in place). [`compare`] finds the
/// objects and most board-wide data; what it leaves out is listed here by hand, so new board-wide
/// data that it does not cover has to be added to that list. Editor settings (grids, origins,
/// default sizes and styles, refill and teardrop switches) are not content.
fn check_holds(board: &Board, drawing: &Drawing) -> Result<(), DocError> {
    let infos = sheets(board);
    let origins: Vec<Point> = infos.iter().map(|s| s.origin).collect();
    let rebuilt = lay_out(drawing, None, &origins)?;
    // A table's source is stored beside it: on the canvas it has none.
    let mut canvas = board.clone();
    canvas.tables = board.tables.iter().cloned().map(|t| Table { source: TableSource::None, ..t }).collect();

    // What is derived from the sheets may differ: their frames, names and records.
    let mut frames: HashSet<&str> = infos.iter().map(|s| s.uuid.as_str()).collect();
    frames.extend(views(board).filter_map(|(g, _)| g.members.first().map(String::as_str)));
    let names: HashSet<String> = infos.iter().map(|s| name_uuid(&s.uuid)).collect();
    let records: HashSet<&str> = board.generated.iter().filter(|g| [DRAWING, SHEET, VIEW].contains(&g.kind.as_str())).map(|g| g.uuid.as_str()).collect();

    let mut added: BTreeMap<&str, usize> = BTreeMap::new();
    let mut changed: BTreeSet<String> = BTreeSet::new();
    for entry in compare(&rebuilt, &canvas).entries {
        // Nets and components only repeat what their items say; what the canvas lacks is not lost.
        if matches!(entry.section, Section::Net | Section::Component) || entry.change == Change::Removed {
            continue;
        }
        let derived = entry.uuid_b.as_deref().is_some_and(|id| match entry.kind {
            "graphic" => frames.contains(id),
            "text" => names.contains(id),
            "generated" => records.contains(id),
            _ => false,
        });
        if derived {
            continue;
        }
        match entry.change {
            Change::Added => *added.entry(entry.kind).or_default() += 1,
            _ => _ = changed.insert(entry.kind.replace('_', " ")),
        }
    }

    // What the comparison leaves out.
    let lines = board.guides.lines.len();
    if lines > 0 {
        added.insert("guide line", lines);
    }
    if board.texts.iter().any(|t| infos.iter().any(|s| t.uuid == name_uuid(&s.uuid) && t.text != s.name)) {
        changed.insert("sheet name text (use drawing.rename_sheet)".to_owned());
    }
    for (differs, what) in [
        (board.mechanical_owner != rebuilt.mechanical_owner, "mechanical owner"),
        (board.layer_pairs != rebuilt.layer_pairs, "layer pairs"),
        (board.route_layer_pairs != rebuilt.route_layer_pairs, "routing layer pairs"),
        (board.via_structures != rebuilt.via_structures, "via structures"),
        (board.rules.net_to_class() != rebuilt.rules.net_to_class(), "net class assignments"),
        (board.sim_setup != rebuilt.sim_setup, "simulation setup"),
        (board.schematic_rule_origins != rebuilt.schematic_rule_origins, "schematic rule origins"),
        (board.project_revision != rebuilt.project_revision, "project revision"),
        (board.swap_log != rebuilt.swap_log, "swap log"),
    ] {
        if differs {
            changed.insert(what.to_owned());
        }
    }

    let mut held: Vec<String> = added.iter().map(|(kind, n)| format!("{n} {}(s)", kind.replace('_', " "))).collect();
    held.extend(changed.iter().map(|what| format!("changes to {what}")));
    if held.is_empty() { Ok(()) } else { fail(format!("a drawing cannot hold {}: remove or undo them", held.join(", "))) }
}

/// The drawing a canvas holds.
pub fn from_board(board: &Board) -> Result<Drawing, DocError> {
    let Some(top) = board.generated.iter().find(|g| g.kind == DRAWING) else {
        return fail("no drawing is open");
    };
    let extras = |g: &Generated| param(g, "extra").filter_map(|e| e.arg(0).cloned()).collect::<Vec<_>>();
    let infos = sheets(board);
    let mut out: Vec<DrawingSheet> = Vec::with_capacity(infos.len());
    for info in &infos {
        out.push(DrawingSheet {
            uuid: info.uuid.clone(),
            name: info.name.clone(),
            paper: info.paper.clone(),
            extra: extras(sheet_of(board, &info.uuid)?),
            ..Default::default()
        });
    }
    let index = |p: Point| holding(&infos, p).ok_or_else(|| DocError("the drawing has no sheet to hold its annotations: add one".to_owned()));

    for (g, at) in views(board) {
        let i = index(at)?;
        let mut view = file::parse_view(g.params.first().ok_or_else(|| DocError("a view has no settings".to_owned()))?)?;
        view.uuid = g.members[0].clone();
        view.at = at - infos[i].origin;
        if board.locks.contains(&view.uuid) {
            out[i].locked.insert(view.uuid.clone());
        }
        out[i].views.push(view);
    }

    let names: HashSet<String> = infos.iter().map(|s| name_uuid(&s.uuid)).collect();
    let annotations = board
        .texts
        .iter()
        .filter(|t| !names.contains(&t.uuid))
        .cloned()
        .map(Annotation::Text)
        .chain(board.dimensions.iter().cloned().map(Annotation::Dimension))
        .chain(board.leaders.iter().cloned().map(Annotation::Leader))
        .chain(board.barcodes.iter().cloned().map(Annotation::Barcode))
        .chain(board.guides.points.iter().cloned().map(Annotation::RefPoint));
    for mut a in annotations {
        let i = index(stands_at(&a))?;
        shift(&mut a, Point::new(-infos[i].origin.x, -infos[i].origin.y));
        if let Some(id) = a.uuid().filter(|id| board.locks.contains(*id)) {
            out[i].locked.insert(id.to_owned());
        }
        out[i].annotations.push(a);
    }

    for table in board.tables.iter() {
        let i = index(table.at)?;
        let mut t = table.clone();
        t.at = t.at - infos[i].origin;
        // A table keeps its source on whichever sheet it was moved to.
        let source = board
            .generated
            .iter()
            .filter(|g| g.kind == SHEET)
            .flat_map(|g| param(g, "table_source"))
            .find(|p| p.arg(0).and_then(Sexpr::as_str) == Some(t.uuid.as_str()))
            .and_then(|p| p.arg(1).and_then(Sexpr::as_str))
            .and_then(TableSource::from_name);
        if let Some(source) = source {
            t.source = source;
        }
        if board.locks.contains(&t.uuid) {
            out[i].locked.insert(t.uuid.clone());
        }
        out[i].tables.push(t);
    }

    let drawing = Drawing {
        board_revision: param(top, "board_revision").next().and_then(|p| p.arg(0)).and_then(Sexpr::as_str).map(str::to_owned),
        sheets: out.into_iter().map(Arc::new).collect(),
        extra: extras(top),
    };
    check_holds(board, &drawing)?;
    Ok(drawing)
}

/// The board a drawing's views show: the one beside it with its name, or the only one there.
pub fn source_board(drawing: &Path) -> Option<PathBuf> {
    let named = drawing.with_extension("kicad_pcb");
    if named.is_file() {
        return Some(named);
    }
    let dir = drawing.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut boards = std::fs::read_dir(dir).ok()?.filter_map(Result::ok).map(|e| e.path()).filter(|p| {
        p.extension().is_some_and(|x| x == "kicad_pcb") && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(['.', '~', '_']))
    });
    let only = boards.next()?;
    boards.next().is_none().then_some(only)
}

/// The size of the board a drawing's views show, when there is one.
pub fn source_extents(drawing: &Path) -> Option<Rect> {
    let (board, _) = ticad_model::load(&source_board(drawing)?).ok()?;
    Some(board.bbox()).filter(|r| !r.is_empty())
}

fn read(path: &Path) -> Result<Drawing, DocError> {
    let text = std::fs::read_to_string(path).map_err(|e| DocError(format!("{}: {e}", path.display())))?;
    file::parse(&text).map_err(|e| DocError(format!("{}: {e}", path.display())))
}

/// The canvas of the drawing file at `path`.
pub fn load(path: &Path) -> Result<Board, DocError> {
    let drawing = read(path)?;
    let measure = drawing.sheets.iter().any(|s| s.views.iter().any(|v| v.region.is_none()));
    to_board(&drawing, measure.then(|| source_extents(path)).flatten())
}

/// Writes the drawing on the canvas to `path`. A file that holds the same bytes is left alone.
pub fn save(board: &Board, path: &Path) -> Result<(), DocError> {
    if !is_drawing_path(path) {
        return fail(format!("a drawing is saved as a .{} file, not {}", file::EXTENSION, path.display()));
    }
    let mut drawing = from_board(board)?;
    drawing.drop_caches();
    drawing.check()?;
    let text = file::to_text(&drawing);
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    write_atomic(path, &text).map_err(|e| DocError(e.to_string()))
}

/// Creates a drawing file, refusing to replace one: empty, or a copy of the user's template.
pub fn create(path: &Path, template: Option<&Path>) -> Result<(), DocError> {
    if !is_drawing_path(path) {
        return fail(format!("`{}` is not a .{} file", path.display(), file::EXTENSION));
    }
    if path.symlink_metadata().is_ok() {
        return fail(format!("{} already exists", path.display()));
    }
    let drawing = match template {
        Some(t) => read(t)?,
        None => Drawing::default(),
    };
    write_atomic(path, &file::to_text(&drawing)).map_err(|e| DocError(e.to_string()))
}

/// Reads a scale written `paper:board`, for example `2:1`.
pub fn parse_scale(text: &str) -> Result<Scale, DocError> {
    let ratio = text.split_once(':').and_then(|(p, b)| Some((p.trim().parse::<u32>().ok()?, b.trim().parse::<u32>().ok()?)));
    match ratio {
        Some((paper, board)) if paper > 0 && board > 0 => Ok(Scale { paper, board }),
        _ => fail(format!("`{text}` is not a scale: write paper:board, for example 2:1")),
    }
}

/// Reads a region written `x0,y0,x1,y1` in millimetres of the board.
pub fn parse_region(text: &str) -> Result<Rect, DocError> {
    let v: Vec<Option<Nm>> = text.split(',').map(|x| parse_mm(x.trim()).filter(|v| v.abs() <= 10_000_000_000_000)).collect();
    match v[..] {
        [Some(x0), Some(y0), Some(x1), Some(y1)] if x0 != x1 && y0 != y1 => Ok(Rect::from_points(Point::new(x0, y0), Point::new(x1, y1))),
        _ => fail(format!("`{text}` is not a region: write x0,y0,x1,y1 in millimetres")),
    }
}

/// Reads a comma-separated list of layer names.
pub fn parse_layers(text: &str) -> Result<BTreeSet<LayerId>, DocError> {
    text.split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| LayerId::from_name(n).ok_or_else(|| DocError(format!("no layer `{n}`"))))
        .collect()
}
