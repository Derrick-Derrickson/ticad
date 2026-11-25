//! Generated tables (REQ_BRD_052, REQ_BRD_053). A table whose [`TableSource`] is the layer stack
//! or the board characteristics has its cells filled from the board: one row per stack layer
//! with a total row, or one row per characteristic. The session runs [`refresh_all`] as part of
//! a commit (and of an undo or redo) that can change what a table shows, so the table joins that
//! commit. It reads only the board, never the tables, so one refresh reaches a fixed point and
//! never loops.

use super::table::{Cell, Table, TableSource};
use crate::board::Board;
use crate::fab;
use crate::stack::StackKind;
use crate::layer::LayerId;
use crate::units::{fmt_mm, Nm, Point, Rect};

/// Width of a column and height of a row that a refresh gives a new row or column.
const NEW_COLUMN_WIDTH: Nm = 30_000_000;
const NEW_ROW_HEIGHT: Nm = 5_000_000;

/// The rows a source fills the table with, the first row being the header. None for a source
/// that is not generated here (none, and drills, which have their own task).
fn rows_for(b: &Board, source: TableSource) -> Option<Vec<Vec<String>>> {
    match source {
        TableSource::None | TableSource::Drills => None,
        TableSource::LayerStack => Some(layer_stack_rows(b)),
        TableSource::BoardCharacteristics => Some(characteristics_rows(b)),
    }
}

fn row(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|c| (*c).to_owned()).collect()
}

fn kind_name(kind: StackKind) -> &'static str {
    match kind {
        StackKind::Copper => "copper",
        StackKind::Dielectric => "dielectric",
        StackKind::SolderMask => "solder mask",
        StackKind::Silkscreen => "silkscreen",
        StackKind::Paste => "paste",
        StackKind::SurfaceFinish => "surface finish",
        StackKind::Coverlay => "coverlay",
        StackKind::Stiffener => "stiffener",
        StackKind::Adhesive => "adhesive",
        StackKind::BendArea => "bend area",
        StackKind::PressureSensitiveAdhesive => "pressure sensitive adhesive",
    }
}

/// One row per stack layer in stack order: name, type, material, thickness, copper weight and
/// relative permittivity, then a total row with the whole stack's thickness.
fn layer_stack_rows(b: &Board) -> Vec<Vec<String>> {
    let mut rows = vec![row(&["Name", "Type", "Material", "Thickness (mm)", "Copper (oz)", "Er"])];
    for l in &b.stack.layers {
        let weight = if l.kind == StackKind::Copper { format!("{:.1}", l.weight_oz()) } else { String::new() };
        let er = l.slab.epsilon_r.map_or(String::new(), |e| e.to_string());
        rows.push(vec![l.name.clone(), kind_name(l.kind).to_owned(), l.slab.material.clone(), fmt_mm(l.thickness()), weight, er]);
    }
    rows.push(row(&["Total", "", "", &fmt_mm(b.stack.total_thickness()), "", ""]));
    rows
}

fn opt_mm(v: Option<Nm>) -> String {
    v.map_or_else(|| "-".to_owned(), fmt_mm)
}

/// One row per characteristic: size, layer count, thickness, the narrowest track, the clearance
/// in use, the smallest hole, the surface finish and the mask and legend colours.
fn characteristics_rows(b: &Board) -> Vec<Vec<String>> {
    let outline = b.bbox();
    let size = if outline.is_empty() { "-".to_owned() } else { format!("{} x {}", fmt_mm(outline.width()), fmt_mm(outline.height())) };
    let layers = b.stack.layers.iter().filter(|l| l.kind == StackKind::Copper).count().to_string();
    let min_track = b.tracks.iter().map(|t| t.width).min();
    let min_hole = b
        .vias
        .iter()
        .map(|v| v.drill)
        .chain(b.footprints.iter().flat_map(|f| f.pads.iter()).filter_map(|p| p.drill.as_ref().map(|d| d.size.0)))
        .min();
    vec![
        row(&["Parameter", "Value"]),
        row(&["Board size (mm)", &size]),
        row(&["Layers", &layers]),
        row(&["Thickness (mm)", &fmt_mm(b.stack.total_thickness())]),
        row(&["Minimum track width (mm)", &opt_mm(min_track)]),
        row(&["Clearance (mm)", &fmt_mm(b.rules.clearance)]),
        row(&["Minimum hole (mm)", &opt_mm(min_hole)]),
        row(&["Surface finish", fab::surface_finish(b).unwrap_or("-")]),
        row(&["Mask colour", fab::mask_colour(b).unwrap_or("-")]),
        row(&["Legend colour", fab::legend_colour(b).unwrap_or("-")]),
    ]
}

/// The area a table covers on its layer: from its top-left corner over its column widths and row
/// heights.
pub fn table_bounds(t: &Table) -> Rect {
    let w: Nm = t.column_widths.iter().sum();
    let h: Nm = t.row_heights.iter().sum();
    Rect::from_points(t.at, Point::new(t.at.x + w, t.at.y + h))
}

/// Brings `t`'s cells up to date with `b`. Returns whether anything changed. A table without a
/// generated source is left alone. Generated cells are plain: a merge of a generated table is
/// dropped when it is refreshed.
pub fn refresh_table(b: &Board, t: &mut Table) -> bool {
    let Some(rows) = rows_for(b, t.source) else { return false };
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut column_widths = t.column_widths.clone();
    column_widths.resize(cols, NEW_COLUMN_WIDTH);
    let mut row_heights = t.row_heights.clone();
    row_heights.resize(rows.len(), NEW_ROW_HEIGHT);
    let cells: Vec<Cell> = rows.iter().flat_map(|r| (0..cols).map(move |c| Cell::new(r.get(c).map_or("", String::as_str)))).collect();
    let next = Table { column_widths, row_heights, cells, ..t.clone() };
    if next == *t {
        return false;
    }
    *t = next;
    true
}

/// A generated table that a refresh changed: its uuid, its layer, and the area it covered before
/// and after the change (so a change set can report the whole of it).
#[derive(Clone, Debug, PartialEq)]
pub struct Refreshed {
    pub uuid: String,
    pub layer: LayerId,
    pub bounds: Rect,
}

/// Refreshes every generated table of `b` and returns the ones whose cells changed.
pub fn refresh_all(b: &mut Board) -> Vec<Refreshed> {
    if !b.tables.iter().any(|t| t.source.is_generated()) {
        return Vec::new();
    }
    let mut changed = Vec::new();
    let mut updates = Vec::new();
    for (id, t) in b.tables.iter_ids() {
        if !t.source.is_generated() {
            continue;
        }
        let mut next = t.clone();
        if refresh_table(b, &mut next) {
            let bounds = table_bounds(t).union(&table_bounds(&next));
            changed.push(Refreshed { uuid: t.uuid.clone(), layer: t.layer, bounds });
            updates.push((id, next));
        }
    }
    for (id, next) in updates {
        if let Some(t) = b.tables.get_mut(id) {
            *t = next;
        }
    }
    changed
}
