//! The ASCII extract form of a board: the bang-delimited views `extracta` writes.
//!
//! `A!` names the columns of a view, `J!` describes the job (its eighth field is the unit) and
//! every `S!` line is a row. A view is told apart by its columns, so views may come in any order
//! and views that are not needed are passed over. Rows of one drawn record share the first
//! number of `RECORD_TAG`; the third number, when not 0, numbers the voids of a shape.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::reader::AllegroError;
use super::records::*;
use crate::lib_pads::decode_text;

const MAX_COLUMNS: usize = 256;
/// Comparisons allowed when placing the rows of symbols that have no reference designator.
const MAX_NEAREST_STEPS: usize = 10_000_000;

#[derive(Clone, Copy, PartialEq)]
enum View {
    Board,
    Layers,
    NetList,
    NetProperties,
    Padstacks,
    Geometry,
    SymbolGeometry,
    Placement,
    Other,
}

fn view_of(cols: &HashMap<String, usize>) -> View {
    let has = |c: &str| cols.contains_key(c);
    if has("GRAPHIC_DATA_NAME") && has("CLASS") {
        if has("SYM_NAME") {
            View::SymbolGeometry
        } else {
            View::Geometry
        }
    } else if has("SYM_NAME") && has("SYM_X") {
        View::Placement
    } else if has("PAD_NAME") && has("LAYER") {
        View::Padstacks
    } else if has("LAYER_SUBCLASS") {
        View::Layers
    } else if has("NET_NAME") && has("REFDES") && has("PIN_NUMBER") {
        View::NetList
    } else if has("NET_NAME") && !has("REFDES") {
        View::NetProperties
    } else if has("BOARD_UNITS") {
        View::Board
    } else {
        View::Other
    }
}

struct Row<'a> {
    cols: &'a HashMap<String, usize>,
    vals: Vec<&'a str>,
    line: usize,
}

impl<'a> Row<'a> {
    fn get(&self, col: &str) -> &'a str {
        self.cols.get(col).and_then(|&i| self.vals.get(i)).copied().unwrap_or("")
    }

    fn data(&self, i: usize) -> &'a str {
        self.get(&format!("GRAPHIC_DATA_{i}"))
    }

    fn error(&self, what: String) -> AllegroError {
        AllegroError::Extract { line: self.line, what }
    }

    fn num(&self, value: &str) -> Result<f64, AllegroError> {
        value
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| self.error(format!("\"{value}\" is not a number")))
    }
}

fn unit(name: &str) -> Option<f64> {
    Some(match name.trim().to_ascii_uppercase().as_str() {
        "MILS" | "MIL" => 0.0254,
        "INCH" | "INCHES" => 25.4,
        "MM" | "MILLIMETER" | "MILLIMETERS" => 1.0,
        "MICRONS" | "MICRON" | "UM" => 0.001,
        "CENTIMETERS" | "CENTIMETER" | "CM" => 10.0,
        _ => return None,
    })
}

/// `"59.94 mil"`, or a bare number in the board's unit.
fn length(value: &str, default: f64) -> Option<f64> {
    let mut parts = value.split_whitespace();
    let v: f64 = parts.next()?.parse().ok().filter(|v: &f64| v.is_finite())?;
    Some(v * parts.next().map_or(Some(default), unit)?)
}

#[derive(Default)]
struct Interner(HashSet<Name>);

impl Interner {
    fn get(&mut self, s: &str) -> Name {
        if let Some(n) = self.0.get(s) {
            return n.clone();
        }
        let n: Name = s.into();
        self.0.insert(n.clone());
        n
    }
}

/// A drawn record being collected from its rows.
struct Record {
    layer: Layer,
    net: Option<usize>,
    kind: Kind,
    /// Segments of the outline (0) and of each void.
    parts: BTreeMap<u32, Vec<Segment>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Cline,
    Shape,
    Graphic,
}

