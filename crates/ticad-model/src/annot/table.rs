//! Table annotation: a grid of text cells with column widths, row heights, borders, merged
//! cells and a layer. [`Table::layout`] gives the table's lines and the laid-out text of each
//! cell (through the same [`TextItem::layout`] as every other text); the board file node is
//! KiCad's `table`.

use super::text::{HAlign, TextItem, TextLayout, TextStyle, VAlign};
use super::vars::resolved_text;
use crate::board::Board;
use crate::item::ItemKind;
use crate::layer::LayerId;
use crate::reflect::{Property, Reflect, Unit, Value, ValueError, ValueType};
use crate::units::{fmt_mm, Nm, Point, NM_PER_MM};
use ticad_sexpr::Sexpr;

/// What a table is filled from. `None` is an ordinary, hand-written table. The layer stack and
/// the board characteristics are generated from the board (see `table_gen`); drills have their
/// own task and are stored only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableSource {
    #[default]
    None,
    LayerStack,
    BoardCharacteristics,
    Drills,
}

impl TableSource {
    /// Whether the cells are filled from the board by `table_gen`, so a hand edit would be lost.
    pub fn is_generated(self) -> bool {
        matches!(self, TableSource::LayerStack | TableSource::BoardCharacteristics)
    }
    pub fn name(self) -> &'static str {
        match self {
            TableSource::None => "none",
            TableSource::LayerStack => "layer_stack",
            TableSource::BoardCharacteristics => "board_characteristics",
            TableSource::Drills => "drills",
        }
    }
    pub fn from_name(s: &str) -> Option<TableSource> {
        Some(match s {
            "none" => TableSource::None,
            "layer_stack" => TableSource::LayerStack,
            "board_characteristics" => TableSource::BoardCharacteristics,
            "drills" => TableSource::Drills,
            _ => return None,
        })
    }
}

/// One cell. `span` is the number of (columns, rows) the cell covers: (1, 1) for a plain cell,
/// more for the top-left cell of a merge, and (0, 0) for a cell covered by a merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    pub span: (u32, u32),
}

impl Cell {
    pub fn new(text: impl Into<String>) -> Cell {
        Cell { text: text.into(), span: (1, 1) }
    }
    /// A cell covered by a merge made from another cell.
    pub fn covered() -> Cell {
        Cell { text: String::new(), span: (0, 0) }
    }
}

impl Default for Cell {
    fn default() -> Self {
        Cell::new("")
    }
}

/// Whether a table may sit on `l`: a mechanical or documentation layer, that is any layer that is
/// neither copper nor a technical layer (mask, silkscreen, adhesive, paste). The setter of the
/// `Layer` property enforces this. [`Table::from_node`] keeps the layer a file names, so a loaded
/// table is never dropped for its layer.
pub fn is_table_layer(l: LayerId) -> bool {
    !l.is_copper() && !matches!(l, LayerId::F_MASK | LayerId::B_MASK | LayerId::F_SILKS | LayerId::B_SILKS | LayerId::F_ADHES | LayerId::B_ADHES | LayerId::F_PASTE | LayerId::B_PASTE)
}

/// Table annotation. `at` is the top-left corner; the cells are stored row by row, so the cell
/// at (row, col) is `cells[row * columns() + col]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub uuid: String,
    pub at: Point,
    /// A mechanical or documentation layer (see [`is_table_layer`]).
    pub layer: LayerId,
    pub column_widths: Vec<Nm>,
    pub row_heights: Vec<Nm>,
    pub cells: Vec<Cell>,
    /// Outer edges of the table.
    pub outer_border: bool,
    /// A rule under the first row.
    pub header_line: bool,
    /// Rules between rows and between columns.
    pub row_separators: bool,
    pub column_separators: bool,
    /// Stroke width of every rule.
    pub line_width: Nm,
    /// (height, width) of the cell text, as KiCad writes it.
    pub text_size: (Nm, Nm),
    pub text_thickness: Nm,
    pub source: TableSource,
}

