//! Drill map generator (ARCH_OUT_003, groundwork for REQ_OUT_026).
//!
//! Builds a deterministic list of vector primitives ([`DrillMapPrimitive`]) containing:
//! 1. The board outline (`Edge.Cuts` graphics),
//! 2. A monochrome-distinguishable symbol at each hole hit from [`DrillTable`], and
//! 3. A legend table matching [`super::report::DrillReportGenerator`].
//!
//! The same primitive list is written as a Gerber X2 file through the Gerber writer here, and
//! can be drawn directly by stage 4 plot back-ends (PDF, DXF, SVG).

use std::collections::BTreeMap;

use crate::drill::report::{build_report_rows, ReportUnits};
use crate::drill::DrillTable;
use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::gerber::settings::GerberSettings;
use crate::gerber::writer::{write_ops_gerber, MacroDef, MacroPrim, Op};
use ticad_model::annot::{HAlign, TextItem, VAlign};
use ticad_model::board::{Board, Graphic, GraphicGeom, Shape};
use ticad_model::geom::arc_points;
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point, Rect};

const OUTLINE_DEFAULT_WIDTH: Nm = 150_000;
const SYMBOL_STROKE_WIDTH: Nm = 120_000;
const MIN_SYMBOL_DIA: Nm = 800_000;
const MAX_SYMBOL_DIA: Nm = 2_400_000;
const TABLE_LINE_WIDTH: Nm = 100_000;
const TABLE_TEXT_HEIGHT: Nm = 1_000_000;
const TABLE_TEXT_WIDTH: Nm = 140_000;
const TABLE_ROW_HEIGHT: Nm = 2_200_000;
const TABLE_MARGIN_Y: Nm = 4_000_000;
const TABLE_PAD_X: Nm = 600_000;
const TABLE_CHAR_ADVANCE: Nm = 750_000;

/// One vector primitive in a [`DrillMap`], in board-coordinate nanometres (y-down).
#[derive(Clone, Debug, PartialEq)]
pub enum DrillMapPrimitive {
    /// Straight line segment from `a` to `b` with stroke width `width`.
    Line { a: Point, b: Point, width: Nm },
    /// Connected polyline through `pts` with stroke width `width`.
    Polyline { pts: Vec<Point>, width: Nm },
    /// Circle centered at `center` with `radius`, stroke `width`, and `filled` flag.
    Circle {
        center: Point,
        radius: Nm,
        width: Nm,
        filled: bool,
    },
    /// Polygon with vertices `pts`, stroke `width`, and `filled` flag.
    Polygon {
        pts: Vec<Point>,
        width: Nm,
        filled: bool,
    },
    /// Tool symbol placed at `pos` (for a hole hit when `is_hole` is `true`, or a legend sample).
    Symbol {
        pos: Point,
        diameter: Nm,
        width: Nm,
        tool_number: usize,
        symbol: String,
        is_hole: bool,
    },
    /// Text label anchored at `pos` (left-aligned, vertically centered).
    Text {
        text: String,
        pos: Point,
        height: Nm,
        width: Nm,
    },
}

/// Vector drill map built once from a board and [`DrillTable`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrillMap {
    pub primitives: Vec<DrillMapPrimitive>,
}

impl DrillMap {
    /// Build a [`DrillMap`] from `board`, `table`, and `units`.
    pub fn from_board(board: &Board, table: &DrillTable, units: ReportUnits) -> Self {
        let mut primitives = Vec::new();

        // 1. Board outline (`Edge.Cuts`).
        for g in board
            .graphics
            .iter()
            .filter(|g| g.layer == LayerId::EDGE_CUTS)
        {
            push_graphic(&mut primitives, g);
        }
        for fp in &board.footprints {
            for g in fp.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
                push_graphic(&mut primitives, g);
            }
        }

