//! The ticad engine: one object that owns a board session, the GPU renderer and the active
//! route, and exposes every capability as plain methods returning compact text (+ images).
//! MCP, the streaming DSL harness and the UI are thin front-ends over this.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use ticad_core::{Op, Session};
use ticad_geom::prim::P;
use ticad_geom::{ItemRef, Prim};
use ticad_model::*;
use ticad_render::{overlay, Gpu, GpuScene, LayerFilter, Scene, TokenModel, View, ViewRequest};
use ticad_route::{Outcome, Route, Start};

#[derive(Debug, Clone)]
pub struct EngineError(pub String);
impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for EngineError {}

pub type R<T> = Result<T, EngineError>;

fn err<T>(s: impl Into<String>) -> R<T> {
    Err(EngineError(s.into()))
}

/// A tool result: text plus optional PNG.
#[derive(Clone, Default)]
pub struct Reply {
    pub text: String,
    pub png: Option<Vec<u8>>,
    pub is_error: bool,
}

impl Reply {
    pub fn text(s: impl Into<String>) -> Reply {
        Reply { text: s.into(), png: None, is_error: false }
    }
    pub fn error(s: impl Into<String>) -> Reply {
        Reply { text: s.into(), png: None, is_error: true }
    }
}

/// Image policy for route steps.
#[derive(Clone, Copy, Debug)]
pub struct RouteImage {
    pub tokens: u32,
    pub size_mm: f64,
    pub enabled: bool,
}

impl Default for RouteImage {
    fn default() -> Self {
        RouteImage { tokens: 192, size_mm: 6.0, enabled: true }
    }
}

pub struct Engine {
    pub session: Option<Session>,
    gpu: Option<Gpu>,
    scene: Option<(u64, Arc<GpuScene>)>,
    pub route: Option<Route>,
    pub tokens: TokenModel,
    pub route_image: RouteImage,
    /// Last resolved view (for coordinate conversion of follow-ups).
    pub last_view: Option<View>,
    /// GPU compute for DRC (`TICAD_DRC=gpu|both`), created on first use.
    broadphase: Option<Arc<ticad_gpu::CapsuleBroadphase>>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

pub fn mm(nm: Nm) -> String {
    fmt_mm(nm)
}

fn parse_layer(s: &str) -> R<LayerId> {
    let s2 = match s.to_ascii_lowercase().as_str() {
        "f" | "top" | "f.cu" | "l1" => "F.Cu".to_string(),
        "b" | "bot" | "bottom" | "b.cu" => "B.Cu".to_string(),
        _ => s.to_string(),
    };
    LayerId::from_name(&s2).ok_or_else(|| EngineError(format!("unknown layer '{s}'")))
}

impl Engine {
    pub fn new() -> Engine {
        Engine { session: None, gpu: None, scene: None, route: None, tokens: TokenModel::default(), route_image: RouteImage::default(), last_view: None, broadphase: None }
    }

    pub fn s(&self) -> R<&Session> {
        self.session.as_ref().ok_or_else(|| EngineError("no board open (use board_open)".into()))
    }
    pub fn s_mut(&mut self) -> R<&mut Session> {
        self.session.as_mut().ok_or_else(|| EngineError("no board open (use board_open)".into()))
    }
    pub fn board(&self) -> R<&Board> {
        Ok(&self.s()?.board)
    }

    /// Resolve a layer name, mapping "L1".."Ln" to the copper stack.
    pub fn layer(&self, s: &str) -> R<LayerId> {
        if let Some(n) = s.strip_prefix(['L', 'l']).and_then(|n| n.parse::<usize>().ok()) {
            let st = self.board()?.copper_stack();
            return st.get(n.wrapping_sub(1)).copied().ok_or_else(|| EngineError(format!("board has {} copper layers", st.len())));
        }
        parse_layer(s)
    }

    // ------------------------------------------------------------------ board
    pub fn open(&mut self, path: &Path) -> R<String> {
        let s = Session::open(path).map_err(|e| EngineError(e.0))?;
        self.session = Some(s);
        self.scene = None;
        self.route = None;
        self.info()
    }

    pub fn save(&mut self, path: Option<&Path>) -> R<String> {
        let p = self.s_mut()?.save(path).map_err(|e| EngineError(e.0))?;
        Ok(format!("saved {}", p.display()))
    }

