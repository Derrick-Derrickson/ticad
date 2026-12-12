//! Interactive HTML assembly guide generator (REQ_OUT_091, ARCH_OUT_006).
//!
//! Emits a single self-contained HTML file with the BOM table beside inline SVG drawings of the
//! front and back of the board (outline, pads, silkscreen, and component outlines). Selecting a BOM
//! line highlights its components on the board, and selecting a component highlights its BOM line.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::bom::{build_rows_with_component_refs, BomRowsWithRefs};
use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::natural_key;
use crate::variant::{add_variant_settings, components_for_output, OutputComponent};
use ticad_model::board::{Board, Graphic, GraphicGeom, PadKind, PadShape, Shape};
use ticad_model::geom::arc_points;
use ticad_model::layer::LayerId;
use ticad_model::pad::Pad;
use ticad_model::units::{Nm, Point};
use ticad_model::Footprint;

const ASSEMBLY_JS: &str = include_str!("../resources/assembly.js");
const ARC_ERR_NM: f64 = 25_000.0;
const SVG_MARGIN_MM: f64 = 2.5;
const FALLBACK_OUTLINE_PAD_MM: f64 = 0.35;
const HALO_PAD_MM: f64 = 0.55;

/// Interactive HTML assembly guide generator (`"assembly_html"`).
pub struct AssemblyHtmlGenerator;

impl Generator for AssemblyHtmlGenerator {
    fn id(&self) -> &'static str {
        "assembly_html"
    }

    fn settings(&self) -> Schema {
        add_variant_settings(
            Schema::new()
                .field("file", SettingKind::Text, "Output HTML file name template")
                .field("columns", SettingKind::Any, "List of [header, template] BOM column pairs")
                .field("group_by", SettingKind::TextList, "Templates whose values group BOM rows")
                .field("skip", SettingKind::TextList, "Footprint attributes to omit from BOM")
                .field("sort", SettingKind::Text, "BOM row sort template")
                .field("refs_separator", SettingKind::Text, "Separator inside {refs}")
                .field("title", SettingKind::Text, "Document heading"),
        )
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let bom_settings = build_bom_settings(settings);
        let bom = build_rows_with_component_refs(snapshot, &bom_settings)?;
        let components = components_for_output(snapshot, settings)?;

        let title = settings
            .get_str("title")
            .map(|t| t.replace("{board}", &snapshot.name))
            .unwrap_or_else(|| format!("{} Assembly Guide", snapshot.name));

        let html = render_assembly_html(&snapshot.board, &title, &bom, &components);
        sink.push_text(bom.table.file, html);
        Ok(())
    }
}

fn build_bom_settings(settings: &Settings) -> Settings {
    let mut out = Settings::new();
    let file = settings
        .get_str("file")
        .unwrap_or("{board}-assembly.html");
    out.set("file", toml::Value::String(file.to_string()));

    if let Some(cols) = settings.get("columns") {
        out.set("columns", cols.clone());
    } else {
        out.set(
            "columns",
            toml::Value::Array(vec![
                toml::Value::Array(vec!["Qty".into(), "{qty}".into()]),
                toml::Value::Array(vec!["Refs".into(), "{refs}".into()]),
                toml::Value::Array(vec!["Value".into(), "{value}".into()]),
                toml::Value::Array(vec!["Footprint".into(), "{footprint_name}".into()]),
            ]),
        );
    }

    if let Some(group_by) = settings.get("group_by") {
        out.set("group_by", group_by.clone());
    } else {
        out.set(
            "group_by",
            toml::Value::Array(vec!["{value}".into(), "{footprint}".into()]),
        );
    }

    if let Some(skip) = settings.get("skip") {
        out.set("skip", skip.clone());
    }
    if let Some(sort) = settings.get("sort") {
        out.set("sort", sort.clone());
    }
    if let Some(sep) = settings.get("refs_separator") {
        out.set("refs_separator", sep.clone());
    }
    if let Some(v) = settings.get("variant") {
        out.set("variant", v.clone());
    }
    if let Some(nf) = settings.get("not_fitted") {
        out.set("not_fitted", nf.clone());
    }
    out
}