        // 2. Hole symbols (one per hit in deterministic DrillTable order).
        for tool in table.tools() {
            let dia = tool.finished_size.clamp(MIN_SYMBOL_DIA, MAX_SYMBOL_DIA);
            for hit in &tool.hits {
                if let Some((a, b)) = hit.slot {
                    primitives.push(DrillMapPrimitive::Line {
                        a,
                        b,
                        width: SYMBOL_STROKE_WIDTH,
                    });
                }
                primitives.push(DrillMapPrimitive::Symbol {
                    pos: hit.pos,
                    diameter: dia,
                    width: SYMBOL_STROKE_WIDTH,
                    tool_number: tool.number,
                    symbol: tool.symbol.clone(),
                    is_hole: true,
                });
            }
        }

        // 3. Legend table below the board bounding box.
        let bbox = board.bbox();
        let origin = if bbox == Rect::EMPTY {
            Point::ZERO
        } else {
            Point::new(bbox.min.x, bbox.max.y + TABLE_MARGIN_Y)
        };
        push_legend_table(&mut primitives, table, units, origin);

        Self { primitives }
    }

    /// Build a [`DrillMap`] from a [`Snapshot`], `table`, and `units`.
    pub fn from_snapshot(snapshot: &Snapshot, table: &DrillTable, units: ReportUnits) -> Self {
        Self::from_board(&snapshot.board, table, units)
    }

    /// Borrow the public vector primitive list.
    pub fn primitives(&self) -> &[DrillMapPrimitive] {
        &self.primitives
    }

    /// Serialise this drill map as a Gerber X2 file using the default 4.6 mm Gerber writer.
    pub fn to_gerber(&self, name: &str) -> Result<String, String> {
        self.to_gerber_with_settings(name, &GerberSettings::default())
    }

    /// Serialise this drill map as a Gerber file with explicit [`GerberSettings`].
    pub fn to_gerber_with_settings(
        &self,
        name: &str,
        settings: &GerberSettings,
    ) -> Result<String, String> {
        let mut ops = Vec::new();
        let mut macro_cache: BTreeMap<(usize, String, Nm, Nm), MacroDef> = BTreeMap::new();

        for prim in &self.primitives {
            match prim {
                DrillMapPrimitive::Line { a, b, width } => {
                    ops.push(Op::Line {
                        a: *a,
                        b: *b,
                        w: (*width).max(1),
                    });
                }
                DrillMapPrimitive::Polyline { pts, width } => {
                    if pts.len() >= 2 {
                        ops.push(Op::Polyline {
                            pts: pts.clone(),
                            w: (*width).max(1),
                        });
                    }
                }
                DrillMapPrimitive::Circle {
                    center,
                    radius,
                    width,
                    filled,
                } => {
                    if *filled {
                        ops.push(Op::Flash {
                            c: *center,
                            dia: (2 * *radius).max(1),
                        });
                    } else {
                        ops.push(Op::Polyline {
                            pts: circle_ring_points(*center, *radius, 72),
                            w: (*width).max(1),
                        });
                    }
                }
                DrillMapPrimitive::Polygon { pts, width, filled } => {
                    if *filled && pts.len() >= 3 {
                        ops.push(Op::Region { pts: pts.clone() });
                    }
                    if (*width > 0 || !*filled) && pts.len() >= 2 {
                        let mut ring = pts.clone();
                        if ring.first() != ring.last() {
                            ring.push(ring[0]);
                        }
                        ops.push(Op::Polyline {
                            pts: ring,
                            w: (*width).max(1),
                        });
                    }
                }
                DrillMapPrimitive::Symbol {
                    pos,
                    diameter,
                    width,
                    tool_number,
                    symbol,
                    is_hole,
                } => {
                    if *is_hole {
                        let key = (*tool_number, symbol.clone(), *diameter, *width);
                        let macro_def = macro_cache
                            .entry(key)
                            .or_insert_with(|| build_symbol_macro(*diameter, *width, symbol))
                            .clone();
                        ops.push(Op::MacroFlash {
                            c: *pos,
                            macro_def,
                        });
                    } else {
                        for sub in symbol_primitives(*pos, *diameter, *width, symbol) {
                            push_non_flash_prim(&mut ops, &sub);
                        }
                    }
                }
                DrillMapPrimitive::Text {
                    text,
                    pos,
                    height,
                    width,
                } => {
                    push_text_ops(&mut ops, text, *pos, *height, *width, HAlign::Left);
                }
            }
        }

        write_ops_gerber(&ops, "OtherDrawing,DrillMap", "Positive", name, settings)
    }
}