    pub fn info(&self) -> R<String> {
        let s = self.s()?;
        let b = &s.board;
        let bb = b.bbox();
        let pads: usize = b.footprints.iter().map(|f| f.pads.len()).sum();
        let mut o = String::new();
        let _ = writeln!(o, "board: {}", s.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default());
        let _ = writeln!(
            o,
            "outline: x {}..{} y {}..{} mm ({} x {} mm); +x right, +y DOWN",
            mm(bb.min.x),
            mm(bb.max.x),
            mm(bb.min.y),
            mm(bb.max.y),
            mm(bb.width()),
            mm(bb.height())
        );
        let stack: Vec<String> = b.copper_stack().iter().enumerate().map(|(i, l)| format!("L{}={}", i + 1, l)).collect();
        let _ = writeln!(o, "copper: {}", stack.join(" "));
        let _ = writeln!(o, "counts: {} footprints, {} pads, {} nets, {} tracks, {} vias, {} zones", b.footprints.len(), pads, b.nets.len() - 1, b.tracks.len(), b.vias.len(), b.zones.len());
        let r = &b.rules;
        let _ = writeln!(
            o,
            "rules: clearance {} track {} via {}/{} | min: track {} edge-clearance {} hole-to-hole {}",
            mm(r.clearance),
            mm(r.track_width),
            mm(r.via_size),
            mm(r.via_drill),
            mm(r.min_track_width),
            mm(r.min_copper_edge_clearance),
            mm(r.min_hole_to_hole)
        );
        for c in &r.netclasses {
            let _ = writeln!(o, "  netclass {}: clearance {} track {} via {}/{} patterns {:?}", c.name, mm(c.clearance), mm(c.track_width), mm(c.via_diameter), mm(c.via_drill), c.patterns);
        }
        let rn = ticad_conn::ratsnest(b);
        let _ = writeln!(o, "unrouted connections: {}", rn.len());
        Ok(o)
    }

    // ------------------------------------------------------------------ queries
    pub fn footprints(&self, filter: Option<&str>, limit: usize) -> R<String> {
        let b = self.board()?;
        let mut o = String::new();
        let mut n = 0;
        for f in &b.footprints {
            if let Some(q) = filter {
                if !f.reference.contains(q) && !f.value.contains(q) && !f.lib_id.contains(q) {
                    continue;
                }
            }
            n += 1;
            if n > limit {
                continue;
            }
            let _ = writeln!(o, "{} {} @{} r{} {}{} pads:{} {}", f.reference, f.value, f.pos, f.angle, if f.layer == LayerId::B_CU { "bottom" } else { "top" }, if f.locked { " locked" } else { "" }, f.pads.len(), f.lib_id);
        }
        if n > limit {
            let _ = writeln!(o, "... {} more (raise limit or filter)", n - limit);
        }
        Ok(o)
    }

    pub fn footprint(&self, reference: &str) -> R<String> {
        let b = self.board()?;
        let f = b.footprint(reference).ok_or_else(|| EngineError(format!("no footprint {reference}")))?;
        let mut o = format!("{} {} @{} r{} on {} {}\n", f.reference, f.value, f.pos, f.angle, f.layer, f.lib_id);
        for p in &f.pads {
            let _ = writeln!(
                o,
                "  {}.{} @{} {:?} {}x{} {} net={}",
                f.reference,
                p.number,
                p.pos,
                p.kind,
                mm(p.size.0),
                mm(p.size.1),
                p.layers.copper().iter().map(|l| l.name()).collect::<Vec<_>>().join("+"),
                b.net_name(p.net)
            );
        }
        Ok(o)
    }

    pub fn net(&self, name: &str) -> R<String> {
        let b = self.board()?;
        let id = b.net(name).ok_or_else(|| EngineError(format!("no net '{name}'")))?;
        let mut o = format!("net {name}: class {} clearance {} width {}\n", b.netclass_for(id).map_or("Default", |c| c.name.as_str()), mm(b.net_clearance(id)), mm(b.net_track_width(id)));
        let pads: Vec<String> = b.footprints.iter().flat_map(|f| f.pads.iter().filter(|p| p.net == id).map(move |p| format!("{}.{}@{}", f.reference, p.number, p.pos))).collect();
        let _ = writeln!(o, "pads ({}): {}", pads.len(), pads.join(" "));
        let tracks = b.tracks.iter().filter(|t| t.net == id).count();
        let vias = b.vias.iter().filter(|v| v.net == id).count();
        let _ = writeln!(o, "tracks: {tracks}, vias: {vias}");
        let rn: Vec<_> = ticad_conn::ratsnest(b).into_iter().filter(|e| e.net == id).collect();
        let _ = writeln!(o, "unrouted: {}", rn.len());
        for e in rn {
            let _ = writeln!(o, "  {} -> {} ({:.2} mm)", self.anchor_name(b, e.a_item, e.a), self.anchor_name(b, e.b_item, e.b), e.length / 1e6);
        }
        Ok(o)
    }

    fn anchor_name(&self, b: &Board, it: ItemRef, p: Point) -> String {
        match it {
            ItemRef::Pad { fp, pad } => {
                let f = &b.footprints[fp as usize];
                format!("{}.{}@{}", f.reference, f.pads[pad as usize].number, p)
            }
            ItemRef::Via(_) => format!("via@{p}"),
            ItemRef::Track(_) => format!("track-end@{p}"),
            _ => format!("{p}"),
        }
    }