#[derive(Clone, Copy)]
enum Side {
    Front,
    Back,
}

impl Side {
    fn tag(self) -> &'static str {
        match self {
            Side::Front => "F",
            Side::Back => "B",
        }
    }

    fn copper_layer(self) -> LayerId {
        match self {
            Side::Front => LayerId::F_CU,
            Side::Back => LayerId::B_CU,
        }
    }

    fn silk_layer(self) -> LayerId {
        match self {
            Side::Front => LayerId::F_SILKS,
            Side::Back => LayerId::B_SILKS,
        }
    }

    fn fab_layer(self) -> LayerId {
        match self {
            Side::Front => LayerId::F_FAB,
            Side::Back => LayerId::B_FAB,
        }
    }

    fn crtyd_layer(self) -> LayerId {
        match self {
            Side::Front => LayerId::F_CRTYD,
            Side::Back => LayerId::B_CRTYD,
        }
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl Bounds {
    fn empty() -> Self {
        Self {
            min_x: f64::INFINITY,
            min_y: f64::INFINITY,
            max_x: f64::NEG_INFINITY,
            max_y: f64::NEG_INFINITY,
        }
    }

    fn include_mm(&mut self, x: f64, y: f64) {
        if x < self.min_x {
            self.min_x = x;
        }
        if y < self.min_y {
            self.min_y = y;
        }
        if x > self.max_x {
            self.max_x = x;
        }
        if y > self.max_y {
            self.max_y = y;
        }
    }

    fn include_point(&mut self, p: Point) {
        self.include_mm(nm_to_mm(p.x), nm_to_mm(p.y));
    }

    fn is_valid(&self) -> bool {
        self.min_x.is_finite()
            && self.min_y.is_finite()
            && self.max_x.is_finite()
            && self.max_y.is_finite()
    }

    fn map_x(&self, side: Side, x_mm: f64) -> f64 {
        match side {
            Side::Front => x_mm,
            Side::Back => (self.min_x + self.max_x) - x_mm,
        }
    }

    fn width(&self) -> f64 {
        (self.max_x - self.min_x).max(10.0)
    }

    fn height(&self) -> f64 {
        (self.max_y - self.min_y).max(10.0)
    }
}

struct CompMeta<'a> {
    svg_id: String,
    side: Side,
    component: &'a OutputComponent,
    bom_row_id: Option<String>,
}

fn nm_to_mm(nm: Nm) -> f64 {
    nm as f64 / 1_000_000.0
}