#[derive(Default)]
struct Drawing {
    records: Vec<Record>,
    by_tag: HashMap<(Option<usize>, String), usize>,
    texts: Vec<(Option<usize>, Text)>,
    owners: Vec<Option<usize>>,
}

struct Builder {
    out: AllegroBoard,
    mm: f64,
    names: Interner,
    net_of: HashMap<Name, usize>,
    pad_of: HashMap<Name, usize>,
    set_seen: HashSet<Name>,
    via_seen: HashSet<(u64, u64, Option<usize>)>,
    sym_of: HashMap<Name, usize>,
    /// Instances without a reference designator, by symbol name.
    unnamed: HashMap<Name, Vec<usize>>,
    nearest_steps: usize,
    pin_of: HashMap<(usize, Name, u64, u64), usize>,
    listed_nets: HashMap<(Name, Name), usize>,
    board: Drawing,
    symbols: Drawing,
}

impl Builder {
    fn net(&mut self, name: &str) -> Option<usize> {
        if name.is_empty() {
            return None;
        }
        if let Some(&i) = self.net_of.get(name) {
            return Some(i);
        }
        let name = self.names.get(name);
        self.net_of.insert(name.clone(), self.out.nets.len());
        self.out.nets.push(Net { name, physical_set: None, spacing_set: None, min_line_width: None });
        Some(self.out.nets.len() - 1)
    }

    fn padstack(&mut self, name: &str) -> Option<usize> {
        if name.is_empty() {
            return None;
        }
        if let Some(&i) = self.pad_of.get(name) {
            return Some(i);
        }
        let name = self.names.get(name);
        self.pad_of.insert(name.clone(), self.out.padstacks.len());
        self.out.padstacks.push(Padstack {
            name,
            drill: 0.0,
            slot: (0.0, 0.0),
            plated: None,
            layers: Vec::new(),
        });
        Some(self.out.padstacks.len() - 1)
    }

    fn point(&self, row: &Row, x: &str, y: &str) -> Result<Point, AllegroError> {
        Ok(Point { x: row.num(x)? * self.mm, y: row.num(y)? * self.mm })
    }

    fn len(&self, row: &Row, value: &str) -> Result<f64, AllegroError> {
        if value.is_empty() {
            return Ok(0.0);
        }
        Ok(row.num(value)? * self.mm)
    }

    fn placement(&mut self, row: &Row) -> Result<(), AllegroError> {
        // Dimensions are listed as symbols too; their lines are in the geometry view.
        if row.get("SYM_TYPE") == "DRAFTING" {
            return Ok(());
        }
        let at = self.point(row, row.get("SYM_X"), row.get("SYM_Y"))?;
        let name = self.names.get(row.get("SYM_NAME"));
        let refdes = self.names.get(row.get("REFDES"));
        let rotation = match row.get("SYM_ROTATE") {
            "" => 0.0,
            v => row.num(v)?,
        };
        let index = self.out.symbols.len();
        if refdes.is_empty() {
            self.unnamed.entry(name.clone()).or_default().push(index);
        } else {
            self.sym_of.insert(refdes.clone(), index);
        }
        self.out.symbols.push(Symbol {
            name,
            refdes,
            at,
            rotation,
            mirrored: row.get("SYM_MIRROR") == "YES",
            pins_on_board: true,
            pins: Vec::new(),
            graphics: Vec::new(),
            shapes: Vec::new(),
            texts: Vec::new(),
        });
        Ok(())
    }

    /// The symbol a row of the symbol view belongs to. A row without a reference designator
    /// goes to the instance of its symbol nearest to `near`, or, once [`MAX_NEAREST_STEPS`]
    /// comparisons are used up, to the first instance, without a report (see [`AllegroBoard`]).
    fn owner(&mut self, row: &Row, near: Point) -> Option<usize> {
        let refdes = row.get("REFDES");
        if !refdes.is_empty() {
            return self.sym_of.get(refdes).copied();
        }
        let list = self.unnamed.get(row.get("SYM_NAME"))?;
        self.nearest_steps = self.nearest_steps.saturating_sub(list.len());
        if self.nearest_steps == 0 {
            return list.first().copied();
        }
        let d = |i: usize| {
            let at = self.out.symbols[i].at;
            (at.x - near.x).hypot(at.y - near.y)
        };
        list.iter().copied().min_by(|&a, &b| d(a).total_cmp(&d(b)))
    }