    pub fn unrouted(&self, limit: usize) -> R<String> {
        let b = self.board()?;
        let rn = ticad_conn::ratsnest(b);
        let mut o = format!("{} unrouted connections\n", rn.len());
        for e in rn.iter().take(limit) {
            let _ = writeln!(o, "[{}] {} -> {} ({:.2} mm)", b.net_name(e.net), self.anchor_name(b, e.a_item, e.a), self.anchor_name(b, e.b_item, e.b), e.length / 1e6);
        }
        if rn.len() > limit {
            let _ = writeln!(o, "... {} more", rn.len() - limit);
        }
        Ok(o)
    }

    /// Items touching a point (or within `radius` mm) on any or one layer.
    pub fn probe(&mut self, at: Point, layer: Option<LayerId>, radius: Nm) -> R<String> {
        let idx = self.s_mut()?.index();
        let b = self.board()?;
        let pp = P::from(at);
        let probe = Prim::Cap { a: pp, b: pp, r: radius as f64 };
        let layers: Vec<LayerId> = match layer {
            Some(l) => vec![l],
            None => b.copper_stack(),
        };
        let mut o = String::new();
        let mut seen = std::collections::HashSet::new();
        for l in layers {
            for j in idx.query_items(l, &Rect::from_points(at, at).inflate(radius + 10)) {
                if idx.gap_prims_item(std::slice::from_ref(&probe), l, j, 10.0) <= 0.0 && seen.insert((j, l)) {
                    let _ = writeln!(o, "{} on {}", ticad_drc::describe(b, idx.items[j as usize].item), l);
                }
            }
            for f in idx.fills_containing(l, pp) {
                if seen.insert((f, l)) {
                    let _ = writeln!(o, "{} on {}", ticad_drc::describe(b, idx.items[f as usize].item), l);
                }
            }
        }
        for f in &b.footprints {
            let mut r = Rect::EMPTY;
            for g in f.graphics.iter().filter(|g| g.layer == LayerId::F_CRTYD || g.layer == LayerId::B_CRTYD) {
                r = r.union(&ticad_model::geom::graphic_bbox(g));
            }
            if !r.is_empty() && r.contains(at) {
                let _ = writeln!(o, "inside courtyard of {} ({})", f.reference, f.value);
            }
        }
        if o.is_empty() {
            o = format!("nothing at {at}\n");
        }
        Ok(o)
    }

    // ------------------------------------------------------------------ edits
    pub fn apply(&mut self, ops: Vec<Op>) -> R<()> {
        self.s_mut()?.apply(ops).map_err(|e| EngineError(e.0))
    }

    pub fn place(&mut self, reference: &str, x: Option<f64>, y: Option<f64>, rot: Option<f64>) -> R<String> {
        let b = self.board()?;
        let f = b.footprint(reference).ok_or_else(|| EngineError(format!("no footprint {reference}")))?;
        let pos = Point::new(x.map_or(f.pos.x, mm_f64), y.map_or(f.pos.y, mm_f64));
        let angle = rot.unwrap_or(f.angle);
        self.apply(vec![Op::PlaceFootprint { reference: reference.to_owned(), pos, angle }])?;
        // Report courtyard overlaps as a heads-up.
        let b = self.board()?;
        let cy = |f: &Footprint| {
            let mut r = Rect::EMPTY;
            for g in f.graphics.iter().filter(|g| g.layer == LayerId::F_CRTYD || g.layer == LayerId::B_CRTYD) {
                r = r.union(&ticad_model::geom::graphic_bbox(g));
            }
            r
        };
        let me = b.footprint(reference).unwrap();
        let mr = cy(me);
        let overlaps: Vec<&str> = b.footprints.iter().filter(|o| o.reference != reference && o.layer == me.layer && !mr.is_empty() && cy(o).intersects(&mr)).map(|o| o.reference.as_str()).collect();
        let mut s = format!("placed {reference} @{} r{}", me.pos, me.angle);
        if !overlaps.is_empty() {
            let _ = write!(s, " (courtyard overlaps: {})", overlaps.join(", "));
        }
        Ok(s)
    }

    pub fn delete_track_at(&mut self, at: Point, layer: Option<LayerId>) -> R<String> {
        let b = self.board()?;
        let pp = P::from(at);
        let mut ops = Vec::new();
        for t in &b.tracks {
            if layer.is_some_and(|l| l != t.layer) {
                continue;
            }
            let (a, e) = t.endpoints();
            if ticad_geom::prim::pt_seg(pp, a.into(), e.into()) <= t.width as f64 / 2.0 {
                ops.push(Op::RemoveTrack { uuid: t.uuid.clone() });
            }
        }
        for v in &b.vias {
            if v.pos.dist(at) <= v.size as f64 / 2.0 {
                ops.push(Op::RemoveVia { uuid: v.uuid.clone() });
            }
        }
        let n = ops.len();
        if n == 0 {
            return err(format!("no track/via at {at}"));
        }
        self.apply(ops)?;
        Ok(format!("deleted {n} item(s) at {at}"))
    }