fn sanitize_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push_str("part");
    }
    out
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn render_assembly_html(
    board: &Board,
    title: &str,
    bom: &BomRowsWithRefs,
    components: &[OutputComponent],
) -> String {
    // Sort components deterministically by natural reference key.
    let mut sorted_comps: Vec<&OutputComponent> = components
        .iter()
        .filter(|c| !c.footprint.reference.is_empty() && !c.footprint.reference.starts_with('#'))
        .collect();
    sorted_comps.sort_by_key(|c| natural_key(&c.footprint.reference));

    // Map each reference to its BOM row ID (e.g. "bom-row-0").
    let mut ref_to_row_id: BTreeMap<String, String> = BTreeMap::new();
    for (row_idx, refs) in bom.row_refs.iter().enumerate() {
        let row_id = format!("bom-row-{row_idx}");
        for r in refs {
            ref_to_row_id.entry(r.clone()).or_insert_with(|| row_id.clone());
        }
    }

    // Assign unique SVG element IDs to every component and index them by reference.
    let mut used_ids: BTreeMap<String, usize> = BTreeMap::new();
    let mut ref_to_svg_ids: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut metas: Vec<CompMeta<'_>> = Vec::with_capacity(sorted_comps.len());

    for comp in &sorted_comps {
        let side = if comp.footprint.layer == LayerId::B_CU {
            Side::Back
        } else {
            Side::Front
        };
        let base_id = format!("comp-{}-{}", side.tag(), sanitize_id(&comp.footprint.reference));
        let count = used_ids.entry(base_id.clone()).or_insert(0);
        let svg_id = if *count == 0 {
            base_id
        } else {
            format!("{base_id}-{}", *count)
        };
        *count += 1;

        ref_to_svg_ids
            .entry(comp.footprint.reference.clone())
            .or_default()
            .push(svg_id.clone());

        let bom_row_id = ref_to_row_id.get(&comp.footprint.reference).cloned();
        metas.push(CompMeta {
            svg_id,
            side,
            component: comp,
            bom_row_id,
        });
    }

    let bounds = compute_board_bounds(board, &sorted_comps);
    let front_svg = render_board_svg(board, Side::Front, &bounds, &metas, &sorted_comps);
    let back_svg = render_board_svg(board, Side::Back, &bounds, &metas, &sorted_comps);

    let mut html = String::with_capacity(16 * 1024);
    html.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    let _ = writeln!(html, "<title>{}</title>", escape_html(title));
    html.push_str("<style>\n");
    html.push_str(ASSEMBLY_CSS);
    html.push_str("</style>\n</head>\n<body>\n");
    html.push_str("<header class=\"topbar\">\n");
    let _ = writeln!(html, "  <h1>{}</h1>", escape_html(title));
    html.push_str(
        "  <p id=\"selection-status\" class=\"status\" aria-live=\"polite\" \
         data-empty-text=\"Select a BOM row or board component (Enter/Space, Escape to clear).\">\
         Select a BOM row or board component (Enter/Space, Escape to clear).</p>\n",
    );
    html.push_str("</header>\n");
    html.push_str("<main class=\"workspace\">\n");

    // BOM panel
    html.push_str("  <section class=\"bom-panel\" aria-label=\"Bill of Materials\">\n");
    html.push_str("    <h2>Bill of Materials</h2>\n");
    html.push_str("    <div class=\"table-wrap\">\n");
    html.push_str("      <table class=\"bom-table\">\n        <thead>\n          <tr>\n");
    for h in &bom.table.headers {
        let _ = writeln!(html, "            <th scope=\"col\">{}</th>", escape_html(h));
    }
    html.push_str("          </tr>\n        </thead>\n        <tbody>\n");

    for (row_idx, (cells, refs)) in bom.table.rows.iter().zip(bom.row_refs.iter()).enumerate() {
        let row_id = format!("bom-row-{row_idx}");
        let mut target_ids: Vec<String> = Vec::new();
        for r in refs {
            if let Some(ids) = ref_to_svg_ids.get(r) {
                target_ids.extend(ids.iter().cloned());
            }
        }
        let targets_attr = target_ids.join(" ");
        let refs_attr = refs.join(",");
        let _ = writeln!(
            html,
            "          <tr id=\"{row_id}\" class=\"bom-row\" tabindex=\"0\" role=\"button\" \
             aria-pressed=\"false\" data-refs=\"{}\" data-targets=\"{}\">",
            escape_html(&refs_attr),
            escape_html(&targets_attr),
        );
        for cell in cells {
            let _ = writeln!(html, "            <td>{}</td>", escape_html(cell));
        }
        html.push_str("          </tr>\n");
    }

    html.push_str("        </tbody>\n      </table>\n    </div>\n  </section>\n");

    // Board drawings panel (Front + Back)
    html.push_str("  <section class=\"boards-panel\" aria-label=\"Board Views\">\n");
    html.push_str("    <div class=\"board-card\">\n      <h2>Front (Top)</h2>\n");
    html.push_str(&front_svg);
    html.push_str("    </div>\n");
    html.push_str("    <div class=\"board-card\">\n      <h2>Back (Bottom, mirrored)</h2>\n");
    html.push_str(&back_svg);
    html.push_str("    </div>\n");
    html.push_str("  </section>\n");

    html.push_str("</main>\n<script>\n");
    html.push_str(ASSEMBLY_JS);
    html.push_str("</script>\n</body>\n</html>\n");
    html
}