/// Expand a tool symbol at `pos` into basic vector primitives (for stage 4 plotters and legend
/// samples).
pub fn symbol_primitives(
    pos: Point,
    diameter: Nm,
    width: Nm,
    symbol: &str,
) -> Vec<DrillMapPrimitive> {
    let r = (diameter / 2).max(100_000);
    let w = width.max(1);
    let d_diag = r * 707 / 1000;
    let mut out = Vec::new();

    match symbol {
        "+" => {
            out.push(DrillMapPrimitive::Line {
                a: Point::new(pos.x - r, pos.y),
                b: Point::new(pos.x + r, pos.y),
                width: w,
            });
            out.push(DrillMapPrimitive::Line {
                a: Point::new(pos.x, pos.y - r),
                b: Point::new(pos.x, pos.y + r),
                width: w,
            });
        }
        "X" => {
            out.push(DrillMapPrimitive::Line {
                a: Point::new(pos.x - d_diag, pos.y - d_diag),
                b: Point::new(pos.x + d_diag, pos.y + d_diag),
                width: w,
            });
            out.push(DrillMapPrimitive::Line {
                a: Point::new(pos.x - d_diag, pos.y + d_diag),
                b: Point::new(pos.x + d_diag, pos.y - d_diag),
                width: w,
            });
        }
        "O" => {
            out.push(DrillMapPrimitive::Circle {
                center: pos,
                radius: r,
                width: w,
                filled: false,
            });
        }
        "*" => {
            out.push(DrillMapPrimitive::Line {
                a: Point::new(pos.x - r, pos.y),
                b: Point::new(pos.x + r, pos.y),
                width: w,
            });
            out.push(DrillMapPrimitive::Line {
                a: Point::new(pos.x, pos.y - r),
                b: Point::new(pos.x, pos.y + r),
                width: w,
            });
            out.push(DrillMapPrimitive::Line {
                a: Point::new(pos.x - d_diag, pos.y - d_diag),
                b: Point::new(pos.x + d_diag, pos.y + d_diag),
                width: w,
            });
            out.push(DrillMapPrimitive::Line {
                a: Point::new(pos.x - d_diag, pos.y + d_diag),
                b: Point::new(pos.x + d_diag, pos.y - d_diag),
                width: w,
            });
        }
        "#" => {
            let s = r * 800 / 1000;
            let bar = r * 320 / 1000;
            out.push(DrillMapPrimitive::Polygon {
                pts: vec![
                    Point::new(pos.x - s, pos.y - s),
                    Point::new(pos.x + s, pos.y - s),
                    Point::new(pos.x + s, pos.y + s),
                    Point::new(pos.x - s, pos.y + s),
                ],
                width: w,
                filled: false,
            });
            out.push(DrillMapPrimitive::Line {
                a: Point::new(pos.x - s, pos.y - bar),
                b: Point::new(pos.x + s, pos.y - bar),
                width: w,
            });
            out.push(DrillMapPrimitive::Line {
                a: Point::new(pos.x - s, pos.y + bar),
                b: Point::new(pos.x + s, pos.y + bar),
                width: w,
            });
        }
        "@" => {
            out.push(DrillMapPrimitive::Circle {
                center: pos,
                radius: r,
                width: w,
                filled: false,
            });
            out.push(DrillMapPrimitive::Circle {
                center: pos,
                radius: (r / 2).max(50_000),
                width: w,
                filled: false,
            });
        }
        other => {
            out.push(DrillMapPrimitive::Circle {
                center: pos,
                radius: r,
                width: w,
                filled: false,
            });
            let text_h = (diameter * 55 / 100).max(200_000);
            let item = TextItem {
                text: other.to_owned(),
                at: pos,
                size: (text_h, text_h),
                thickness: w,
                h: HAlign::Center,
                v: VAlign::Center,
                ..TextItem::default()
            };
            let layout = item.layout(Point::ZERO, 0.0);
            for stroke in layout.strokes {
                if stroke.len() == 1 {
                    out.push(DrillMapPrimitive::Line {
                        a: stroke[0],
                        b: stroke[0],
                        width: layout.pen.max(1),
                    });
                } else if stroke.len() >= 2 {
                    out.push(DrillMapPrimitive::Polyline {
                        pts: stroke,
                        width: layout.pen.max(1),
                    });
                }
            }
        }
    }
    out
}