    /// Remove all tracks and vias of a net (rip-up).
    pub fn rip_net(&mut self, net: &str) -> R<String> {
        let b = self.board()?;
        let id = b.net(net).ok_or_else(|| EngineError(format!("no net '{net}'")))?;
        let ops: Vec<Op> = b
            .tracks
            .iter()
            .filter(|t| t.net == id)
            .map(|t| Op::RemoveTrack { uuid: t.uuid.clone() })
            .chain(b.vias.iter().filter(|v| v.net == id).map(|v| Op::RemoveVia { uuid: v.uuid.clone() }))
            .collect();
        let n = ops.len();
        self.apply(ops)?;
        Ok(format!("ripped up {n} items of {net}"))
    }

    /// Update pad nets from a KiCad netlist (`.net`, e.g. exported by manta or Eeschema).
    pub fn import_netlist(&mut self, path: &Path) -> R<String> {
        let src = std::fs::read_to_string(path).map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
        let tree = ticad_sexpr::parse(&src).map_err(|e| EngineError(e.to_string()))?;
        let b = self.board()?;
        let mut want: std::collections::BTreeMap<(String, String), String> = Default::default();
        let mut comps: std::collections::BTreeSet<String> = Default::default();
        if let Some(c) = tree.child("components") {
            for comp in c.children("comp") {
                if let Some(r) = comp.child_str("ref") {
                    comps.insert(r.to_owned());
                }
            }
        }
        if let Some(nets) = tree.child("nets") {
            for net in nets.children("net") {
                let name = net.child_str("name").unwrap_or("").to_owned();
                for node in net.children("node") {
                    if let (Some(r), Some(p)) = (node.child_str("ref"), node.child_str("pin")) {
                        want.insert((r.to_owned(), p.to_owned()), name.clone());
                    }
                }
            }
        }
        let mut ops = Vec::new();
        let mut missing_pads = 0;
        for ((r, p), net) in &want {
            match b.find_pad(&format!("{r}.{p}")) {
                Some((fi, pi)) => {
                    if b.net_name(b.footprints[fi].pads[pi].net) != net {
                        ops.push(Op::SetPadNet { reference: r.clone(), pad: p.clone(), net: net.clone() });
                    }
                }
                None => missing_pads += 1,
            }
        }
        let on_board: std::collections::BTreeSet<String> = b.footprints.iter().map(|f| f.reference.clone()).collect();
        let missing: Vec<&String> = comps.difference(&on_board).collect();
        let extra: Vec<&String> = on_board.difference(&comps).filter(|r| !r.starts_with('#') && !r.is_empty()).collect();
        let n = ops.len();
        self.apply(ops)?;
        let mut o = format!("netlist: {} components, {} pin assignments; {} pad nets changed", comps.len(), want.len(), n);
        if !missing.is_empty() {
            o.push_str(&format!("\n  not on board ({}): {}", missing.len(), missing.iter().take(20).map(|s| s.as_str()).collect::<Vec<_>>().join(" ")));
        }
        if !extra.is_empty() {
            o.push_str(&format!("\n  not in netlist ({}): {}", extra.len(), extra.iter().take(20).map(|s| s.as_str()).collect::<Vec<_>>().join(" ")));
        }
        if missing_pads > 0 {
            o.push_str(&format!("\n  {missing_pads} netlist pins have no matching pad"));
        }
        o.push_str(&format!("\n  unrouted now: {}", unrouted_count(self.board()?)));
        Ok(o)
    }

    /// Write Gerber X2 + Excellon fabrication files into `dir`.
    pub fn fab_export(&self, dir: &Path) -> R<String> {
        let s = self.s()?;
        let name = s.path.as_ref().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "board".into());
        let files = ticad_fab::write_fab(&s.board, dir, &name).map_err(|e| EngineError(e.to_string()))?;
        Ok(format!("wrote {} files to {}", files.len(), dir.display()))
    }

    /// Refill all zones with the native filler (one undo step).
    pub fn fill_zones(&mut self) -> R<String> {
        let b = self.board()?;
        let t = std::time::Instant::now();
        let (fills, st) = ticad_zone::fill_all(b);
        let ops: Vec<Op> = b
            .zones
            .iter()
            .zip(fills)
            .filter(|(z, f)| z.keepout.is_none() && z.fills != *f)
            .map(|(z, f)| Op::SetZoneFills { uuid: z.uuid.clone(), fills: f })
            .collect();
        let n = ops.len();
        self.apply(ops)?;
        Ok(format!("filled {} zone-layers ({} polygons, {} zones changed) in {:.0?}", st.zones, st.polygons, n, t.elapsed()))
    }