fn compute_board_bounds(board: &Board, components: &[&OutputComponent]) -> Bounds {
    let mut b = Bounds::empty();
    for g in board.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
        include_graphic_bounds(&mut b, g);
    }
    for fp in &board.footprints {
        for g in fp.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
            include_graphic_bounds(&mut b, g);
        }
    }
    if !b.is_valid() {
        for c in components {
            b.include_point(c.footprint.pos);
            for pad in &c.footprint.pads {
                let half_w = nm_to_mm(pad.size.0) * 0.5;
                let half_h = nm_to_mm(pad.size.1) * 0.5;
                let px = nm_to_mm(pad.pos.x);
                let py = nm_to_mm(pad.pos.y);
                b.include_mm(px - half_w, py - half_h);
                b.include_mm(px + half_w, py + half_h);
            }
            for g in &c.footprint.graphics {
                include_graphic_bounds(&mut b, g);
            }
        }
    }
    if !b.is_valid() {
        b = Bounds {
            min_x: 0.0,
            min_y: 0.0,
            max_x: 50.0,
            max_y: 50.0,
        };
    }
    b
}

fn include_graphic_bounds(b: &mut Bounds, g: &Graphic) {
    match &g.geom {
        GraphicGeom::Simple(shape) => match shape {
            Shape::Segment { a, b: end } => {
                b.include_point(*a);
                b.include_point(*end);
            }
            Shape::Rect { a, b: end } => {
                b.include_point(*a);
                b.include_point(*end);
            }
            Shape::Circle { center, radius } => {
                let cx = nm_to_mm(center.x);
                let cy = nm_to_mm(center.y);
                let r = nm_to_mm(*radius);
                b.include_mm(cx - r, cy - r);
                b.include_mm(cx + r, cy + r);
            }
            Shape::Arc { start, mid, end } => {
                for p in arc_points(*start, *mid, *end, ARC_ERR_NM) {
                    b.include_point(p);
                }
            }
        },
        GraphicGeom::Poly(pts) => {
            for p in pts {
                b.include_point(*p);
            }
        }
        GraphicGeom::Text { item, .. } => {
            b.include_point(item.at);
        }
    }
}