impl Default for Table {
    fn default() -> Self {
        Table {
            uuid: String::new(),
            at: Point::ZERO,
            layer: LayerId::CMTS_USER,
            column_widths: Vec::new(),
            row_heights: Vec::new(),
            cells: Vec::new(),
            outer_border: true,
            header_line: false,
            row_separators: true,
            column_separators: true,
            line_width: 150_000,
            text_size: (1_000_000, 1_000_000),
            text_thickness: 150_000,
            source: TableSource::None,
        }
    }
}

/// Lines and cell text of a table in board coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct TableLayout {
    /// Straight rules, each as its two end points, all of `line_width`.
    pub lines: Vec<(Point, Point)>,
    pub line_width: Nm,
    /// One entry per non-empty cell, in row-major order of the cells.
    pub texts: Vec<TextLayout>,
}

/// Boundaries of a run of cells starting at `start`: `n + 1` positions for `n` sizes.
fn edges(start: Nm, sizes: &[Nm]) -> Vec<Nm> {
    let mut v = Vec::with_capacity(sizes.len() + 1);
    v.push(start);
    for s in sizes {
        let last = *v.last().unwrap();
        v.push(last + s);
    }
    v
}

/// The index ranges `[start, end)` of consecutive true flags.
fn runs(flags: &[bool]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < flags.len() {
        if flags[i] {
            let s = i;
            while i < flags.len() && flags[i] {
                i += 1;
            }
            out.push((s, i));
        } else {
            i += 1;
        }
    }
    out
}

impl Table {
    pub fn columns(&self) -> usize {
        self.column_widths.len()
    }

    pub fn rows(&self) -> usize {
        self.row_heights.len()
    }

    pub fn cell(&self, row: usize, col: usize) -> Option<&Cell> {
        if row < self.rows() && col < self.columns() {
            self.cells.get(row * self.columns() + col)
        } else {
            None
        }
    }

    /// Merges the `rows` by `cols` block whose top-left cell is (row, col). The top-left cell
    /// keeps its text and the others are covered. A merge must stay inside the table and may not
    /// touch a cell that is already merged or covered.
    pub fn merge(&mut self, row: usize, col: usize, rows: usize, cols: usize) -> Result<(), String> {
        if rows == 0 || cols == 0 || row + rows > self.rows() || col + cols > self.columns() {
            return Err(format!("merge of {rows}x{cols} at ({row}, {col}) is outside the table"));
        }
        let n = self.columns();
        for r in row..row + rows {
            for c in col..col + cols {
                if self.cells[r * n + c].span != (1, 1) {
                    return Err(format!("cell ({r}, {c}) is already merged"));
                }
            }
        }
        let text = std::mem::take(&mut self.cells[row * n + col].text);
        for r in row..row + rows {
            for c in col..col + cols {
                self.cells[r * n + c] = Cell::covered();
            }
        }
        self.cells[row * n + col] = Cell { text, span: (cols as u32, rows as u32) };
        Ok(())
    }

    /// For every grid cell, the top-left cell of the merge that covers it (itself when plain).
    /// Merges are taken in row-major order of their top-left cell, and a grid cell already claimed
    /// by an earlier merge keeps that owner: a later cell that claims it (a covered cell written
    /// as (1, 1), or with no span) cannot redraw the rules inside the earlier merge.
    fn owners(&self) -> Vec<(usize, usize)> {
        let (rows, cols) = (self.rows(), self.columns());
        let mut own: Vec<(usize, usize)> = (0..rows * cols).map(|i| (i / cols.max(1), i % cols.max(1))).collect();
        let mut claimed = vec![false; rows * cols];
        for r in 0..rows {
            for c in 0..cols {
                let Some(cell) = self.cells.get(r * cols + c) else { continue };
                if cell.span.0 == 0 || cell.span.1 == 0 || claimed[r * cols + c] {
                    continue;
                }
                for dr in 0..cell.span.1 as usize {
                    for dc in 0..cell.span.0 as usize {
                        let (rr, cc) = (r + dr, c + dc);
                        if rr < rows && cc < cols && !claimed[rr * cols + cc] {
                            claimed[rr * cols + cc] = true;
                            own[rr * cols + cc] = (r, c);
                        }
                    }
                }
            }
        }
        own
    }