    pub fn undo(&mut self) -> R<String> {
        Ok(if self.s_mut()?.undo() { "undone".into() } else { "nothing to undo".into() })
    }
    pub fn redo(&mut self) -> R<String> {
        Ok(if self.s_mut()?.redo() { "redone".into() } else { "nothing to redo".into() })
    }
    pub fn checkpoint(&mut self, name: &str) -> R<String> {
        self.s_mut()?.checkpoint(name);
        Ok(format!("checkpoint '{name}' saved"))
    }
    pub fn restore(&mut self, name: &str) -> R<String> {
        self.s_mut()?.restore(name).map_err(|e| EngineError(e.0))?;
        self.route = None;
        Ok(format!("restored '{name}'"))
    }
    pub fn diff(&self, name: &str) -> R<String> {
        let s = self.s()?;
        let a = s.checkpoint_board(name).ok_or_else(|| EngineError(format!("no checkpoint '{name}'")))?;
        let b = &s.board;
        let set = |v: &[Track]| v.iter().map(|t| t.uuid.clone()).collect::<std::collections::HashSet<_>>();
        let (ta, tb) = (set(&a.tracks), set(&b.tracks));
        let moved = a.footprints.iter().zip(&b.footprints).filter(|(x, y)| x.pos != y.pos || x.angle != y.angle).count();
        Ok(format!(
            "vs '{name}': tracks +{} -{}, vias {} -> {}, footprints moved {}, unrouted {} -> {}",
            tb.difference(&ta).count(),
            ta.difference(&tb).count(),
            a.vias.len(),
            b.vias.len(),
            moved,
            ticad_conn::ratsnest(a).len(),
            ticad_conn::ratsnest(b).len()
        ))
    }

    // ------------------------------------------------------------------ DRC
    pub fn drc(&mut self, region: Option<Rect>, limit: usize) -> R<String> {
        let idx = self.s_mut()?.index();
        let b = self.board()?;
        let mode = std::env::var("TICAD_DRC").unwrap_or_default();
        let opts = ticad_drc::DrcOptions { region, skip_unconnected: false };
        let t = std::time::Instant::now();
        let mut v = ticad_drc::run(b, &idx, &opts);
        let mut note = String::new();
        if mode == "gpu" || mode == "both" {
            if self.broadphase.is_none() {
                if let Some((d, q, _)) = ticad_gpu::compute_device() {
                    self.broadphase = Some(Arc::new(ticad_gpu::CapsuleBroadphase::new(d, q)));
                }
            }
            if let Some(bp) = &self.broadphase {
                let b = &self.session.as_ref().unwrap().board;
                let g = ticad_drc::copper_clearance_gpu(b, &idx, bp, &opts);
                let key = |x: &ticad_drc::Violation| {
                    let mut i = x.items.clone();
                    i.sort();
                    (x.kind, i)
                };
                let cpu: std::collections::BTreeSet<_> = v.iter().filter(|x| matches!(x.kind, "clearance" | "shorting_items" | "hole_clearance")).map(key).collect();
                let gpu: std::collections::BTreeSet<_> = g.iter().map(key).collect();
                note = format!(" | gpu differential: {} cpu-only, {} gpu-only", cpu.difference(&gpu).count(), gpu.difference(&cpu).count());
            }
        }
        let b = &self.session.as_ref().unwrap().board;
        v.retain(|_| true);
        let dt = t.elapsed();
        let mut counts: std::collections::BTreeMap<&str, usize> = Default::default();
        for x in &v {
            *counts.entry(x.kind).or_default() += 1;
        }
        let mut o = format!("DRC {} violations in {:.0?}: {:?}{note}\n", v.len(), dt, counts);
        for (i, x) in v.iter().filter(|x| x.kind != "unconnected_items").take(limit).enumerate() {
            let _ = writeln!(
                o,
                "#{i} {} @{}{}{} :: {}",
                x.kind,
                x.pos,
                x.layer.map(|l| format!(" {l}")).unwrap_or_default(),
                match (x.required, x.actual) {
                    (Some(r), Some(a)) => format!(" need {} have {}", mm(r), mm(a)),
                    _ => String::new(),
                },
                x.items.iter().map(|i| ticad_drc::describe(b, *i)).collect::<Vec<_>>().join(" | ")
            );
        }
        Ok(o)
    }

    // ------------------------------------------------------------------ view
    /// Use an existing GPU device (the UI shares its device with the engine).
    pub fn set_gpu(&mut self, gpu: Gpu) {
        self.gpu = Some(gpu);
        self.scene = None;
    }

    /// Board scene on the GPU for the current revision (+ pending route).
    pub fn gpu_scene(&mut self) -> R<Arc<GpuScene>> {
        self.scene()
    }

    pub fn gpu(&mut self) -> R<Gpu> {
        if self.gpu.is_none() {
            let prefer = std::env::var("TICAD_GPU").ok();
            self.gpu = Some(Gpu::new(prefer.as_deref()).map_err(|e| EngineError(e.to_string()))?);
        }
        Ok(self.gpu.clone().unwrap())
    }