fn build_symbol_macro(diameter: Nm, width: Nm, symbol: &str) -> MacroDef {
    let local_prims = symbol_primitives(Point::ZERO, diameter, width, symbol);
    let mut prims = Vec::new();
    for p in local_prims {
        match p {
            DrillMapPrimitive::Line { a, b, width } => {
                prims.push(MacroPrim::Line { a, b, width });
            }
            DrillMapPrimitive::Polyline { pts, width } => {
                for seg in pts.windows(2) {
                    prims.push(MacroPrim::Line {
                        a: seg[0],
                        b: seg[1],
                        width,
                    });
                }
            }
            DrillMapPrimitive::Circle {
                center,
                radius,
                width,
                filled,
            } => {
                if filled {
                    prims.push(MacroPrim::Circle {
                        center,
                        dia: 2 * radius,
                    });
                } else {
                    let ring = circle_ring_points(center, radius, 24);
                    for seg in ring.windows(2) {
                        prims.push(MacroPrim::Line {
                            a: seg[0],
                            b: seg[1],
                            width,
                        });
                    }
                }
            }
            DrillMapPrimitive::Polygon { pts, width, filled } => {
                if filled && pts.len() >= 3 {
                    prims.push(MacroPrim::Outline { pts: pts.clone() });
                }
                if (!filled || width > 0) && pts.len() >= 2 {
                    for seg in pts.windows(2) {
                        prims.push(MacroPrim::Line {
                            a: seg[0],
                            b: seg[1],
                            width,
                        });
                    }
                    if pts.len() >= 3 {
                        prims.push(MacroPrim::Line {
                            a: *pts.last().unwrap(),
                            b: pts[0],
                            width,
                        });
                    }
                }
            }
            DrillMapPrimitive::Symbol { .. } | DrillMapPrimitive::Text { .. } => {}
        }
    }
    MacroDef { prims }
}

fn push_non_flash_prim(ops: &mut Vec<Op>, prim: &DrillMapPrimitive) {
    match prim {
        DrillMapPrimitive::Line { a, b, width } => {
            ops.push(Op::Line {
                a: *a,
                b: *b,
                w: (*width).max(1),
            });
        }
        DrillMapPrimitive::Polyline { pts, width } => {
            if pts.len() >= 2 {
                ops.push(Op::Polyline {
                    pts: pts.clone(),
                    w: (*width).max(1),
                });
            }
        }
        DrillMapPrimitive::Circle {
            center,
            radius,
            width,
            ..
        } => {
            ops.push(Op::Polyline {
                pts: circle_ring_points(*center, *radius, 36),
                w: (*width).max(1),
            });
        }
        DrillMapPrimitive::Polygon { pts, width, .. } => {
            if pts.len() >= 2 {
                let mut ring = pts.clone();
                if ring.first() != ring.last() {
                    ring.push(ring[0]);
                }
                ops.push(Op::Polyline {
                    pts: ring,
                    w: (*width).max(1),
                });
            }
        }
        DrillMapPrimitive::Symbol { .. } | DrillMapPrimitive::Text { .. } => {}
    }
}

fn push_text_ops(ops: &mut Vec<Op>, text: &str, pos: Point, height: Nm, width: Nm, h: HAlign) {
    let item = TextItem {
        text: text.to_owned(),
        at: pos,
        size: (height, height),
        thickness: width,
        h,
        v: VAlign::Center,
        ..TextItem::default()
    };
    let layout = item.layout(Point::ZERO, 0.0);
    for stroke in layout.strokes {
        if stroke.len() == 1 {
            ops.push(Op::Line {
                a: stroke[0],
                b: stroke[0],
                w: layout.pen.max(1),
            });
        } else if stroke.len() >= 2 {
            ops.push(Op::Polyline {
                pts: stroke,
                w: layout.pen.max(1),
            });
        }
    }
}