fn render_board_svg(
    board: &Board,
    side: Side,
    bounds: &Bounds,
    metas: &[CompMeta<'_>],
    all_components: &[&OutputComponent],
) -> String {
    let svg_id = match side {
        Side::Front => "board-front",
        Side::Back => "board-back",
    };
    let vx = bounds.min_x - SVG_MARGIN_MM;
    let vy = bounds.min_y - SVG_MARGIN_MM;
    let vw = bounds.width() + 2.0 * SVG_MARGIN_MM;
    let vh = bounds.height() + 2.0 * SVG_MARGIN_MM;

    let mut svg = String::with_capacity(4096);
    let _ = writeln!(
        svg,
        "<svg id=\"{svg_id}\" class=\"board-svg\" viewBox=\"{vx:.3} {vy:.3} {vw:.3} {vh:.3}\" \
         role=\"img\" aria-label=\"{} board view\">",
        match side {
            Side::Front => "Front",
            Side::Back => "Back",
        }
    );

    // 1. Board outline (Edge.Cuts)
    svg.push_str("  <g class=\"board-outline\">\n");
    for g in board.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
        push_graphic_svg(&mut svg, g, side, bounds, "outline-seg");
    }
    for fp in &board.footprints {
        for g in fp.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
            push_graphic_svg(&mut svg, g, side, bounds, "outline-seg");
        }
    }
    svg.push_str("  </g>\n");

    // 2. Board-level silkscreen
    let silk_layer = side.silk_layer();
    svg.push_str("  <g class=\"silk-board\">\n");
    for g in board.graphics.iter().filter(|g| g.layer == silk_layer) {
        push_graphic_svg(&mut svg, g, side, bounds, "silk");
    }
    svg.push_str("  </g>\n");

    // 3. Through-hole / opposite-side pads visible on this side (background)
    svg.push_str("  <g class=\"pads-bg\">\n");
    for comp in all_components {
        let comp_side = if comp.footprint.layer == LayerId::B_CU {
            Side::Back
        } else {
            Side::Front
        };
        if matches!((side, comp_side), (Side::Front, Side::Front) | (Side::Back, Side::Back)) {
            continue;
        }
        for pad in &comp.footprint.pads {
            if pad_visible_on_side(pad, side) {
                push_pad_svg(&mut svg, pad, side, bounds, "pad pad-bg");
            }
        }
    }
    svg.push_str("  </g>\n");

    // 4. Components mounted on this side (pads, silkscreen, component outline, halo, ref label)
    svg.push_str("  <g class=\"components\">\n");
    for meta in metas {
        if !matches!((side, meta.side), (Side::Front, Side::Front) | (Side::Back, Side::Back)) {
            continue;
        }
        let fp = &meta.component.footprint;
        let label = format!("{} ({})", fp.reference, fp.value);
        let row_attr = match &meta.bom_row_id {
            Some(row_id) => format!(" data-bom-row=\"{}\"", escape_html(row_id)),
            None => String::new(),
        };
        let dnp_class = if meta.component.fitted { "" } else { " comp-dnp" };
        let _ = writeln!(
            svg,
            "    <g id=\"{}\" class=\"comp{dnp_class}\" tabindex=\"0\" role=\"button\" \
             aria-pressed=\"false\" aria-label=\"{}\" data-ref=\"{}\"{row_attr}>",
            escape_html(&meta.svg_id),
            escape_html(&label),
            escape_html(&fp.reference),
        );

        // Component pads on this side
        for pad in &fp.pads {
            if pad_visible_on_side(pad, side) {
                push_pad_svg(&mut svg, pad, side, bounds, "pad");
            }
        }

        // Component silkscreen
        for g in fp.graphics.iter().filter(|g| g.layer == silk_layer) {
            push_graphic_svg(&mut svg, g, side, bounds, "silk");
        }

        // Component outline (Fab layer, or Courtyard, or fallback bounding box around pads)
        let fab_layer = side.fab_layer();
        let crtyd_layer = side.crtyd_layer();
        let mut drew_outline = false;
        for g in fp.graphics.iter().filter(|g| g.layer == fab_layer) {
            push_graphic_svg(&mut svg, g, side, bounds, "comp-outline");
            drew_outline = true;
        }
        if !drew_outline {
            for g in fp.graphics.iter().filter(|g| g.layer == crtyd_layer) {
                push_graphic_svg(&mut svg, g, side, bounds, "comp-outline");
                drew_outline = true;
            }
        }

        let comp_box = component_bbox_mm(fp, side, bounds);
        if !drew_outline {
            let _ = writeln!(
                svg,
                "      <rect class=\"comp-outline\" x=\"{:.3}\" y=\"{:.3}\" width=\"{:.3}\" height=\"{:.3}\" />",
                comp_box.min_x - FALLBACK_OUTLINE_PAD_MM,
                comp_box.min_y - FALLBACK_OUTLINE_PAD_MM,
                (comp_box.max_x - comp_box.min_x) + 2.0 * FALLBACK_OUTLINE_PAD_MM,
                (comp_box.max_y - comp_box.min_y) + 2.0 * FALLBACK_OUTLINE_PAD_MM,
            );
        }

        // Non-colour selection halo (dashed ring shown when .is-highlighted is active)
        let _ = writeln!(
            svg,
            "      <rect class=\"comp-halo\" x=\"{:.3}\" y=\"{:.3}\" width=\"{:.3}\" height=\"{:.3}\" />",
            comp_box.min_x - HALO_PAD_MM,
            comp_box.min_y - HALO_PAD_MM,
            (comp_box.max_x - comp_box.min_x) + 2.0 * HALO_PAD_MM,
            (comp_box.max_y - comp_box.min_y) + 2.0 * HALO_PAD_MM,
        );

        // Reference label at component origin
        let rx = bounds.map_x(side, nm_to_mm(fp.pos.x));
        let ry = nm_to_mm(fp.pos.y);
        let _ = writeln!(
            svg,
            "      <text class=\"comp-ref\" x=\"{rx:.3}\" y=\"{ry:.3}\">{}</text>",
            escape_html(&fp.reference),
        );

        svg.push_str("    </g>\n");
    }
    svg.push_str("  </g>\n</svg>\n");
    svg
}