    fn scene(&mut self) -> R<Arc<GpuScene>> {
        let rev = self.s()?.rev();
        if let Some((r, s)) = &self.scene {
            if *r == rev && self.route.is_none() {
                return Ok(s.clone());
            }
        }
        let gpu = self.gpu()?;
        // Include the pending route so the model sees what it is drawing.
        let mut b = self.board()?.clone();
        if let Some(r) = &self.route {
            b.tracks.extend(r.tracks.iter().cloned());
            b.vias.extend(r.vias.iter().cloned());
        }
        let s = Arc::new(gpu.upload(&Scene::build(&b)));
        if self.route.is_none() {
            self.scene = Some((rev, s.clone()));
        }
        Ok(s)
    }

    /// Render a view. Returns sidecar text + PNG.
    pub fn view(&mut self, req: &ViewRequest, markers: &[(Point, String)]) -> R<Reply> {
        let scene = self.scene()?;
        let gpu = self.gpu()?;
        let b = self.board()?;
        let mut req = req.clone();
        if req.active.is_none() {
            req.active = self.route.as_ref().map(|r| r.layer);
        }
        let v = req.resolve(b, &self.tokens);
        let mut img = gpu.render(&scene, &v);
        let step = if req.grid { overlay::draw_grid(&mut img, &v) } else { None };
        // Ratsnest lines for unrouted connections in view.
        for (p, label) in markers {
            overlay::draw_marker(&mut img, &v, (to_mm(p.x), to_mm(p.y)), [255, 255, 0], Some(label));
        }
        if let Some(r) = &self.route {
            overlay::draw_marker(&mut img, &v, (to_mm(r.head.x), to_mm(r.head.y)), [0, 255, 255], Some("head"));
        }
        let toks = self.tokens.tokens_for_px(img.width, img.height);
        let mut t = format!(
            "view center {:.3},{:.3} size {:.3}x{:.3} mm | {}x{} px ~{} tokens | 1px={:.4} mm",
            v.center_mm.0, v.center_mm.1, v.size_mm.0, v.size_mm.1, img.width, img.height, toks, v.mm_per_px()
        );
        if let Some(s) = step {
            let _ = write!(t, " | grid {s} mm, labels = absolute mm (x top, y left)");
        }
        let _ = write!(t, " | top-left {:.3},{:.3}", v.center_mm.0 - v.size_mm.0 / 2.0, v.center_mm.1 - v.size_mm.1 / 2.0);
        if let Some(a) = req.active {
            let _ = write!(t, " | active {a}");
        }
        let png = img.to_png();
        self.last_view = Some(v);
        Ok(Reply { text: t, png: Some(png), is_error: false })
    }

    pub fn view_simple(&mut self, center: Option<(f64, f64)>, size: Option<(f64, f64)>, tokens: Option<u32>, layers: LayerFilter, highlight: Option<&str>) -> R<Reply> {
        let hl = match highlight {
            Some(n) => Some(self.board()?.net(n).ok_or_else(|| EngineError(format!("no net '{n}'")))?.0),
            None => None,
        };
        let req = ViewRequest { center_mm: center, size_mm: size, tokens, layers, highlight_net: hl, ..Default::default() };
        self.view(&req, &[])
    }

    // ------------------------------------------------------------------ route mode
    pub fn route_begin(&mut self, from: &str, layer: Option<&str>, width: Option<f64>, net: Option<&str>) -> R<Reply> {
        let layer = match layer {
            Some(l) => Some(self.layer(l)?),
            None => None,
        };
        let idx = self.s_mut()?.index();
        let b = self.board()?;
        let start = if let Some((x, y)) = parse_xy(from) {
            Start::Point { at: Point::mm(x, y), layer: layer.unwrap_or(LayerId::F_CU), net }
        } else {
            Start::Pad(from.trim_start_matches('@'))
        };
        let mut r = Route::begin(b, &idx, start, layer, width.map(mm_f64)).map_err(|e| EngineError(e.0))?;
        // With no explicit layer, prefer one shared with the nearest unrouted target pad
        // (e.g. a THT start pad going to an SMD pad on the bottom).
        if layer.is_none() {
            if let Some(spec) = r.start_pad.clone() {
                let (fi, pi) = b.find_pad(&spec).unwrap();
                let start_layers = b.footprints[fi].pads[pi].layers.copper();
                let mut best: Option<(f64, LayerId)> = None;
                for e in ticad_conn::ratsnest(b).iter().filter(|e| e.net == r.net) {
                    for (pt, it) in [(e.a, e.a_item), (e.b, e.b_item)] {
                        if pt == r.start {
                            continue;
                        }
                        if let ItemRef::Pad { fp, pad } = it {
                            let tl = b.footprints[fp as usize].pads[pad as usize].layers.copper().intersect(start_layers);
                            if let Some(l) = tl.iter().next() {
                                let d = pt.dist(r.start);
                                if best.is_none_or(|b| d < b.0) {
                                    best = Some((d, if tl.contains(r.layer) { r.layer } else { l }));
                                }
                            }
                        }
                    }
                }
                if let Some((_, l)) = best {
                    r.layer = l;
                }
            }
        }
        let msg = format!(
            "route started at {} on {} net [{}] width {} via {}/{}{}",
            r.head,
            r.layer,
            b.net_name(r.net),
            mm(r.width),
            mm(r.via_size),
            mm(r.via_drill),
            self.route_targets(b, &r)
        );
        self.route = Some(r);
        self.route_reply(msg, false)
    }