    fn pin(&mut self, row: &Row) -> Result<(), AllegroError> {
        let at = self.point(row, row.get("PIN_X"), row.get("PIN_Y"))?;
        let Some(symbol) = self.owner(row, at) else { return Ok(()) };
        let number = self.names.get(row.get("PIN_NUMBER"));
        // A pin has one row per layer of its padstack.
        let key = (symbol, number.clone(), at.x.to_bits(), at.y.to_bits());
        if self.pin_of.contains_key(&key) {
            return Ok(());
        }
        let padstack = self.padstack(row.get("PAD_STACK_NAME"));
        let net = self.net(row.get("NET_NAME"));
        self.pin_of.insert(key, self.out.symbols[symbol].pins.len());
        self.out.symbols[symbol].pins.push(Pin { number, padstack, net, at, rotation: 0.0 });
        Ok(())
    }

    /// Add one drawn row to the board's drawing, or to a symbol's.
    fn draw(&mut self, row: &Row, owner: Option<usize>, of_symbol: bool) -> Result<(), AllegroError> {
        let layer = Layer {
            class: self.names.get(row.get("CLASS")),
            subclass: self.names.get(row.get("SUBCLASS")),
        };
        let net = self.net(row.get("NET_NAME"));
        let shape_name = row.get("GRAPHIC_DATA_NAME");
        if shape_name == "TEXT" {
            let text = Text {
                layer,
                value: self.names.get(row.data(7)),
                at: self.point(row, row.data(1), row.data(2))?,
                rotation: if row.data(3).is_empty() { 0.0 } else { row.num(row.data(3))? },
                mirrored: row.data(4) == "YES",
                size: None,
            };
            let drawing = if of_symbol { &mut self.symbols } else { &mut self.board };
            drawing.texts.push((owner, text));
            return Ok(());
        }
        let connect = row.data(10);
        let (segments, kind) = match shape_name {
            "LINE" | "ARC" => {
                let start = self.point(row, row.data(1), row.data(2))?;
                let end = self.point(row, row.data(3), row.data(4))?;
                let segment = if shape_name == "LINE" {
                    Segment::Line { start, end, width: self.len(row, row.data(5))? }
                } else {
                    Segment::Arc {
                        start,
                        end,
                        center: self.point(row, row.data(5), row.data(6))?,
                        radius: self.len(row, row.data(7))?,
                        width: self.len(row, row.data(8))?,
                        clockwise: row.data(9) == "CLOCKWISE",
                    }
                };
                let kind = match connect {
                    "CONNECT" if row.get("CLASS") == "ETCH" => Kind::Cline,
                    "SHAPE" | "VOID" | "POLYGON" => Kind::Shape,
                    _ => Kind::Graphic,
                };
                (vec![segment], kind)
            }
            "RECTANGLE" => {
                let a = self.point(row, row.data(1), row.data(2))?;
                let b = self.point(row, row.data(3), row.data(4))?;
                let p = [a, Point { x: b.x, y: a.y }, b, Point { x: a.x, y: b.y }];
                let sides = (0..4)
                    .map(|i| Segment::Line { start: p[i], end: p[(i + 1) % 4], width: 0.0 })
                    .collect();
                (sides, Kind::Shape)
            }
            "CIRCLE" => {
                // Centre, then width and height.
                let center = self.point(row, row.data(1), row.data(2))?;
                let radius = self.len(row, row.data(3))? / 2.0;
                let start = Point { x: center.x + radius, y: center.y };
                let circle =
                    Segment::Arc { start, end: start, center, radius, clockwise: false, width: 0.0 };
                (vec![circle], Kind::Shape)
            }
            _ => return Ok(()),
        };
        let mut tag = row.get("RECORD_TAG").split_whitespace();
        let record = tag.next().unwrap_or("").to_owned();
        let part = tag.nth(1).and_then(|t| t.parse().ok()).unwrap_or(0);
        let drawing = if of_symbol { &mut self.symbols } else { &mut self.board };
        let next = drawing.records.len();
        let index = *drawing.by_tag.entry((owner, record)).or_insert(next);
        if index == next {
            drawing.owners.push(owner);
            drawing.records.push(Record { layer, net, kind, parts: BTreeMap::new() });
        }
        drawing.records[index].parts.entry(part).or_default().extend(segments);
        Ok(())
    }