    /// The text of each non-empty cell as a text item in board coordinates, in row-major order,
    /// with the variables substituted against `board`. [`Table::layout`] draws exactly these.
    pub fn cell_texts(&self, board: &Board) -> Vec<TextItem> {
        let (rows, cols) = (self.rows(), self.columns());
        let xs = edges(self.at.x, &self.column_widths);
        let ys = edges(self.at.y, &self.row_heights);
        let own = self.owners();
        let mut texts = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let Some(cell) = self.cell(r, c) else { continue };
                // Only the owner of a merged block (or a plain cell) carries its text.
                if cell.span.0 == 0 || cell.span.1 == 0 || cell.text.is_empty() || own[r * cols + c] != (r, c) {
                    continue;
                }
                let ec = (c + cell.span.0 as usize).min(cols);
                let er = (r + cell.span.1 as usize).min(rows);
                let at = Point::new((xs[c] + xs[ec]) / 2, (ys[r] + ys[er]) / 2);
                let item = TextItem {
                    uuid: String::new(),
                    text: cell.text.clone(),
                    at,
                    angle: 0.0,
                    layer: self.layer,
                    size: self.text_size,
                    thickness: self.text_thickness,
                    h: HAlign::Center,
                    v: VAlign::Center,
                    style: TextStyle::default(),
                    frame: None,
                    font: None,
                    outline: None,
                };
                let item = resolved_text(board, None, &item);
                texts.push(item.into_owned());
            }
        }
        texts
    }

    /// The table's rules and the laid-out text of its cells. A rule is drawn between two grid
    /// cells only when they belong to different merges, so a merged cell has no rule inside it.
    /// Each cell's text has its variables substituted against `board` (see
    /// [`resolved_text`]); the table itself keeps the text as written.
    pub fn layout(&self, board: &Board) -> TableLayout {
        let (rows, cols) = (self.rows(), self.columns());
        let xs = edges(self.at.x, &self.column_widths);
        let ys = edges(self.at.y, &self.row_heights);
        let own = self.owners();
        let mut lines = Vec::new();

        for i in 0..=cols {
            let x = xs[i];
            if i == 0 || i == cols {
                if self.outer_border && rows > 0 {
                    lines.push((Point::new(x, ys[0]), Point::new(x, ys[rows])));
                }
                continue;
            }
            if !self.column_separators {
                continue;
            }
            let flags: Vec<bool> = (0..rows).map(|r| own[r * cols + i - 1] != own[r * cols + i]).collect();
            for (a, b) in runs(&flags) {
                lines.push((Point::new(x, ys[a]), Point::new(x, ys[b])));
            }
        }

        for j in 0..=rows {
            let y = ys[j];
            if j == 0 || j == rows {
                if self.outer_border && cols > 0 {
                    lines.push((Point::new(xs[0], y), Point::new(xs[cols], y)));
                }
                continue;
            }
            if j == 1 && self.header_line {
                lines.push((Point::new(xs[0], y), Point::new(xs[cols], y)));
                continue;
            }
            if !self.row_separators {
                continue;
            }
            let flags: Vec<bool> = (0..cols).map(|c| own[(j - 1) * cols + c] != own[j * cols + c]).collect();
            for (a, b) in runs(&flags) {
                lines.push((Point::new(xs[a], y), Point::new(xs[b], y)));
            }
        }

        let texts = self.cell_texts(board).iter().map(|t| t.layout(Point::ZERO, 0.0)).collect();
        TableLayout { lines, line_width: self.line_width, texts }
    }

    /// The board file node, KiCad's `table`: column count, border and separator flags with their
    /// stroke, column widths, row heights, then one `table_cell` per grid cell in row order with
    /// its own position and size and its span. The table's layer and uuid follow. `source` is not
    /// written here: KiCad has no node for it, so the board's `ticad:items` property keeps it (see
    /// `items.rs`).
    pub fn to_node(&self) -> Sexpr {
        let (rows, cols) = (self.rows(), self.columns());
        let xs = edges(self.at.x, &self.column_widths);
        let ys = edges(self.at.y, &self.row_heights);
        let stroke = || node("stroke", vec![node("width", vec![num(self.line_width)]), node("type", vec![Sexpr::atom("solid")])]);
        let border = node("border", vec![node("external", vec![yes(self.outer_border)]), node("header", vec![yes(self.header_line)]), stroke()]);
        let separators = node("separators", vec![node("rows", vec![yes(self.row_separators)]), node("cols", vec![yes(self.column_separators)]), stroke()]);
        let mut cells = Vec::with_capacity(rows * cols);
        for r in 0..rows {
            for c in 0..cols {
                let cell = self.cell(r, c).cloned().unwrap_or_default();
                cells.push(node(
                    "table_cell",
                    vec![
                        Sexpr::string(cell.text),
                        node("exclude_from_sim", vec![Sexpr::atom("no")]),
                        node("at", vec![num(xs[c]), num(ys[r]), Sexpr::atom("0")]),
                        node("size", vec![num(xs[c + 1] - xs[c]), num(ys[r + 1] - ys[r])]),
                        node("margins", vec![num(0), num(0), num(0), num(0)]),
                        node("span", vec![Sexpr::atom(cell.span.0.to_string()), Sexpr::atom(cell.span.1.to_string())]),
                        node(
                            "effects",
                            vec![
                                node("font", vec![node("size", vec![num(self.text_size.0), num(self.text_size.1)]), node("thickness", vec![num(self.text_thickness)])]),
                                // Centred text is the default, and KiCad rejects `(justify center)`.
                            ],
                        ),
                    ],
                ));
            }
        }
        Sexpr::list(vec![
            Sexpr::atom("table"),
            node("column_count", vec![Sexpr::atom(cols.to_string())]),
            border,
            separators,
            node("column_widths", self.column_widths.iter().map(|w| num(*w)).collect()),
            node("row_heights", self.row_heights.iter().map(|h| num(*h)).collect()),
            node("cells", cells),
            node("layer", vec![Sexpr::string(self.layer.name())]),
            node("uuid", vec![Sexpr::string(self.uuid.clone())]),
        ])
    }

    /// Reads a `table` node written by [`Table::to_node`] or by KiCad. None for another node, for
    /// missing column widths or row heights, or when the number of cells is not rows times
    /// columns. The position is the first cell's corner. The layer is kept as the file names it
    /// (the layer rule of [`is_table_layer`] is enforced when a user sets it). A cell that a merge
    /// covers keeps its own span, but [`Table::layout`] draws it as part of the merge.
    /// `source` is `None` here; the board reader fills it in from `ticad:items`.
    pub fn from_node(e: &Sexpr) -> Option<Table> {
        if e.head() != Some("table") {
            return None;
        }
        let column_widths: Vec<Nm> = e.child("column_widths")?.args().iter().map(|a| mm_at(Some(a))).collect();
        let row_heights: Vec<Nm> = e.child("row_heights")?.args().iter().map(|a| mm_at(Some(a))).collect();
        let cell_nodes: Vec<&Sexpr> = e.child("cells").map(|c| c.children("table_cell").collect()).unwrap_or_default();
        if cell_nodes.len() != column_widths.len() * row_heights.len() {
            return None;
        }
        let mut cells = Vec::with_capacity(cell_nodes.len());
        for n in &cell_nodes {
            let text = n.arg(0)?.as_str()?.to_owned();
            let span = |i: usize| n.child("span").and_then(|s| s.arg(i)).and_then(|a| a.as_f64()).map_or(1, |v| v as u32);
            cells.push(Cell { text, span: (span(0), span(1)) });
        }
        let at = cell_nodes.first().and_then(|n| n.child("at")).map_or(Point::ZERO, |a| Point::new(mm_at(a.arg(0)), mm_at(a.arg(1))));
        let font = cell_nodes.first().and_then(|n| n.child("effects")).and_then(|f| f.child("font"));
        let flag = |n: Option<&Sexpr>, name: &str| n.and_then(|n| n.child_str(name)) == Some("yes");
        let border = e.child("border");
        let seps = e.child("separators");
        Some(Table {
            uuid: e.child_str("uuid").unwrap_or("").to_owned(),
            at,
            layer: e.child("layer").and_then(|l| l.arg(0)).and_then(|a| a.as_str()).and_then(LayerId::from_name).unwrap_or(LayerId::CMTS_USER),
            column_widths,
            row_heights,
            cells,
            outer_border: flag(border, "external"),
            header_line: flag(border, "header"),
            row_separators: flag(seps, "rows"),
            column_separators: flag(seps, "cols"),
            line_width: border.and_then(|b| b.child("stroke")).and_then(|s| s.child("width")).map_or(150_000, |w| mm_at(w.arg(0))),
            text_size: font.and_then(|f| f.child("size")).map_or((1_000_000, 1_000_000), |s| (mm_at(s.arg(0)), mm_at(s.arg(1)))),
            text_thickness: font.and_then(|f| f.child("thickness")).map_or(150_000, |t| mm_at(t.arg(0))),
            source: TableSource::None,
        })
    }
}

