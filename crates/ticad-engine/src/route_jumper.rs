//! Subnet jumper insertion (REQ_RTE_036, ARCH_ROUTE_003): the engine side of
//! `ticad_route::jumper`.
//!
//! `route.jumper` puts a jumper at the head of the active route: one pad on the head, the other
//! towards the connection's target (or a given place). The route so far and the jumper are one
//! commit, and a new route begins on the jumper's other pad, on the same net and layer. The
//! jumper's pad group joins the two subnets. With the route option `allow_jumpers`, `route.auto`
//! that finds no path plans one over a jumper instead.

use std::path::PathBuf;

use ticad_core::Op;
use ticad_model::{Board, Footprint, Item, LayerSet, Nm, Point};
use ticad_route::jumper::{self, fit, jumper_pads, wire_jumper};

use crate::{parse_xy, Engine, EngineError, Reply, R};

/// Wire jumper pad diameter and drill.
const WIRE_PAD: Nm = 1_600_000;
const WIRE_DRILL: Nm = 800_000;

/// The default wire jumper span: 5.08 mm.
pub const DEFAULT_SPAN: Nm = 5_080_000;

/// The next free `JPn` reference.
fn next_reference(b: &Board) -> String {
    (1..).map(|n| format!("JP{n}")).find(|r| b.footprint(r).is_none()).expect("a free reference")
}

impl Engine {
    /// The jumper footprint for `footprint` (`Lib:Name`, which must have a jumper pad group), or
    /// the board-only wire jumper of span `span`.
    fn jumper_footprint(&self, footprint: Option<&str>, span: Nm) -> R<Footprint> {
        let Some(id) = footprint.filter(|s| !s.is_empty()) else {
            return Ok(wire_jumper(self.board()?, span, WIRE_PAD, WIRE_DRILL));
        };
        let board = self.board_path();
        let libs = crate::structure::FootprintLibs::new(&[], board.as_deref());
        let path: PathBuf = libs.find(id).map_err(|tried| EngineError(format!("no footprint {id} in the libraries ({} places searched)", tried.len())))?;
        let src = std::fs::read_to_string(&path).map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
        let mut f = jumper::read_for_board(self.board()?, &src).map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
        if jumper_pads(&f).is_none() {
            return Err(EngineError(format!("{id} has no jumper pad group: a jumper must join two of its pads")));
        }
        f.lib_id = id.to_owned();
        Ok(f)
    }

    /// Where the active route is heading: the nearest unrouted pad end of its net.
    fn jumper_toward(&self) -> R<Point> {
        let r = self.route.as_ref().ok_or_else(|| EngineError("no active route (route.begin first)".into()))?;
        let conn = self.connectivity()?;
        conn.ratsnest
            .iter()
            .filter(|e| e.net == r.net)
            .flat_map(|e| [e.a, e.b])
            .filter(|p| *p != r.start && *p != r.head)
            .min_by(|a, b| a.dist(r.head).total_cmp(&b.dist(r.head)))
            .ok_or_else(|| EngineError("the route's net has no unrouted connection to point the jumper at: give to=".into()))
    }

    /// Place the jumper `f` (already fitted, its first pad on the head) and go on from its other
    /// pad `pb`: the pending route and the jumper are one commit, and a new route begins on `pb`.
    fn place_jumper(&mut self, f: Footprint, pb: Point) -> R<String> {
        let r = self.route.take().ok_or_else(|| EngineError("no active route (route.begin first)".into()))?;
        let reference = f.reference.clone();
        let (_, pad_b) = jumper_pads(&f).expect("a fitted jumper has a group");
        let (layer, width) = (r.layer, r.width);
        let net = self.board()?.net_name(r.net).to_owned();
        let mut ops = if r.pending_len() > 0 { r.commit_ops() } else { Vec::new() };
        ops.push(Op::Add(Item::Footprint(f)));
        if let Err(e) = self.apply(ops) {
            self.route = Some(r);
            return Err(e);
        }
        self.clear_tool_state_in_journal();
        let from = format!("{reference}.{pad_b}");
        self.route_begin(&from, Some(&layer.to_string()), Some(width as f64 / 1e6), Some(&net))?;
        Ok(format!("jumper {reference} placed over the obstacle; the route goes on from {from} ({:.3},{:.3} mm) on [{net}]", pb.x as f64 / 1e6, pb.y as f64 / 1e6))
    }