fn pad_visible_on_side(pad: &Pad, side: Side) -> bool {
    matches!(pad.kind, PadKind::ThruHole | PadKind::NpThruHole)
        || pad.layers.contains(side.copper_layer())
}

fn component_bbox_mm(fp: &Footprint, side: Side, bounds: &Bounds) -> Bounds {
    let mut b = Bounds::empty();
    let px = bounds.map_x(side, nm_to_mm(fp.pos.x));
    let py = nm_to_mm(fp.pos.y);
    b.include_mm(px, py);

    for pad in &fp.pads {
        let cx = bounds.map_x(side, nm_to_mm(pad.pos.x));
        let cy = nm_to_mm(pad.pos.y);
        let hw = nm_to_mm(pad.size.0) * 0.5;
        let hh = nm_to_mm(pad.size.1) * 0.5;
        b.include_mm(cx - hw, cy - hh);
        b.include_mm(cx + hw, cy + hh);
    }
    for g in &fp.graphics {
        if g.layer == LayerId::EDGE_CUTS {
            continue;
        }
        let mut raw = Bounds::empty();
        include_graphic_bounds(&mut raw, g);
        if raw.is_valid() {
            b.include_mm(bounds.map_x(side, raw.min_x), raw.min_y);
            b.include_mm(bounds.map_x(side, raw.max_x), raw.max_y);
        }
    }
    b
}

fn push_graphic_svg(
    svg: &mut String,
    g: &Graphic,
    side: Side,
    bounds: &Bounds,
    class_name: &str,
) {
    let sw = nm_to_mm(g.width).max(0.1);
    let map_pt = |p: Point| (bounds.map_x(side, nm_to_mm(p.x)), nm_to_mm(p.y));

    match &g.geom {
        GraphicGeom::Simple(shape) => match shape {
            Shape::Segment { a, b } => {
                let (x1, y1) = map_pt(*a);
                let (x2, y2) = map_pt(*b);
                let _ = writeln!(
                    svg,
                    "      <line class=\"{class_name}\" x1=\"{x1:.3}\" y1=\"{y1:.3}\" \
                     x2=\"{x2:.3}\" y2=\"{y2:.3}\" stroke-width=\"{sw:.3}\" />"
                );
            }
            Shape::Rect { a, b } => {
                let (x1, y1) = map_pt(*a);
                let (x2, y2) = map_pt(*b);
                let x = x1.min(x2);
                let y = y1.min(y2);
                let w = (x1 - x2).abs();
                let h = (y1 - y2).abs();
                let fill_attr = if g.filled { " data-filled=\"true\"" } else { "" };
                let _ = writeln!(
                    svg,
                    "      <rect class=\"{class_name}\" x=\"{x:.3}\" y=\"{y:.3}\" \
                     width=\"{w:.3}\" height=\"{h:.3}\" stroke-width=\"{sw:.3}\"{fill_attr} />"
                );
            }
            Shape::Circle { center, radius } => {
                let (cx, cy) = map_pt(*center);
                let r = nm_to_mm(*radius);
                let _ = writeln!(
                    svg,
                    "      <circle class=\"{class_name}\" cx=\"{cx:.3}\" cy=\"{cy:.3}\" \
                     r=\"{r:.3}\" stroke-width=\"{sw:.3}\" />"
                );
            }
            Shape::Arc { start, mid, end } => {
                let pts = arc_points(*start, *mid, *end, ARC_ERR_NM);
                if pts.len() >= 2 {
                    let mut d = String::new();
                    for (i, p) in pts.iter().enumerate() {
                        let (x, y) = map_pt(*p);
                        let cmd = if i == 0 { 'M' } else { 'L' };
                        let _ = write!(d, "{cmd}{x:.3},{y:.3} ");
                    }
                    let _ = writeln!(
                        svg,
                        "      <path class=\"{class_name}\" d=\"{}\" stroke-width=\"{sw:.3}\" />",
                        d.trim_end()
                    );
                }
            }
        },
        GraphicGeom::Poly(pts) => {
            if pts.len() >= 2 {
                let coords: Vec<String> = pts
                    .iter()
                    .map(|p| {
                        let (x, y) = map_pt(*p);
                        format!("{x:.3},{y:.3}")
                    })
                    .collect();
                let tag = if g.filled { "polygon" } else { "polyline" };
                let _ = writeln!(
                    svg,
                    "      <{tag} class=\"{class_name}\" points=\"{}\" stroke-width=\"{sw:.3}\" />",
                    coords.join(" ")
                );
            }
        }
        GraphicGeom::Text { .. } => {}
    }
}