    fn geometry(&mut self, row: &Row) -> Result<(), AllegroError> {
        if !row.get("VIA_X").is_empty() {
            // A via has one row per layer.
            let at = self.point(row, row.get("VIA_X"), row.get("VIA_Y"))?;
            let net = self.net(row.get("NET_NAME"));
            if self.via_seen.insert((at.x.to_bits(), at.y.to_bits(), net)) {
                let padstack = self.padstack(row.get("PAD_STACK_NAME"));
                self.out.vias.push(Via { net, padstack, at });
            }
            return Ok(());
        }
        // Pin pads come with their symbols.
        if !row.get("PIN_X").is_empty() {
            return Ok(());
        }
        self.draw(row, None, false)
    }

    fn symbol_geometry(&mut self, row: &Row) -> Result<(), AllegroError> {
        if row.get("SYM_TYPE") == "DRAFTING" {
            return Ok(());
        }
        if row.get("CLASS") == "PIN" {
            return self.pin(row);
        }
        let (x, y) = (row.data(1), row.data(2));
        let near = self.point(row, x, y)?;
        match self.owner(row, near) {
            Some(owner) => self.draw(row, Some(owner), true),
            None => Ok(()),
        }
    }

    fn pad_shape(&mut self, row: &Row, prefix: &str) -> Result<Option<PadShape>, AllegroError> {
        let col = |c: &str| row.get(&format!("{prefix}{c}"));
        let shape_col = match prefix {
            "PAD" => "PADSHAPE1",
            "TREL" => "TRELSHAPE1",
            _ => "APADSHAPE1",
        };
        let kind = row.get(shape_col);
        if kind.is_empty() {
            return Ok(None);
        }
        Ok(Some(PadShape {
            kind: self.names.get(kind),
            width: self.len(row, col("WIDTH"))?,
            height: self.len(row, col("HGHT"))?,
            offset: Point { x: self.len(row, col("XOFF"))?, y: self.len(row, col("YOFF"))? },
            corner: 0.0,
            outline: Vec::new(),
        }))
    }

    fn padstack_row(&mut self, row: &Row) -> Result<(), AllegroError> {
        let Some(index) = self.padstack(row.get("PAD_NAME")) else { return Ok(()) };
        // The drill row keeps the hole size where the others keep the pad shape, and `P` or
        // `N` (plated or not) where they keep the shape name.
        if row.get("LAYER") == "~DRILL" {
            let drill = self.len(row, row.get("PADSHAPE1"))?;
            let padstack = &mut self.out.padstacks[index];
            padstack.drill = drill;
            padstack.plated = match row.get("PADSHAPENAME") {
                "P" => Some(true),
                "N" => Some(false),
                _ => None,
            };
            return Ok(());
        }
        let layer = PadstackLayer {
            layer: self.names.get(row.get("LAYER")),
            pad: self.pad_shape(row, "PAD")?,
            antipad: self.pad_shape(row, "APAD")?,
            thermal: self.pad_shape(row, "TREL")?,
        };
        if layer.pad.is_some() || layer.antipad.is_some() || layer.thermal.is_some() {
            self.out.padstacks[index].layers.push(layer);
        }
        Ok(())
    }