    /// `route.jumper`: put a jumper at the head of the active route, pointing at `to` (a pad or
    /// `x,y`; by default the nearest unrouted pad of the net), and continue from its other pad.
    pub fn route_jumper(&mut self, footprint: Option<&str>, to: Option<&str>, span_mm: Option<f64>) -> R<Reply> {
        let r = self.route.as_ref().ok_or_else(|| EngineError("no active route (route.begin first)".into()))?;
        let (head, net, clearance) = (r.head, r.net, r.clearance);
        let toward = match to.filter(|s| !s.is_empty()) {
            None => self.jumper_toward()?,
            Some(t) => {
                if let Some((x, y)) = parse_xy(t) {
                    Point::mm(x, y)
                } else {
                    let b = self.board()?;
                    let (fi, pi) = b.find_pad(t.trim_start_matches('@')).ok_or_else(|| EngineError(format!("no pad '{t}'")))?;
                    b.footprints[fi].pads[pi].pos
                }
            }
        };
        let span = span_mm.map(ticad_model::units::mm_f64).unwrap_or(DEFAULT_SPAN);
        let f = self.jumper_footprint(footprint, span)?;
        let b = self.board()?;
        let reference = next_reference(b);
        let (f, pb) = fit(&f, &reference, net, head, toward).ok_or_else(|| EngineError("the jumper cannot point at its own position: give to=".into()))?;
        let ix = self.item_index()?;
        let b = self.board()?;
        if !jumper::clear(b, ix.copper(), &f, clearance) {
            return Err(EngineError(format!(
                "a jumper at {:.3},{:.3} mm would be too close to other copper or off the board: move the head, or give another to= or span=",
                head.x as f64 / 1e6,
                head.y as f64 / 1e6
            )));
        }
        let m = self.place_jumper(f, pb)?;
        Ok(Reply::text(m))
    }

    /// With `allow_jumpers`: complete the active route to `target` over one jumper, after a
    /// direct path failed with `failed`.
    pub(crate) fn route_auto_jumper(&mut self, target: &str, failed: Reply) -> R<Reply> {
        let b = self.board()?.clone();
        let (pt, layers) = if let Some((x, y)) = parse_xy(target) {
            let l = self.route.as_ref().map(|r| r.layer).unwrap_or(ticad_model::LayerId::F_CU);
            (Point::mm(x, y), LayerSet::single(l))
        } else if let Some((fi, pi)) = b.find_pad(target.trim_start_matches('@')) {
            let p = &b.footprints[fi].pads[pi];
            (p.pos, p.layers.copper())
        } else {
            return Ok(failed);
        };
        let ix = self.item_index()?;
        let Some(r) = self.route.as_ref() else { return Ok(failed) };
        let o = ticad_route::auto::AutoOptions { layers: self.auto_layers.clone(), ..Default::default() };
        let reference = next_reference(&b);
        let make = |span: Nm| Some(wire_jumper(&b, span, WIRE_PAD, WIRE_DRILL));
        let Some(plan) = jumper::plan(&b, ix.copper(), r, pt, layers, &o, &make, &jumper::SPANS, &reference, jumper::JUMPER_COST, 48) else {
            return Ok(Reply { text: format!("{}; no jumper placement completes it either", failed.text), ..failed });
        };
        let a = plan.a;
        let leg1 = self.route_auto(&format!("{},{}", a.x as f64 / 1e6, a.y as f64 / 1e6))?;
        if leg1.is_error {
            return Ok(Reply { text: format!("{}; the path to a jumper at {a} failed: {}", failed.text, leg1.text), ..failed });
        }
        let placed = self.place_jumper(plan.jumper, plan.b)?;
        let leg2 = self.route_auto(target)?;
        Ok(Reply { text: format!("{placed}\n{}", leg2.text), ..leg2 })
    }
}