    fn route_targets(&self, b: &Board, r: &Route) -> String {
        // Nearest unrouted targets on this net.
        let rn = ticad_conn::ratsnest(b);
        let mut t: Vec<(f64, String)> = rn
            .iter()
            .filter(|e| e.net == r.net)
            .flat_map(|e| [(e.a, e.a_item), (e.b, e.b_item)])
            .filter(|(p, _)| *p != r.start)
            .map(|(p, it)| (p.dist(r.head), self.anchor_name(b, it, p)))
            .collect();
        t.sort_by(|a, b| a.0.total_cmp(&b.0));
        t.dedup_by(|a, b| a.1 == b.1);
        if t.is_empty() {
            return " | net fully connected".into();
        }
        format!(" | targets: {}", t.iter().take(4).map(|(d, n)| format!("{n} ({:.2}mm)", d / 1e6)).collect::<Vec<_>>().join(", "))
    }

    fn route_reply(&mut self, msg: String, is_error: bool) -> R<Reply> {
        if !self.route_image.enabled {
            return Ok(Reply { text: msg, png: None, is_error });
        }
        let head = self.route.as_ref().map(|r| r.head);
        let mut rep = match head {
            Some(h) => {
                let sz = self.route_image.size_mm;
                let req = ViewRequest { center_mm: Some((to_mm(h.x), to_mm(h.y))), size_mm: Some((sz, sz)), tokens: Some(self.route_image.tokens), layers: LayerFilter::Copper, ..Default::default() };
                self.view(&req, &[])?
            }
            None => Reply::default(),
        };
        rep.text = format!("{msg}\n{}", rep.text);
        rep.is_error = is_error;
        Ok(rep)
    }

    pub fn route_to(&mut self, x: f64, y: f64) -> R<Reply> {
        self.route_to_pt(Point::mm(x, y))
    }

    pub fn route_to_pad(&mut self, spec: &str) -> R<Reply> {
        let b = self.board()?;
        let (fi, pi) = b.find_pad(spec).ok_or_else(|| EngineError(format!("no pad '{spec}'")))?;
        let pad = &b.footprints[fi].pads[pi];
        let p = pad.pos;
        let cur = self.route.as_ref().map(|r| r.layer);
        if let Some(cur) = cur {
            if !pad.layers.contains(cur) {
                let on: Vec<String> = pad.layers.copper().iter().map(|l| l.name()).collect();
                return Ok(Reply::error(format!(
                    "pad {spec} is on {} but the route is on {cur}: route_via to its layer first (not moved)",
                    on.join("+")
                )));
            }
        }
        self.route_to_pt(p)
    }

    pub fn route_to_pt(&mut self, p: Point) -> R<Reply> {
        let idx = self.s_mut()?.index();
        let s = self.session.as_ref().unwrap();
        let r = self.route.as_mut().ok_or_else(|| EngineError("no active route (route_begin first)".into()))?;
        let out = r.to(&s.board, &idx, p);
        self.outcome_reply(out)
    }

    pub fn route_via(&mut self, layer: &str) -> R<Reply> {
        let l = self.layer(layer)?;
        let idx = self.s_mut()?.index();
        let s = self.session.as_ref().unwrap();
        let r = self.route.as_mut().ok_or_else(|| EngineError("no active route".into()))?;
        let out = r.via(&s.board, &idx, l);
        self.outcome_reply(out)
    }

    fn outcome_reply(&mut self, out: Outcome) -> R<Reply> {
        let b = &self.session.as_ref().unwrap().board;
        let r = self.route.as_ref().unwrap();
        match out {
            Outcome::Accepted { head, reached_pad } => {
                let mut m = format!("ACCEPT head {} on {}", head, r.layer);
                if let Some(p) = reached_pad {
                    let _ = write!(m, " | reached pad {p} (route_commit to finish)");
                }
                Ok(self.route_reply(m, false)?)
            }
            Outcome::Rejected { blocker, furthest } => {
                let mut m = format!("REJECT: {}", blocker.what);
                if blocker.required > 0 {
                    let _ = write!(m, " needs {} clearance, would be {}", mm(blocker.required), mm(blocker.actual));
                }
                let _ = write!(m, " | furthest legal point {furthest} | head stays {} on {}", r.head, r.layer);
                let _ = b;
                Ok(self.route_reply(m, true)?)
            }
        }
    }