fn push_pad_svg(svg: &mut String, pad: &Pad, side: Side, bounds: &Bounds, class_name: &str) {
    let cx = bounds.map_x(side, nm_to_mm(pad.pos.x));
    let cy = nm_to_mm(pad.pos.y);
    let w = nm_to_mm(pad.size.0).max(0.05);
    let h = nm_to_mm(pad.size.1).max(0.05);
    let rot_deg = match side {
        Side::Front => -pad.angle,
        Side::Back => pad.angle,
    };
    let transform = if rot_deg.abs() > 0.01 {
        format!(" transform=\"rotate({rot_deg:.2} {cx:.3} {cy:.3})\"")
    } else {
        String::new()
    };

    match &pad.shape {
        PadShape::Circle => {
            let r = w * 0.5;
            let _ = writeln!(
                svg,
                "      <circle class=\"{class_name}\" cx=\"{cx:.3}\" cy=\"{cy:.3}\" r=\"{r:.3}\" />"
            );
        }
        PadShape::Oval => {
            let rx = w.min(h) * 0.5;
            let _ = writeln!(
                svg,
                "      <rect class=\"{class_name}\" x=\"{:.3}\" y=\"{:.3}\" \
                 width=\"{w:.3}\" height=\"{h:.3}\" rx=\"{rx:.3}\" ry=\"{rx:.3}\"{transform} />",
                cx - w * 0.5,
                cy - h * 0.5,
            );
        }
        PadShape::RoundRect { rratio } | PadShape::ChamferedRect { rratio, .. } => {
            let r = (w.min(h) * *rratio).max(0.0);
            let _ = writeln!(
                svg,
                "      <rect class=\"{class_name}\" x=\"{:.3}\" y=\"{:.3}\" \
                 width=\"{w:.3}\" height=\"{h:.3}\" rx=\"{r:.3}\" ry=\"{r:.3}\"{transform} />",
                cx - w * 0.5,
                cy - h * 0.5,
            );
        }
        PadShape::RoundRectAbs { radius } => {
            let r = nm_to_mm(*radius).min(w.min(h) * 0.5);
            let _ = writeln!(
                svg,
                "      <rect class=\"{class_name}\" x=\"{:.3}\" y=\"{:.3}\" \
                 width=\"{w:.3}\" height=\"{h:.3}\" rx=\"{r:.3}\" ry=\"{r:.3}\"{transform} />",
                cx - w * 0.5,
                cy - h * 0.5,
            );
        }
        PadShape::Rect | PadShape::Trapezoid { .. } | PadShape::Custom { .. } => {
            let _ = writeln!(
                svg,
                "      <rect class=\"{class_name}\" x=\"{:.3}\" y=\"{:.3}\" \
                 width=\"{w:.3}\" height=\"{h:.3}\"{transform} />",
                cx - w * 0.5,
                cy - h * 0.5,
            );
        }
    }

    if let Some(drill) = &pad.drill {
        let dr = (nm_to_mm(drill.size.0) * 0.5).max(0.05);
        let _ = writeln!(
            svg,
            "      <circle class=\"pad-drill\" cx=\"{cx:.3}\" cy=\"{cy:.3}\" r=\"{dr:.3}\" />"
        );
    }
}

