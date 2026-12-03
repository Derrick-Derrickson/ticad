//! Reference designators on the silkscreen: move, hide, show, and place them automatically
//! beside their parts, clear of pads, other text and the board edge.

use crate::{Engine, EngineError, R};
use ticad_core::Op;
use ticad_model::annot::vars::resolved_graphic;
use ticad_model::*;
use ticad_sexpr::Sexpr;

fn at(s: &str) -> Sexpr {
    Sexpr::Atom(s.to_owned())
}
fn num(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

/// What to do with one footprint's reference text.
#[derive(Clone, Debug, Default)]
pub struct RefEdit {
    /// New centre, absolute board mm.
    pub pos: Option<(f64, f64)>,
    /// New text angle (degrees, absolute).
    pub angle: Option<f64>,
    pub hidden: Option<bool>,
}

/// Edit the Reference property (or legacy `fp_text reference`) of a footprint node.
fn edit_ref_node(node: &mut Sexpr, f: &Footprint, e: &RefEdit) {
    let Some(list) = node.as_list_mut() else { return };
    let Some(p) = list.iter_mut().find(|x| (x.is("property") && x.arg(0).and_then(|a| a.as_str()) == Some("Reference")) || (x.is("fp_text") && x.arg(0).and_then(|a| a.as_str()) == Some("reference"))) else {
        return;
    };
    let legacy = p.is("fp_text");
    let pl = p.as_list_mut().unwrap();
    if e.pos.is_some() || e.angle.is_some() {
        let old_angle = pl.iter().find(|x| x.is("at")).and_then(|a| a.arg(2)).and_then(|a| a.as_f64()).unwrap_or(0.0);
        let (lx, ly) = match e.pos {
            Some((x, y)) => {
                // Stored relative to the footprint, in its rotated frame.
                let d = Point::mm(x, y) - f.pos;
                let r = d.rotated(-f.angle);
                (to_mm(r.x), to_mm(r.y))
            }
            None => {
                let a = pl.iter().find(|x| x.is("at"));
                (a.and_then(|a| a.arg(0)).and_then(|v| v.as_f64()).unwrap_or(0.0), a.and_then(|a| a.arg(1)).and_then(|v| v.as_f64()).unwrap_or(0.0))
            }
        };
        let ang = e.angle.unwrap_or(old_angle);
        let node = Sexpr::List(vec![at("at"), at(&num(lx)), at(&num(ly)), at(&num(ang))]);
        match pl.iter_mut().find(|x| x.is("at")) {
            Some(a) => *a = node,
            None => pl.insert(3.min(pl.len()), node),
        }
    }
    if let Some(h) = e.hidden {
        if legacy {
            pl.retain(|x| !matches!(x, Sexpr::Atom(a) if a == "hide"));
            if let Some(eff) = pl.iter_mut().find(|x| x.is("effects")).and_then(|x| x.as_list_mut()) {
                eff.retain(|x| !matches!(x, Sexpr::Atom(a) if a == "hide") && !x.is("hide"));
            }
            if h {
                pl.push(at("hide"));
            }
        } else {
            pl.retain(|x| !x.is("hide"));
            if let Some(eff) = pl.iter_mut().find(|x| x.is("effects")).and_then(|x| x.as_list_mut()) {
                eff.retain(|x| !matches!(x, Sexpr::Atom(a) if a == "hide") && !x.is("hide"));
            }
            if h {
                let pos = pl.iter().position(|x| x.is("uuid") || x.is("effects")).unwrap_or(pl.len());
                pl.insert(pos, Sexpr::List(vec![at("hide"), at("yes")]));
            }
        }
    }
}

/// True if `g` is the footprint's silkscreen reference text: a text on `F.SilkS`/`B.SilkS`
/// (or non-fabrication layer) whose resolved string is the reference, so `${REFERENCE}` counts
/// as well as the literal designator, while assembly designators on `F.Fab`/`B.Fab` do not.
fn is_ref_text(b: &Board, f: &Footprint, g: &Graphic) -> bool {
    !matches!(g.layer, LayerId::F_FAB | LayerId::B_FAB)
        && matches!(&resolved_graphic(b, Some(f), g).geom, GraphicGeom::Text { item, .. } if item.text == f.reference)
}

/// Size (w, h in nm) and font of a footprint's reference text.
fn ref_box(b: &Board, f: &Footprint) -> (Nm, Nm) {
    // The visible reference is a Text graphic; hidden ones fall back to a 1 mm font.
    let (size, thick) = f
        .graphics
        .iter()
        .find_map(|g| {
            let r = resolved_graphic(b, Some(f), g);
            match &r.geom {
                GraphicGeom::Text { item, .. } if item.text == f.reference => Some((item.size, item.thickness)),
                _ => None,
            }
        })
        .unwrap_or(((1_000_000, 1_000_000), 150_000));
    let reference = ticad_model::annot::TextItem { text: f.reference.clone(), size, thickness: thick, ..Default::default() };
    let c: Vec<Point> = reference.layout(Point::ZERO, 0.0).strokes.into_iter().flatten().collect();
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for p in c {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    (x1 - x0, y1 - y0)
}

impl Engine {
    fn edit_refs(&mut self, edits: &[(String, RefEdit)]) -> R<()> {
        let b = self.board()?.clone();
        let s = self.s_mut()?;
        let numbers = s.legacy_nets();
        let mut tree = s.current_tree();
        let mut ops = Vec::new();
        if let Some(list) = tree.as_list_mut() {
            for n in list.iter_mut().filter(|x| x.is("footprint")) {
                let Some(u) = n.child_str("uuid").map(str::to_owned) else { continue };
                let Some(f) = b.footprints.iter().find(|f| f.uuid == u) else { continue };
                if let Some((_, e)) = edits.iter().find(|(r, _)| *r == f.reference) {
                    edit_ref_node(n, f, e);
                    let mut item = s.item_from_node(n, &numbers).ok_or_else(|| EngineError(format!("{}: cannot read the footprint back", f.reference)))?;
                    if let Item::Footprint(ref mut fp) = item {
                        let mut orig = f.clone();
                        crate::component_text::record_lib_defaults(&mut orig);
                        for rec in orig.fields.into_iter().filter(|fl| fl.name.starts_with("ticad_lib:")) {
                            if !fp.fields.iter().any(|fl| fl.name == rec.name) {
                                fp.fields.push(rec);
                            }
                        }
                    }
                    ops.push(Op::Replace(item));
                }
            }
        }
        s.apply(ops).map_err(|e| EngineError(e.0))?;
        self.scene = None;
        self.route = None;
        self.invalidate_drc();
        Ok(())
    }

    /// Move, rotate, hide or show one footprint's reference designator.
    pub fn set_ref(&mut self, reference: &str, e: RefEdit) -> R<String> {
        if self.board()?.footprints.iter().all(|f| f.reference != reference) {
            return Err(EngineError(format!("no footprint {reference}")));
        }
        self.edit_refs(&[(reference.to_owned(), e.clone())])?;
        Ok(format!(
            "{reference}: reference {}{}{} (one undo step)",
            e.pos.map(|(x, y)| format!("at {x},{y} ")).unwrap_or_default(),
            e.angle.map(|a| format!("r{a} ")).unwrap_or_default(),
            match e.hidden {
                Some(true) => "hidden",
                Some(false) => "shown",
                None => "",
            }
        ))
    }

    /// Put every visible reference beside its part (outside the courtyard), clear of pads,
    /// other references and footprint silk, inside the board outline; hide those with no room
    /// (if `hide`), else leave them where they are.
    pub fn refs_auto(&mut self, hide: bool) -> R<String> {
        let b = self.board()?;
        let bodies = ticad_route::board_bodies(b);
        let edge_margin = 300_000;
        // Obstacles: pads (with a mask margin) and footprint silk other than references.
        let mut obstacles: Vec<Rect> = Vec::new();
        for f in &b.footprints {
            for p in &f.pads {
                obstacles.push(ticad_model::geom::pad_bbox(p).inflate(150_000));
            }
            for g in &f.graphics {
                if (g.layer == LayerId::F_SILKS || g.layer == LayerId::B_SILKS) && !is_ref_text(b, f, g) {
                    obstacles.push(ticad_model::geom::graphic_bbox(&resolved_graphic(b, Some(f), g)).inflate(100_000));
                }
            }
        }
        let inside = |r: &Rect| {
            if bodies.is_empty() {
                return true;
            }
            let g = r.inflate(edge_margin);
            [r.min, r.max, Point::new(r.min.x, r.max.y), Point::new(r.max.x, r.min.y)]
                .iter()
                .all(|p| ticad_geom::contour::pt_in_bodies(ticad_geom::P::from(*p), &bodies))
                && [g.min, g.max, Point::new(g.min.x, g.max.y), Point::new(g.max.x, g.min.y)]
                    .iter()
                    .all(|p| ticad_geom::contour::pt_in_bodies(ticad_geom::P::from(*p), &bodies))
        };
        let mut placed: Vec<Rect> = Vec::new();
        let mut edits: Vec<(String, RefEdit)> = Vec::new();
        let mut hidden: Vec<String> = Vec::new();
        // Big parts first: they have the most room around them.
        let mut order: Vec<&Footprint> = b.footprints.iter().filter(|f| !f.reference.is_empty() && !f.reference.starts_with('#')).collect();
        order.sort_by_key(|f| std::cmp::Reverse(crate::courtyard(f).width() * crate::courtyard(f).height()));
        for f in order {
            let visible = f.graphics.iter().any(|g| is_ref_text(b, f, g));
            if !visible {
                continue;
            }
            let mut c = crate::courtyard(f);
            if c.is_empty() {
                c = f.pads.iter().fold(Rect::EMPTY, |r, p| r.union(&ticad_model::geom::pad_bbox(p)));
            }
            let (w, h) = ref_box(b, f);
            let gap = 200_000;
            let cx = (c.min.x + c.max.x) / 2;
            let cy = (c.min.y + c.max.y) / 2;
            // Candidate centres: above, below, right, left, then the four corners.
            let cands = [
                (cx, c.min.y - gap - h / 2),
                (cx, c.max.y + gap + h / 2),
                (c.max.x + gap + w / 2, cy),
                (c.min.x - gap - w / 2, cy),
                (c.max.x + gap + w / 2, c.min.y - gap - h / 2),
                (c.min.x - gap - w / 2, c.min.y - gap - h / 2),
                (c.max.x + gap + w / 2, c.max.y + gap + h / 2),
                (c.min.x - gap - w / 2, c.max.y + gap + h / 2),
            ];
            let mut chosen = None;
            for (x, y) in cands {
                let r = Rect::from_points(Point::new(x - w / 2, y - h / 2), Point::new(x + w / 2, y + h / 2));
                if inside(&r) && !obstacles.iter().any(|o| o.intersects(&r)) && !placed.iter().any(|o| o.intersects(&r.inflate(150_000))) {
                    chosen = Some((x, y, r));
                    break;
                }
            }
            match chosen {
                Some((x, y, r)) => {
                    placed.push(r);
                    edits.push((f.reference.clone(), RefEdit { pos: Some((to_mm(x), to_mm(y))), angle: Some(0.0), hidden: None }));
                }
                None if hide => {
                    hidden.push(f.reference.clone());
                    edits.push((f.reference.clone(), RefEdit { hidden: Some(true), ..Default::default() }));
                }
                None => hidden.push(f.reference.clone()),
            }
        }
        let moved = edits.iter().filter(|(_, e)| e.pos.is_some()).count();
        self.edit_refs(&edits)?;
        let mut o = format!("references: {moved} placed beside their parts");
        if !hidden.is_empty() {
            o.push_str(&format!("; no clear spot for {} ({}): {}", hidden.len(), if hide { "hidden" } else { "left where they were" }, hidden.join(" ")));
        }
        o.push_str(" (one undo step)");
        Ok(o)
    }
}