    fn set(&mut self, name: &str) -> Option<Name> {
        if name.is_empty() {
            return None;
        }
        let name = self.names.get(name);
        if self.set_seen.insert(name.clone()) {
            self.out.constraint_sets.push(ConstraintSet { name: name.clone(), layers: Vec::new() });
        }
        Some(name)
    }

    fn row(&mut self, view: View, row: &Row) -> Result<(), AllegroError> {
        match view {
            View::Layers => {
                let conductor = row.get("LAYER_CONDUCTOR") == "YES";
                let name = self.names.get(row.get("LAYER_SUBCLASS"));
                let material = Some(row.get("LAYER_MATERIAL")).filter(|m| !m.is_empty());
                let thickness = length(row.get("LAYER_THICKNESS"), self.mm);
                let material = material.map(|m| self.names.get(m));
                self.out.stack.push(StackLayer { name, conductor, thickness, material });
            }
            View::NetList => {
                let net = self.net(row.get("NET_NAME"));
                let key = (self.names.get(row.get("REFDES")), self.names.get(row.get("PIN_NUMBER")));
                if let Some(net) = net {
                    self.listed_nets.insert(key, net);
                }
            }
            View::NetProperties => {
                let Some(net) = self.net(row.get("NET_NAME")) else { return Ok(()) };
                let physical = self.set(row.get("NET_PHYSICAL_TYPE"));
                let spacing = self.set(row.get("NET_SPACING_TYPE"));
                let width = length(row.get("NET_MIN_LINE_WIDTH"), self.mm);
                let net = &mut self.out.nets[net];
                net.physical_set = physical;
                net.spacing_set = spacing;
                net.min_line_width = width;
            }
            View::Padstacks => self.padstack_row(row)?,
            View::Geometry => self.geometry(row)?,
            View::SymbolGeometry => self.symbol_geometry(row)?,
            View::Placement => self.placement(row)?,
            View::Board | View::Other => {}
        }
        Ok(())
    }

    fn finish(mut self) -> AllegroBoard {
        for symbol in &mut self.out.symbols {
            if symbol.refdes.is_empty() {
                continue;
            }
            for pin in &mut symbol.pins {
                if pin.net.is_none() {
                    pin.net = self.listed_nets.get(&(symbol.refdes.clone(), pin.number.clone())).copied();
                }
            }
        }
        for (record, owner) in self.board.records.into_iter().zip(self.board.owners) {
            debug_assert!(owner.is_none());
            let Record { layer, net, kind, mut parts } = record;
            let outline = parts.remove(&0).unwrap_or_default();
            match kind {
                Kind::Cline => self.out.clines.push(Cline { net, layer, segments: outline }),
                Kind::Shape => {
                    let voids = parts.into_values().collect();
                    self.out.shapes.push(Shape { layer, net, outline, voids });
                }
                Kind::Graphic => self.out.graphics.push(Graphic { layer, segments: outline }),
            }
        }
        self.out.texts = self.board.texts.into_iter().map(|(_, t)| t).collect();
        for (record, owner) in self.symbols.records.into_iter().zip(self.symbols.owners) {
            let Some(symbol) = owner.and_then(|i| self.out.symbols.get_mut(i)) else { continue };
            let Record { layer, net, kind, mut parts } = record;
            let outline = parts.remove(&0).unwrap_or_default();
            if kind == Kind::Shape {
                let voids = parts.into_values().collect();
                symbol.shapes.push(Shape { layer, net, outline, voids });
            } else {
                symbol.graphics.push(Graphic { layer, segments: outline });
            }
        }
        for (owner, text) in self.symbols.texts {
            if let Some(symbol) = owner.and_then(|i| self.out.symbols.get_mut(i)) {
                symbol.texts.push(text);
            }
        }
        let mut definitions = HashSet::new();
        self.out.symbol_definitions = self
            .out
            .symbols
            .iter()
            .filter(|s| definitions.insert(s.name.clone()))
            .map(|s| SymbolDefinition { name: s.name.clone(), texts: Vec::new() })
            .collect();
        self.out
    }
}