const ASSEMBLY_CSS: &str = r#"* { box-sizing: border-box; }
body {
  margin: 0;
  font-family: system-ui, -apple-system, sans-serif;
  color: #0f172a;
  background: #f8fafc;
}
.topbar {
  padding: 0.75rem 1.25rem;
  border-bottom: 1px solid #cbd5e1;
  background: #ffffff;
}
.topbar h1 { margin: 0 0 0.25rem 0; font-size: 1.25rem; }
.status { margin: 0; font-size: 0.9rem; color: #334155; }
.workspace {
  display: grid;
  grid-template-columns: minmax(320px, 1fr) minmax(420px, 1.4fr);
  gap: 1rem;
  padding: 1rem 1.25rem;
}
@media (max-width: 900px) {
  .workspace { grid-template-columns: 1fr; }
}
.bom-panel, .board-card {
  background: #ffffff;
  border: 1px solid #cbd5e1;
  border-radius: 6px;
  padding: 0.75rem;
}
.bom-panel h2, .board-card h2 {
  margin: 0 0 0.5rem 0;
  font-size: 1rem;
}
.boards-panel {
  display: flex;
  flex-direction: column;
  gap: 1rem;
}
.table-wrap {
  max-height: 78vh;
  overflow: auto;
}
.bom-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 0.875rem;
}
.bom-table th, .bom-table td {
  text-align: left;
  padding: 0.4rem 0.5rem;
  border-bottom: 1px solid #e2e8f0;
}
.bom-table th {
  position: sticky;
  top: 0;
  background: #f1f5f9;
}
.bom-row {
  cursor: pointer;
}
.bom-row:hover {
  background: #f1f5f9;
}
.bom-row:focus-visible {
  outline: 2px solid #1d4ed8;
  outline-offset: -2px;
}
.bom-row.is-highlighted {
  background: #fef3c7;
  font-weight: 700;
  border-left: 6px solid #b45309;
  outline: 2px solid #0f172a;
  outline-offset: -2px;
}
.bom-row.is-highlighted td:first-child::before {
  content: "\25B6  ";
}
.board-svg {
  width: 100%;
  height: auto;
  display: block;
  background: #f8fafc;
  border: 1px solid #e2e8f0;
}
.outline-seg {
  fill: none;
  stroke: #0f172a;
  stroke-linecap: round;
  stroke-linejoin: round;
}
.silk {
  fill: none;
  stroke: #64748b;
  stroke-linecap: round;
  stroke-linejoin: round;
}
.pad {
  fill: #94a3b8;
  stroke: #475569;
  stroke-width: 0.05;
}
.pad-bg {
  fill: #cbd5e1;
  stroke: #94a3b8;
  opacity: 0.65;
}
.pad-drill {
  fill: #f8fafc;
  stroke: #334155;
  stroke-width: 0.04;
}
.comp {
  cursor: pointer;
}
.comp:focus-visible {
  outline: none;
}
.comp:focus-visible .comp-halo {
  display: block;
  stroke: #1d4ed8;
  stroke-dasharray: 0.4 0.3;
}
.comp-outline {
  fill: none;
  stroke: #334155;
  stroke-width: 0.14;
}
.comp-dnp .comp-outline {
  stroke-dasharray: 0.35 0.25;
}
.comp-halo {
  display: none;
  fill: none;
  stroke: #b45309;
  stroke-width: 0.32;
  stroke-dasharray: 0.6 0.3;
}
.comp-ref {
  font-size: 1.1px;
  font-family: monospace;
  fill: #1e293b;
  text-anchor: middle;
  dominant-baseline: central;
  pointer-events: none;
}
.comp.is-highlighted .comp-halo {
  display: block;
}
.comp.is-highlighted .comp-outline {
  stroke: #b45309;
  stroke-width: 0.32;
}
.comp.is-highlighted .pad {
  fill: #f59e0b;
  stroke: #78350f;
}
.comp.is-highlighted .comp-ref {
  font-weight: 700;
  fill: #0f172a;
}
"#;