    /// Auto-route (walkaround A*) from the head to a pad ("R12.1") or point ("x,y").
    pub fn route_auto(&mut self, target: &str) -> R<Reply> {
        let idx = self.s_mut()?.index();
        let b = &self.session.as_ref().unwrap().board;
        let (pt, layers) = match parse_xy(target) {
            Some((x, y)) => {
                let l = self.route.as_ref().map(|r| r.layer).unwrap_or(LayerId::F_CU);
                (Point::mm(x, y), LayerSet::single(l))
            }
            None => {
                let spec = target.trim_start_matches('@');
                let (fi, pi) = b.find_pad(spec).ok_or_else(|| EngineError(format!("no pad '{spec}'")))?;
                let p = &b.footprints[fi].pads[pi];
                (p.pos, p.layers.copper())
            }
        };
        let r = self.route.as_mut().ok_or_else(|| EngineError("no active route (route_begin first)".into()))?;
        let t = std::time::Instant::now();
        match ticad_route::auto::autoroute(b, &idx, r, pt, layers, &Default::default()) {
            Ok(steps) => {
                let vias = steps.iter().filter(|s| matches!(s, ticad_route::auto::Step::Via(_))).count();
                let reached = r.pad_at(b, r.head);
                let m = format!(
                    "AUTO: {} steps ({} vias) in {:.0?}; head {} on {}{}",
                    steps.len(),
                    vias,
                    t.elapsed(),
                    r.head,
                    r.layer,
                    reached.map(|p| format!(" | reached pad {p} (commit with .)")).unwrap_or_default()
                );
                self.route_reply(m, false)
            }
            Err(e) => self.route_reply(format!("AUTO FAILED: {e}"), true),
        }
    }

    pub fn route_undo(&mut self, n: usize) -> R<Reply> {
        let r = self.route.as_mut().ok_or_else(|| EngineError("no active route".into()))?;
        let k = r.undo(n);
        let m = format!("undid {k} step(s); head {} on {}", r.head, r.layer);
        self.route_reply(m, false)
    }

    pub fn route_commit(&mut self) -> R<String> {
        let r = self.route.take().ok_or_else(|| EngineError("no active route".into()))?;
        let n = r.pending_len();
        let net = r.net;
        if let Err(e) = self.apply(r.commit_ops()) {
            self.route = Some(r);
            return Err(e);
        }
        let b = self.board()?;
        let rem = ticad_conn::ratsnest(b).iter().filter(|e| e.net == net).count();
        let total = ticad_conn::ratsnest(b).len();
        Ok(format!("committed {n} step(s) on [{}]; net unrouted: {rem}; board unrouted: {total}", b.net_name(net)))
    }

    pub fn route_abort(&mut self) -> R<String> {
        Ok(match self.route.take() {
            Some(r) => format!("route aborted ({} pending steps discarded)", r.pending_len()),
            None => "no active route".into(),
        })
    }
}

/// "12.4,8.1" or "12.4 8.1" -> (x, y)
pub fn parse_xy(s: &str) -> Option<(f64, f64)> {
    let mut it = s.split([',', ' ']).filter(|t| !t.is_empty());
    let x = it.next()?.parse().ok()?;
    let y = it.next()?.parse().ok()?;
    Some((x, y))
}

/// Number of unrouted connections.
pub fn unrouted_count(b: &Board) -> usize {
    ticad_conn::ratsnest(b).len()
}

/// Nets of every unrouted connection (one entry per connection).
pub fn ratsnest_nets(b: &Board) -> Vec<NetId> {
    ticad_conn::ratsnest(b).into_iter().map(|e| e.net).collect()
}

/// A copper index with a convenience DRC query (keeps dependents off the geometry crates).
pub struct CopperIndexHandle(pub ticad_geom::CopperIndex);

impl CopperIndexHandle {
    pub fn build(b: &Board) -> Self {
        CopperIndexHandle(ticad_geom::CopperIndex::build(b))
    }
    /// Clearance/short violations that involve tracks or vias of the given nets
    /// (zone fills excluded: they would be refilled).
    pub fn clearance_errors_on(&self, b: &Board, nets: &[String]) -> usize {
        let ids: Vec<NetId> = nets.iter().filter_map(|n| b.net(n)).collect();
        ticad_drc::copper_clearance(b, &self.0, &Default::default())
            .into_iter()
            .filter(|v| !v.items.iter().any(|i| matches!(i, ItemRef::ZoneFill { .. })))
            .filter(|v| {
                v.items.iter().any(|i| match i {
                    ItemRef::Track(t) => ids.contains(&b.tracks[*t as usize].net),
                    ItemRef::Via(t) => ids.contains(&b.vias[*t as usize].net),
                    _ => false,
                })
            })
            .count()
    }
}

/// Ratsnest as line segments (for overlays).
pub fn ratsnest_lines(b: &Board) -> Vec<(Point, Point)> {
    ticad_conn::ratsnest(b).into_iter().map(|e| (e.a, e.b)).collect()
}