fn circle_ring_points(center: Point, radius: Nm, segments: usize) -> Vec<Point> {
    (0..=segments)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / segments as f64;
            Point::new(
                center.x + (radius as f64 * t.cos()).round() as i64,
                center.y + (radius as f64 * t.sin()).round() as i64,
            )
        })
        .collect()
}

fn push_graphic(out: &mut Vec<DrillMapPrimitive>, gr: &Graphic) {
    let w = if gr.width > 0 {
        gr.width
    } else {
        OUTLINE_DEFAULT_WIDTH
    };
    match &gr.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => {
            out.push(DrillMapPrimitive::Line {
                a: *a,
                b: *b,
                width: w,
            });
        }
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            let pts = arc_points(*start, *mid, *end, 1000.0);
            if pts.len() >= 2 {
                out.push(DrillMapPrimitive::Polyline { pts, width: w });
            }
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            out.push(DrillMapPrimitive::Circle {
                center: *center,
                radius: *radius,
                width: w,
                filled: gr.filled,
            });
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            out.push(DrillMapPrimitive::Polygon {
                pts: vec![*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)],
                width: w,
                filled: gr.filled,
            });
        }
        GraphicGeom::Poly(pts) => {
            if !pts.is_empty() {
                out.push(DrillMapPrimitive::Polygon {
                    pts: pts.clone(),
                    width: w,
                    filled: gr.filled,
                });
            }
        }
        GraphicGeom::Text { .. } => {}
    }
}

fn push_legend_table(
    out: &mut Vec<DrillMapPrimitive>,
    table: &DrillTable,
    units: ReportUnits,
    origin: Point,
) {
    let rows = build_report_rows(table, units);
    // The `Feature` column is there only for a table with a counterbore or countersink.
    let featured = table.tools().iter().any(|t| t.post_machining.is_some());
    let columns = if featured { 10 } else { 9 };
    let headers = [
        "Symbol",
        "Tool",
        "Finished",
        "Tool Size",
        "Tolerance",
        "Plating",
        "Shape",
        "Qty",
        "Span",
        "Feature",
    ];
    let mut max_chars: [usize; 10] = headers.map(str::len);
    max_chars[0] = max_chars[0].max(4);
    for row in &rows {
        let cells = [
            row.symbol.as_str(),
            row.tool.as_str(),
            row.finished_size.as_str(),
            row.tool_size.as_str(),
            row.tolerance.as_str(),
            row.plating,
            row.shape,
            row.quantity.as_str(),
            row.span.as_str(),
            row.feature.as_str(),
        ];
        for (i, c) in cells.iter().enumerate() {
            max_chars[i] = max_chars[i].max(c.chars().count());
        }
    }

    let all_widths: [Nm; 10] = max_chars.map(|n| n as Nm * TABLE_CHAR_ADVANCE + 2 * TABLE_PAD_X);
    let col_widths = &all_widths[..columns];
    let total_w: Nm = col_widths.iter().sum();
    let num_rows = 2 + rows.len(); // title + header + data rows
    let total_h = num_rows as Nm * TABLE_ROW_HEIGHT;

    // Title row.
    out.push(DrillMapPrimitive::Text {
        text: "DRILL LEGEND".into(),
        pos: Point::new(origin.x + TABLE_PAD_X, origin.y + TABLE_ROW_HEIGHT / 2),
        height: TABLE_TEXT_HEIGHT,
        width: TABLE_TEXT_WIDTH,
    });

    // Header row.
    let header_y = origin.y + TABLE_ROW_HEIGHT + TABLE_ROW_HEIGHT / 2;
    let mut x = origin.x;
    for (col_idx, header) in headers[..columns].iter().enumerate() {
        out.push(DrillMapPrimitive::Text {
            text: (*header).into(),
            pos: Point::new(x + TABLE_PAD_X, header_y),
            height: TABLE_TEXT_HEIGHT,
            width: TABLE_TEXT_WIDTH,
        });
        x += col_widths[col_idx];
    }

    // Data rows.
    for (row_idx, (tool, row)) in table.tools().iter().zip(rows.iter()).enumerate() {
        let row_top = origin.y + (2 + row_idx) as Nm * TABLE_ROW_HEIGHT;
        let row_cy = row_top + TABLE_ROW_HEIGHT / 2;

        // Symbol preview in column 0.
        let sym_cx = origin.x + col_widths[0] / 2;
        out.push(DrillMapPrimitive::Symbol {
            pos: Point::new(sym_cx, row_cy),
            diameter: (TABLE_ROW_HEIGHT * 55 / 100).max(MIN_SYMBOL_DIA),
            width: SYMBOL_STROKE_WIDTH,
            tool_number: tool.number,
            symbol: tool.symbol.clone(),
            is_hole: false,
        });

        let text_cells = [
            row.tool.as_str(),
            row.finished_size.as_str(),
            row.tool_size.as_str(),
            row.tolerance.as_str(),
            row.plating,
            row.shape,
            row.quantity.as_str(),
            row.span.as_str(),
            row.feature.as_str(),
        ];
        let mut cx = origin.x + col_widths[0];
        for (i, cell) in text_cells[..columns - 1].iter().enumerate() {
            out.push(DrillMapPrimitive::Text {
                text: (*cell).into(),
                pos: Point::new(cx + TABLE_PAD_X, row_cy),
                height: TABLE_TEXT_HEIGHT,
                width: TABLE_TEXT_WIDTH,
            });
            cx += col_widths[i + 1];
        }
    }

    // Horizontal grid lines.
    for r in 0..=num_rows {
        let y = origin.y + r as Nm * TABLE_ROW_HEIGHT;
        out.push(DrillMapPrimitive::Line {
            a: Point::new(origin.x, y),
            b: Point::new(origin.x + total_w, y),
            width: TABLE_LINE_WIDTH,
        });
    }

    // Vertical grid lines (outer border full height; inner dividers from header row down).
    let mut vx = origin.x;
    for (i, cw) in col_widths.iter().enumerate() {
        let y_start = if i == 0 {
            origin.y
        } else {
            origin.y + TABLE_ROW_HEIGHT
        };
        out.push(DrillMapPrimitive::Line {
            a: Point::new(vx, y_start),
            b: Point::new(vx, origin.y + total_h),
            width: TABLE_LINE_WIDTH,
        });
        vx += cw;
    }
    out.push(DrillMapPrimitive::Line {
        a: Point::new(origin.x + total_w, origin.y),
        b: Point::new(origin.x + total_w, origin.y + total_h),
        width: TABLE_LINE_WIDTH,
    });
}