/// A line of the file: its number, record letter and fields, or `None` for a line that stops
/// short of the `!` every record ends with.
fn records(src: &str) -> impl Iterator<Item = (usize, &str, Option<Vec<&str>>)> {
    src.lines().enumerate().filter_map(|(i, l)| {
        let l = l.trim_start_matches('\u{feff}').trim_matches(|c: char| c.is_whitespace() || c == '\x1a');
        if l.is_empty() {
            return None;
        }
        let (letter, body) = l.split_once('!').unwrap_or((l, ""));
        let fields = body.strip_suffix('!').map(|b| b.split('!').map(str::trim).collect());
        Some((i + 1, letter, fields))
    })
}

pub(super) fn read(data: &[u8]) -> Result<AllegroBoard, AllegroError> {
    let src = decode_text(data);
    let mut b = Builder {
        out: AllegroBoard::empty(SourceFormat::AsciiExtract),
        mm: 0.0254,
        names: Interner::default(),
        net_of: HashMap::new(),
        pad_of: HashMap::new(),
        set_seen: HashSet::new(),
        via_seen: HashSet::new(),
        sym_of: HashMap::new(),
        unnamed: HashMap::new(),
        nearest_steps: MAX_NEAREST_STEPS,
        pin_of: HashMap::new(),
        listed_nets: HashMap::new(),
        board: Drawing::default(),
        symbols: Drawing::default(),
    };

    // Set when any view holds something of a board.
    let mut known = false;

    // Symbol rows need their instances, so the placement view is read first, and before that
    // the job line for the unit.
    for placement_pass in [true, false] {
        let mut view: Option<(View, HashMap<String, usize>)> = None;
        for (line, letter, vals) in records(&src) {
            let error = |what: &str| AllegroError::Extract { line, what: what.to_owned() };
            let Some(mut vals) = vals else {
                return Err(error("line does not end with '!' (truncated file?)"));
            };
            match letter {
                "A" => {
                    if vals.len() > MAX_COLUMNS {
                        return Err(error("too many columns in a view"));
                    }
                    let cols: HashMap<String, usize> =
                        vals.iter().enumerate().map(|(i, c)| (c.to_ascii_uppercase(), i)).collect();
                    let kind = view_of(&cols);
                    known |= !matches!(kind, View::Board | View::Other);
                    view = Some((kind, cols));
                }
                "J" => {
                    if let Some(name) = vals.get(7).filter(|n| !n.is_empty()) {
                        b.mm = unit(name).ok_or_else(|| error("unknown unit"))?;
                    }
                }
                "S" => {
                    let Some((kind, cols)) = view.as_ref() else {
                        return Err(error("data row before any column header"));
                    };
                    while vals.len() > cols.len() && vals.last().is_some_and(|v| v.is_empty()) {
                        vals.pop();
                    }
                    // Some rows stop before the last column; the columns they lack are empty.
                    if vals.len() > cols.len() {
                        return Err(error("row has more fields than its column header"));
                    }
                    let row = Row { cols, vals, line };
                    if *kind == View::Board
                        && let Some(mm) = unit(row.get("BOARD_UNITS"))
                    {
                        b.mm = mm;
                    }
                    if (*kind == View::Placement) == placement_pass {
                        b.row(*kind, &row)?;
                    }
                }
                _ => return Err(error("not an extract record (expected A!, J! or S!)")),
            }
        }
    }
    if !known {
        let what = "no view of a board: export the board, layer, net, padstack, geometry and \
                    symbol views";
        return Err(AllegroError::Extract { line: 1, what: what.to_owned() });
    }
    Ok(b.finish())
}