fn node(name: &str, args: Vec<Sexpr>) -> Sexpr {
    let mut v = vec![Sexpr::atom(name)];
    v.extend(args);
    Sexpr::list(v)
}

fn num(nm: Nm) -> Sexpr {
    Sexpr::atom(fmt_mm(nm))
}

fn yes(b: bool) -> Sexpr {
    Sexpr::atom(if b { "yes" } else { "no" })
}

fn mm_at(e: Option<&Sexpr>) -> Nm {
    e.and_then(|x| x.as_f64()).map_or(0, |v| (v * NM_PER_MM as f64).round() as Nm)
}

fn wrong(property: &'static str, expected: ValueType) -> ValueError {
    ValueError::Type { property, expected }
}

impl Reflect for Table {
    const KIND: ItemKind = ItemKind::Table;
    fn properties() -> &'static [Property<Table>] {
        static P: [Property<Table>; 6] = [
            Property {
                name: "Position",
                ty: ValueType::Point,
                unit: Unit::Length,
                get: |t| Value::Point(t.at),
                set: Some(|t, v| match v {
                    Value::Point(p) => {
                        t.at = p;
                        Ok(())
                    }
                    _ => Err(wrong("Position", ValueType::Point)),
                }),
            },
            Property {
                name: "Layer",
                ty: ValueType::Layer,
                unit: Unit::None,
                get: |t| Value::Layer(t.layer),
                set: Some(|t, v| match v {
                    Value::Layer(l) if is_table_layer(l) => {
                        t.layer = l;
                        Ok(())
                    }
                    Value::Layer(l) => Err(ValueError::Invalid { property: "Layer", got: l.name() }),
                    _ => Err(wrong("Layer", ValueType::Layer)),
                }),
            },
            Property {
                name: "Text_Size",
                ty: ValueType::Size,
                unit: Unit::Length,
                get: |t| Value::Size(t.text_size.0, t.text_size.1),
                set: Some(|t, v| match v {
                    Value::Size(h, w) => {
                        t.text_size = (h, w);
                        Ok(())
                    }
                    _ => Err(wrong("Text_Size", ValueType::Size)),
                }),
            },
            Property {
                name: "Line_Width",
                ty: ValueType::Length,
                unit: Unit::Length,
                get: |t| Value::Length(t.line_width),
                set: Some(|t, v| match v {
                    Value::Length(x) => {
                        t.line_width = x;
                        Ok(())
                    }
                    _ => Err(wrong("Line_Width", ValueType::Length)),
                }),
            },
            Property {
                name: "Source",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.source.name().to_owned()),
                set: Some(|t, v| match v {
                    Value::Str(s) => {
                        t.source = TableSource::from_name(&s).ok_or(ValueError::Invalid { property: "Source", got: s })?;
                        Ok(())
                    }
                    _ => Err(wrong("Source", ValueType::Str)),
                }),
            },
            Property {
                name: "UUID",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.uuid.clone()),
                set: None,
            },
        ];
        &P
    }
}