/// Convenience helper: build and serialise a Gerber X2 drill map for `board`.
pub fn drill_map_gerber(board: &Board, name: &str) -> Result<String, String> {
    let table = DrillTable::from_board(board, 0);
    DrillMap::from_board(board, &table, ReportUnits::Mm).to_gerber(name)
}

/// Fabrication generator (`"drill_map"`) producing a Gerber X2 drill map from [`DrillTable`].
pub struct DrillMapGenerator;

impl Generator for DrillMapGenerator {
    fn id(&self) -> &'static str {
        "drill_map"
    }

    fn settings(&self) -> Schema {
        Schema::new()
            .field(
                "units",
                SettingKind::Text,
                "Legend length units: mm (default), mil, or in",
            )
            .field(
                "plating_allowance",
                SettingKind::Float,
                "Plating allowance in mm added to finished size for plated holes",
            )
            .field("name", SettingKind::Text, "Optional output label")
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let units = ReportUnits::parse(settings.get_str("units").unwrap_or(""))?;
        let allowance_nm = settings
            .get_float("plating_allowance")
            .map(|mm| (mm * 1_000_000.0).round() as Nm)
            .unwrap_or(0);
        let label = settings.get_str("name").unwrap_or(&snapshot.name);
        let table = DrillTable::from_snapshot(snapshot, allowance_nm);
        let map = DrillMap::from_snapshot(snapshot, &table, units);
        let gerber = map.to_gerber(label)?;
        sink.push_text(format!("{}-drill-map.gbr", snapshot.name), gerber);
        Ok(())
    }
}
