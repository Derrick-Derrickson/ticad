//! ticad's native MCP server. Every tool is a thin wrapper over [`ticad_engine::Engine`].

use base64::Engine as _;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{tool, tool_handler, tool_router, ErrorData, ServerHandler, ServiceExt};
use schemars::JsonSchema;
use serde::Deserialize;
pub mod generated;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use ticad_engine::{Engine, Reply};
use ticad_model::{mm_f64, Point, Rect};
use ticad_render::LayerFilter;

pub const INSTRUCTIONS: &str = include_str!("instructions.md");

#[derive(Clone)]
pub struct TicadServer {
    pub engine: Arc<Mutex<Engine>>,
    tool_router: rmcp::handler::server::router::tool::ToolRouter<Self>,
    /// Commands served as generated tools next to the hand-written ones.
    registry: Option<Arc<ticad_edit::Registry>>,
}

pub(crate) fn to_result(r: Result<Reply, ticad_engine::EngineError>) -> Result<CallToolResult, ErrorData> {
    Ok(match r {
        Ok(rep) => {
            // Terse route steps carry only an image: no empty text block.
            let mut c = if rep.text.is_empty() && rep.png.is_some() { Vec::new() } else { vec![ContentBlock::text(rep.text)] };
            if let Some(png) = rep.png {
                c.push(ContentBlock::image(base64::engine::general_purpose::STANDARD.encode(png), "image/png"));
            }
            if rep.is_error { CallToolResult::error(c) } else { CallToolResult::success(c) }
        }
        Err(e) => CallToolResult::error(vec![ContentBlock::text(e.0)]),
    })
}

fn text(r: Result<String, ticad_engine::EngineError>) -> Result<CallToolResult, ErrorData> {
    to_result(r.map(Reply::text))
}

// ---------------------------------------------------------------- params
#[derive(Deserialize, JsonSchema)]
pub struct PathArg {
    /// Path to a .kicad_pcb file.
    pub path: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct SaveArg {
    /// Output path; omit to overwrite the opened file.
    pub path: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct FootprintsArg {
    /// Substring filter on reference, value or library id.
    pub filter: Option<String>,
    pub limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
pub struct RefArg {
    /// Reference designator, e.g. "U3".
    pub reference: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct NetArg {
    /// Net name exactly as on the board, e.g. "GND" or "/CH1/OUT".
    pub net: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct ZoneArg {
    /// Net of the zone; omit for a rule area (keepout).
    pub net: Option<String>,
    /// Layers, e.g. ["In1.Cu"].
    pub layers: Vec<String>,
    /// Rectangle [x0, y0, x1, y1] in mm.
    pub rect: Option<Vec<f64>>,
    /// Or a polygon [[x, y], ...] in mm.
    pub points: Option<Vec<[f64; 2]>>,
    /// key=value settings, space-separated.
    pub settings: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct NetclassArg {
    pub name: String,
    /// key=value settings, space-separated.
    pub settings: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct ZoneSetArg {
    /// Zone name, NET, NET@LAYER, or uuid prefix.
    pub select: String,
    /// key=value settings, space-separated.
    pub settings: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct NetlistArg {
    /// Path to the .net file.
    pub path: String,
    /// Extra footprint folders (.pretty libraries, or folders holding them or .kicad_mod files).
    pub libs: Option<Vec<String>>,
}
#[derive(Deserialize, JsonSchema)]
pub struct OutlineArg {
    /// Rectangle [x0, y0, x1, y1] in mm.
    pub rect: Option<Vec<f64>>,
    /// Corner radius in mm for the rectangle.
    pub radius: Option<f64>,
    /// Or a polygon: [[x, y], ...] in mm.
    pub points: Option<Vec<[f64; 2]>>,
}
#[derive(Deserialize, JsonSchema)]
pub struct FinishArg {
    /// Time budget in seconds (default 120).
    pub seconds: Option<f64>,
    /// Allow ripping up other nets (default true).
    pub rip: Option<bool>,
}
#[derive(Deserialize, JsonSchema)]
pub struct LimitArg {
    pub limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
pub struct ProbeArg {
    /// X in mm.
    pub x: f64,
    /// Y in mm (down is positive).
    pub y: f64,
    /// Layer ("F.Cu", "B.Cu", "In1.Cu", or "L1".."Ln"); omit for all copper.
    pub layer: Option<String>,
    /// Search radius in mm (default 0).
    pub radius: Option<f64>,
}
#[derive(Deserialize, JsonSchema)]
pub struct PlaceArg {
    pub reference: String,
    /// New X in mm (omit to keep).
    pub x: Option<f64>,
    /// New Y in mm (omit to keep).
    pub y: Option<f64>,
    /// Absolute rotation in degrees (omit to keep).
    pub rotation: Option<f64>,
}
#[derive(Deserialize, JsonSchema)]
pub struct AtArg {
    pub x: f64,
    pub y: f64,
    pub layer: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct NameArg {
    pub name: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct DrcArg {
    /// Optional region [x0, y0, x1, y1] in mm.
    pub region: Option<[f64; 4]>,
    /// Max violations listed (default 30).
    pub limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
pub struct ViewArg {
    /// Centre X in mm (omit with y/width/height to fit the whole board).
    pub x: Option<f64>,
    /// Centre Y in mm.
    pub y: Option<f64>,
    /// Region width in mm.
    pub width: Option<f64>,
    /// Region height in mm (defaults to width).
    pub height: Option<f64>,
    /// Vision-token budget for the image (1 token ~ 27x27 px). Default 1024. Use 16-64 for quick
    /// local looks, 1500+ for whole-board overviews.
    pub tokens: Option<u32>,
    /// "default" (copper+silk+courtyard+edges), "copper", "all", or a comma list like "F.Cu,Edge.Cuts".
    pub layers: Option<String>,
    /// Layer drawn on top at full brightness ("F.Cu", "B.Cu", "L2", ...).
    pub active: Option<String>,
    /// Highlight one net (others dimmed).
    pub highlight_net: Option<String>,
    /// Fit target: "board", "ref:U3", "net:GND", or "pad:U3.7" (overrides x/y/width/height).
    pub fit: Option<String>,
    /// Draw the labelled mm grid (default true).
    pub grid: Option<bool>,
    /// Overlay a placement density heatmap (pads + airwires per cell).
    pub heat: Option<bool>,
}
#[derive(Deserialize, JsonSchema)]
pub struct RouteBeginArg {
    /// Start: a pad "U3.7" or a point "x,y" in mm (inherits the net of copper there).
    pub from: String,
    /// Starting copper layer (default: pad's first copper layer / F.Cu).
    pub layer: Option<String>,
    /// Track width in mm (default: netclass width).
    pub width: Option<f64>,
    /// Net name when starting from a bare point with no copper.
    pub net: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct RouteToArg {
    /// Target X in mm.
    pub x: Option<f64>,
    /// Target Y in mm.
    pub y: Option<f64>,
    /// Or: a target pad "R12.1" (straight segment to its centre).
    pub pad: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct AutoArg {
    /// Target pad "R12.1" or point "x,y" (mm).
    pub target: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct VariantsArg {
    /// Start pad, e.g. "U3.7".
    pub from: String,
    /// Target pad, e.g. "R12.1".
    pub to: String,
    /// Number of variants (default 4).
    pub count: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
pub struct PickArg {
    pub index: usize,
}
#[derive(Deserialize, JsonSchema)]
pub struct ViaArg {
    /// Layer to continue on after the via ("B.Cu", "In1.Cu", "L2", ...).
    pub layer: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct UndoArg {
    pub steps: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
pub struct RouteOptsArg {
    /// Attach an image to each route step (default true).
    pub images: Option<bool>,
    /// Tokens per route-step image (default 192).
    pub image_tokens: Option<u32>,
    /// Route-step image region size in mm (default 6).
    pub image_size: Option<f64>,
    /// Terse replies (default true over MCP): an accepted step returns only a small square image
    /// of the head, no text; a rejected step returns the full text.
    pub terse: Option<bool>,
    /// Side of the terse image in pixels (default 28, about 1 vision token).
    pub terse_px: Option<u32>,
    /// Layers auto-routing (route_auto, route_variants, route_finish) may put tracks on:
    /// "F.Cu,B.Cu", "all", or "default" (every layer not typed `power`).
    pub auto_layers: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct ExecArg {
    /// Script in the ticad layout language (see server instructions). One command per line.
    pub script: String,
}

fn layer_filter(e: &Engine, s: Option<&str>) -> Result<LayerFilter, ticad_engine::EngineError> {
    Ok(match s.unwrap_or("default") {
        "default" => LayerFilter::Default,
        "copper" | "cu" => LayerFilter::Copper,
        "all" => LayerFilter::All,
        list => LayerFilter::Only(list.split(',').map(|l| e.layer(l.trim())).collect::<Result<_, _>>()?),
    })
}

impl TicadServer {
    pub fn new(engine: Engine) -> Self {
        Self::shared(Arc::new(Mutex::new(engine)))
    }
    /// A server over an engine shared with other connections (HTTP: one server per session).
    pub fn shared(engine: Arc<Mutex<Engine>>) -> Self {
        // Over MCP, accepted route steps answer with a tiny image only (route_options terse=false
        // restores the full text and the larger image).
        engine.lock().unwrap_or_else(|p| p.into_inner()).route_image.terse = true;
        TicadServer { engine, tool_router: Self::tool_router(), registry: None }
    }
    /// Also serve every command of `registry` as a generated tool. A hand-written tool of the
    /// same name keeps priority until the hand-written set is removed.
    pub fn with_registry(mut self, registry: Arc<ticad_edit::Registry>) -> Self {
        self.registry = Some(registry);
        self
    }
    /// All tools, hand-written and generated, sorted by name with unique names.
    pub fn tool_list(&self) -> Vec<rmcp::model::Tool> {
        let mut tools = self.tool_router.list_all();
        if let Some(r) = &self.registry {
            tools.extend(generated::tools(r).into_iter().filter(|t| self.tool_router.get(&t.name).is_none()));
        }
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        tools
    }
    /// Call a generated tool: `Some(result)` when `name` is a registry-generated tool.
    pub fn call_generated(&self, name: &str, args: Option<&rmcp::model::JsonObject>) -> Option<CallToolResult> {
        if self.tool_router.get(name).is_some() {
            return None;
        }
        let reg = self.registry.as_ref()?;
        let mut e = self.e();
        generated::call(reg, &mut e, name, args)
    }
    fn e(&self) -> std::sync::MutexGuard<'_, Engine> {
        self.engine.lock().unwrap_or_else(|p| p.into_inner())
    }
}

#[tool_router]
impl TicadServer {
    #[tool(description = "Open a KiCad .kicad_pcb board. Returns a summary (outline, layers, rules, unrouted count).")]
    async fn board_open(&self, Parameters(a): Parameters<PathArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().open(&PathBuf::from(a.path)))
    }
    #[tool(description = "Save the board (KiCad format, lossless for untouched items).")]
    async fn board_save(&self, Parameters(a): Parameters<SaveArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().save(a.path.as_deref().map(std::path::Path::new)))
    }
    #[tool(description = "Board summary: outline, copper stack, counts, design rules, netclasses, unrouted count.")]
    async fn board_info(&self) -> Result<CallToolResult, ErrorData> {
        text(self.e().info())
    }
    #[tool(description = "List footprints (ref, value, position, rotation, side).")]
    async fn footprints(&self, Parameters(a): Parameters<FootprintsArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().footprints(a.filter.as_deref(), a.limit.unwrap_or(100)))
    }
    #[tool(description = "Details of one footprint including every pad's absolute position, layers and net.")]
    async fn footprint(&self, Parameters(a): Parameters<RefArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().footprint(&a.reference))
    }
    #[tool(description = "Net details: netclass, pads, track/via counts and its unrouted connections.")]
    async fn net(&self, Parameters(a): Parameters<NetArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().net(&a.net))
    }
    #[tool(description = "Placement score: airwire length (pad-to-pad spanning tree per net, ignoring tracks; plane nets excluded), unrouted ratsnest length, courtyard overlaps, and the footprints carrying the most airwire. Lower airwire is a tighter placement.")]
    async fn placement_score(&self, Parameters(a): Parameters<LimitArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().placement_score(a.limit.unwrap_or(10)))
    }
    #[tool(description = "List unrouted connections (ratsnest), shortest first per net.")]
    async fn unrouted(&self, Parameters(a): Parameters<LimitArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().unrouted(a.limit.unwrap_or(50)))
    }
    #[tool(description = "What copper/courtyards are at a point (text, no image).")]
    async fn probe(&self, Parameters(a): Parameters<ProbeArg>) -> Result<CallToolResult, ErrorData> {
        let mut e = self.e();
        let l = match a.layer.as_deref() {
            Some(l) => match e.layer(l) {
                Ok(l) => Some(l),
                Err(err) => return text(Err(err)),
            },
            None => None,
        };
        text(e.probe(Point::mm(a.x, a.y), l, mm_f64(a.radius.unwrap_or(0.0))))
    }
    #[tool(description = "Move and/or rotate a footprint (absolute position in mm, absolute rotation in degrees).")]
    async fn place(&self, Parameters(a): Parameters<PlaceArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().place(&a.reference, a.x, a.y, a.rotation))
    }
    #[tool(description = "Delete tracks/vias under a point. Give `layer` when copper of several layers or nets crosses there (it refuses otherwise), or layer \"all\".")]
    async fn delete_at(&self, Parameters(a): Parameters<AtArg>) -> Result<CallToolResult, ErrorData> {
        let mut e = self.e();
        if a.layer.as_deref() == Some("all") {
            return text(e.delete_all_at(Point::mm(a.x, a.y)));
        }
        let l = match a.layer.as_deref().map(|l| e.layer(l)).transpose() {
            Ok(l) => l,
            Err(err) => return text(Err(err)),
        };
        text(e.delete_track_at(Point::mm(a.x, a.y), l))
    }
    #[tool(description = "Rip up (delete) all tracks and vias of a net.")]
    async fn rip_net(&self, Parameters(a): Parameters<NetArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().rip_net(&a.net))
    }
    #[tool(description = "Auto-route every remaining connection: walkaround routing first; where a connection has no free path, rip up the other nets' tracks/vias in the way, route it, and re-route what was ripped (kept only if fewer connections stay unrouted). One undoable change. Refill zones and run drc afterwards.")]
    async fn route_finish(&self, Parameters(a): Parameters<FinishArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().finish(a.seconds.unwrap_or(120.0), a.rip.unwrap_or(true)))
    }
    #[tool(description = "Refill all copper zones (native filler). Do this after routing; stale fills cause false shorts.")]
    async fn zones_fill(&self) -> Result<CallToolResult, ErrorData> {
        text(self.e().fill_zones())
    }
    #[tool(description = "Update the board from a KiCad-format netlist (.net, e.g. from Eeschema or any tool that writes KiCad netlists): adds footprints the board lacks (from `libs`, the board's folder and KiCad's libraries, laid out beside the board), sets every pad net, and checks netlist pins against footprint pads.")]
    async fn netlist_import(&self, Parameters(a): Parameters<NetlistArg>) -> Result<CallToolResult, ErrorData> {
        let libs: Vec<std::path::PathBuf> = a.libs.unwrap_or_default().into_iter().map(Into::into).collect();
        text(self.e().import_netlist_with(std::path::Path::new(&a.path), &libs))
    }
    #[tool(description = "Add a copper zone of `net` (or, without a net, a rule area/keepout) on `layers`, bounded by rect [x0,y0,x1,y1] or points [[x,y],...] (default: the board outline). `settings`: space-separated key=value: clearance=0.2 min=0.25 priority=1 thermal=0.5,0.5 connect=thermal|solid|none islands=remove|keep|AREA name=N; for rule areas tracks=no vias=yes pads=yes pour=no footprints=yes. Zones are filled at once; undo history is cleared.")]
    async fn zone_add(&self, Parameters(a): Parameters<ZoneArg>) -> Result<CallToolResult, ErrorData> {
        let words: Vec<&str> = a.settings.as_deref().unwrap_or("").split_whitespace().collect();
        let z = match ticad_engine::structure::ZoneSettings::parse(&words) {
            Ok(z) => z,
            Err(m) => return text(Err(ticad_engine::EngineError(m))),
        };
        let shape = match (a.points, a.rect) {
            (Some(p), _) => Some(ticad_engine::Outline::Poly(p.into_iter().map(|q| (q[0], q[1])).collect())),
            (None, Some(r)) if r.len() == 4 => Some(ticad_engine::Outline::Rect { x0: r[0], y0: r[1], x1: r[2], y1: r[3], r: 0.0 }),
            _ => None,
        };
        text(self.e().add_zone(a.net.as_deref(), &a.layers, shape, &z))
    }
    #[tool(description = "Create or change a netclass in the project file and re-read the rules. `settings`: clearance=0.15 width=0.25 via=0.6/0.3 nets=GND,+3V3,/USB* also=/I2C_.* (net patterns: each tried as a * and ? wildcard and as a whole-name regular expression; nets= moves the matching nets into this class, also= adds them while they keep their other classes, the class priority deciding which values apply).")]
    async fn netclass_set(&self, Parameters(a): Parameters<NetclassArg>) -> Result<CallToolResult, ErrorData> {
        let words: Vec<&str> = a.settings.split_whitespace().collect();
        match ticad_engine::structure::NetclassSettings::parse(&words) {
            Ok(n) => text(self.e().set_netclass(&a.name, &n)),
            Err(m) => text(Err(ticad_engine::EngineError(m))),
        }
    }
    #[tool(description = "Change settings of zones/rule areas selected by name, NET, NET@LAYER or uuid prefix (see `exec ?z`), then refill. `settings` as for zone_add.")]
    async fn zone_set(&self, Parameters(a): Parameters<ZoneSetArg>) -> Result<CallToolResult, ErrorData> {
        let words: Vec<&str> = a.settings.split_whitespace().collect();
        match ticad_engine::structure::ZoneSettings::parse(&words) {
            Ok(z) => text(self.e().set_zone(&a.select, &z)),
            Err(m) => text(Err(ticad_engine::EngineError(m))),
        }
    }
    #[tool(description = "Place footprints from a table file (CSV/TSV with a header naming ref, x, y and optionally rot and side; KiCad .pos CSV works). One undo step.")]
    async fn place_table(&self, Parameters(a): Parameters<PathArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().place_table(std::path::Path::new(&a.path)))
    }
    #[tool(description = "Set the board outline (Edge.Cuts): a rectangle x0,y0-x1,y1 mm with optional corner radius, or a polygon of points. Replaces the old outline; clears undo history.")]
    async fn board_outline(&self, Parameters(a): Parameters<OutlineArg>) -> Result<CallToolResult, ErrorData> {
        let o = match (a.points, a.rect) {
            (Some(p), _) => ticad_engine::Outline::Poly(p.into_iter().map(|q| (q[0], q[1])).collect()),
            (None, Some(r)) => ticad_engine::Outline::Rect { x0: r[0], y0: r[1], x1: r[2], y1: r[3], r: a.radius.unwrap_or(0.0) },
            _ => return text(Err(ticad_engine::EngineError("give rect [x0,y0,x1,y1] (with optional radius) or points [[x,y],...]".into()))),
        };
        text(self.e().set_outline(o))
    }
    #[tool(description = "Export fabrication outputs into a directory: Gerber X2 per layer, Excellon drill files, the position file, and any BOM/placement outputs defined by [[output]] templates in ticad.toml next to the board.")]
    async fn fab_export(&self, Parameters(a): Parameters<PathArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().fab_export(std::path::Path::new(&a.path)))
    }
    #[tool(description = "Undo the last board edit.")]
    async fn undo(&self) -> Result<CallToolResult, ErrorData> {
        text(self.e().undo())
    }
    #[tool(description = "Redo the last undone edit.")]
    async fn redo(&self) -> Result<CallToolResult, ErrorData> {
        text(self.e().redo())
    }
    #[tool(description = "Save a named checkpoint of the board (cheap; use to try alternatives).")]
    async fn checkpoint(&self, Parameters(a): Parameters<NameArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().checkpoint(&a.name))
    }
    #[tool(description = "Restore a named checkpoint.")]
    async fn restore(&self, Parameters(a): Parameters<NameArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().restore(&a.name))
    }
    #[tool(description = "Compare the current board against a checkpoint.")]
    async fn diff(&self, Parameters(a): Parameters<NameArg>) -> Result<CallToolResult, ErrorData> {
        text(self.e().diff(&a.name))
    }
    #[tool(description = "Run DRC (clearance, shorts, edge clearance, sizes, hole-to-hole, unconnected). Optional region.")]
    async fn drc(&self, Parameters(a): Parameters<DrcArg>) -> Result<CallToolResult, ErrorData> {
        let region = a.region.map(|r| Rect::from_points(Point::mm(r[0], r[1]), Point::mm(r[2], r[3])));
        text(self.e().drc(region, a.limit.unwrap_or(30)))
    }
    #[tool(description = "Render a view of the board as an image. You choose the region (centre+size, or fit) and the vision-token budget (1 token ~ 27x27 px; 16 tokens = a tiny probe, 1500 = full detail). The image has an absolute-mm grid; the text gives the exact mm<->px transform.")]
    async fn view(&self, Parameters(a): Parameters<ViewArg>) -> Result<CallToolResult, ErrorData> {
        let mut e = self.e();
        let r = (|| {
            let layers = layer_filter(&e, a.layers.as_deref())?;
            let active = a.active.as_deref().map(|l| e.layer(l)).transpose()?;
            let hl = match a.highlight_net.as_deref() {
                Some(n) => Some(e.board()?.net(n).ok_or_else(|| ticad_engine::EngineError(format!("no net '{n}'")))?.0),
                None => None,
            };
            let (mut center, mut size) = (a.x.zip(a.y), a.width.map(|w| (w, a.height.unwrap_or(w))));
            if let Some(f) = a.fit.as_deref() {
                let r = fit_rect(&e, f)?;
                center = Some((ticad_model::to_mm(r.center().x), ticad_model::to_mm(r.center().y)));
                size = Some((ticad_model::to_mm(r.width()) + 1.0, ticad_model::to_mm(r.height()) + 1.0));
            }
            let req = ticad_render::ViewRequest { center_mm: center, size_mm: size, tokens: a.tokens, px: None, layers, active, highlight_net: hl, grid: a.grid.unwrap_or(true), heat: a.heat.unwrap_or(false), labels: true };
            e.view(&req, &[])
        })();
        to_result(r)
    }
    #[tool(description = "Start an interactive route at a pad (\"U3.7\") or point (\"x,y\"). Each following route_to is checked against the design rules and accepted or rejected.")]
    async fn route_begin(&self, Parameters(a): Parameters<RouteBeginArg>) -> Result<CallToolResult, ErrorData> {
        to_result(self.e().route_begin(&a.from, a.layer.as_deref(), a.width, a.net.as_deref()))
    }
    #[tool(description = "Extend the active route with a straight segment to (x,y) mm or to a pad. Accepted: only a tiny image of the head (terse mode, the default; no text). Rejected: REJECT text with the blocking item, required/actual clearance and the furthest legal point (head unchanged).")]
    async fn route_to(&self, Parameters(a): Parameters<RouteToArg>) -> Result<CallToolResult, ErrorData> {
        let mut e = self.e();
        to_result(match (a.pad, a.x, a.y) {
            (Some(p), _, _) => e.route_to_pad(&p),
            (None, Some(x), Some(y)) => e.route_to(x, y),
            _ => Err(ticad_engine::EngineError("give x and y, or pad".into())),
        })
    }
    #[tool(description = "Like route_to (x,y) but push-and-shove: other nets' unlocked tracks in the way are pushed aside around the new segment, keeping their end points (and pushing further tracks if needed, up to 6 lines). If that cannot make room they are ripped up and re-routed instead. All-or-nothing, one undo step; the reply says what moved.")]
    async fn route_shove(&self, Parameters(a): Parameters<AtArg>) -> Result<CallToolResult, ErrorData> {
        to_result(self.e().route_to_shove(a.x, a.y))
    }
    #[tool(description = "Auto-route the active route from its head to a pad (\"R12.1\") or point (\"x,y\") with a walkaround router (A*, vias allowed). Every segment is verified by the exact rule checker.")]
    async fn route_auto(&self, Parameters(a): Parameters<AutoArg>) -> Result<CallToolResult, ErrorData> {
        to_result(self.e().route_auto(&a.target))
    }
    #[tool(description = "Auto-route one connection several different ways in parallel (layers, via/bend costs, grid pitch). Returns a ranked table and one image with all variants overlaid and numbered. Follow with route_pick.")]
    async fn route_variants(&self, Parameters(a): Parameters<VariantsArg>) -> Result<CallToolResult, ErrorData> {
        to_result(self.e().route_variants(&a.from, &a.to, a.count.unwrap_or(4)))
    }
    #[tool(description = "Make one of the route_variants the active route (then route_commit).")]
    async fn route_pick(&self, Parameters(a): Parameters<PickArg>) -> Result<CallToolResult, ErrorData> {
        to_result(self.e().route_pick(a.index))
    }
    #[tool(description = "Drop a via at the route head and continue on another copper layer.")]
    async fn route_via(&self, Parameters(a): Parameters<ViaArg>) -> Result<CallToolResult, ErrorData> {
        to_result(self.e().route_via(&a.layer))
    }
    #[tool(description = "Remove the last N route steps (default 1).")]
    async fn route_undo(&self, Parameters(a): Parameters<UndoArg>) -> Result<CallToolResult, ErrorData> {
        to_result(self.e().route_undo(a.steps.unwrap_or(1)))
    }
    #[tool(description = "Commit the active route to the board (one undo step).")]
    async fn route_commit(&self) -> Result<CallToolResult, ErrorData> {
        text(self.e().route_commit())
    }
    #[tool(description = "Discard the active route.")]
    async fn route_abort(&self) -> Result<CallToolResult, ErrorData> {
        text(self.e().route_abort())
    }
    #[tool(description = "Run a script in tl, ticad's compact layout language (one command per line; see the server instructions). Stops at the first error/rejection. Far fewer tokens than individual tool calls.")]
    async fn exec(&self, Parameters(a): Parameters<ExecArg>) -> Result<CallToolResult, ErrorData> {
        let mut e = self.e();
        let res = ticad_dsl::exec_script(&mut e, &a.script, false);
        let text = ticad_dsl::summarize(&res);
        let png = res.iter().rev().find_map(|r| r.reply.png.clone());
        let is_error = res.last().is_some_and(|r| r.reply.is_error);
        to_result(Ok(Reply { text, png, is_error }))
    }
    #[tool(description = "Configure route-step images (on/off, token budget, region size).")]
    async fn route_options(&self, Parameters(a): Parameters<RouteOptsArg>) -> Result<CallToolResult, ErrorData> {
        let mut e = self.e();
        if let Some(i) = a.images {
            e.route_image.enabled = i;
        }
        if let Some(t) = a.image_tokens {
            e.route_image.tokens = t;
        }
        if let Some(s) = a.image_size {
            e.route_image.size_mm = s;
        }
        if let Some(t) = a.terse {
            e.route_image.terse = t;
        }
        if let Some(p) = a.terse_px {
            e.route_image.terse_px = p.clamp(8, 512);
        }
        let layers_note = match a.auto_layers.as_deref() {
            Some(l) => match e.set_auto_layers(Some(l)) {
                Ok(m) => format!("\n{m}"),
                Err(err) => return text(Err(err)),
            },
            None => String::new(),
        };
        let ri = e.route_image;
        text(Ok(format!(
            "route images {} @ {} tokens, {} mm; terse {}",
            if ri.enabled { "on" } else { "off" },
            ri.tokens,
            ri.size_mm,
            if ri.terse { format!("on ({} px image only on accept)", ri.terse_px) } else { "off".into() }
        ) + &layers_note))
    }
}

fn fit_rect(e: &Engine, f: &str) -> Result<Rect, ticad_engine::EngineError> {
    let b = e.board()?;
    let bad = || ticad_engine::EngineError(format!("bad fit '{f}' (board | ref:U3 | net:GND | pad:U3.7)"));
    if f == "board" {
        return Ok(b.bbox());
    }
    let (k, v) = f.split_once(':').ok_or_else(bad)?;
    let mut r = Rect::EMPTY;
    match k {
        "ref" => {
            let fp = b.footprint(v).ok_or_else(bad)?;
            for p in &fp.pads {
                r = r.union(&ticad_model::geom::pad_bbox(p));
            }
            for g in &fp.graphics {
                r = r.union(&ticad_model::geom::graphic_bbox(g));
            }
        }
        "pad" => {
            let (fi, pi) = b.find_pad(v).ok_or_else(bad)?;
            r = ticad_model::geom::pad_bbox(&b.footprints[fi].pads[pi]).inflate(1_000_000);
        }
        "net" => {
            let id = b.net(v).ok_or_else(bad)?;
            for fp in &b.footprints {
                for p in fp.pads.iter().filter(|p| p.net == id) {
                    r = r.union(&ticad_model::geom::pad_bbox(p));
                }
            }
            for t in b.tracks.iter().filter(|t| t.net == id) {
                r = r.union(&ticad_model::geom::track_bbox(t));
            }
        }
        _ => return Err(bad()),
    }
    if r.is_empty() { Err(bad()) } else { Ok(r) }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for TicadServer {
    async fn list_tools(
        &self,
        _request: Option<rmcp::model::PaginatedRequestParams>,
        _context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ListToolsResult, ErrorData> {
        Ok(rmcp::model::ListToolsResult { result_type: Some(rmcp::model::ResultType::COMPLETE), tools: self.tool_list(), meta: None, next_cursor: None, ttl_ms: None, cache_scope: None })
    }

    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, ErrorData> {
        if let Some(r) = self.call_generated(&request.name, request.arguments.as_ref()) {
            return Ok(r.into());
        }
        let tcc = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        self.tool_router.call(tcc).await
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().enable_resources().build())
            .with_server_info(Implementation::new("ticad", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_resources(
        &self,
        _request: Option<rmcp::model::PaginatedRequestParams>,
        _context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ListResourcesResult, ErrorData> {
        let r = |uri: &str, name: &str, d: &str| rmcp::model::Resource::new(uri, name).with_description(d).with_mime_type("text/plain");
        Ok(rmcp::model::ListResourcesResult::with_all_items(vec![
            r("ticad://board/summary", "Board summary", "Outline, copper stack, counts, rules and unrouted count of the open board."),
            r("ticad://board/rules", "Design rules", "Board minimums, netclasses, net-to-class map and custom .kicad_dru rules."),
            r("ticad://board/netlist", "Netlist", "Every net with its pads (REF.PAD)."),
        ]))
    }

    async fn read_resource(
        &self,
        request: rmcp::model::ReadResourceRequestParams,
        _context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ReadResourceResponse, ErrorData> {
        let e = self.e();
        let r = match request.uri.as_str() {
            "ticad://board/summary" => e.info(),
            "ticad://board/rules" => e.rules_text(),
            "ticad://board/netlist" => e.netlist_text(),
            other => return Err(ErrorData::resource_not_found(format!("no resource {other}"), None)),
        };
        let text = r.map_err(|err| ErrorData::invalid_params(err.0, None))?;
        Ok(rmcp::model::ReadResourceResult::new(vec![rmcp::model::ResourceContents::text(text, request.uri.clone())]).into())
    }
}

/// Serve MCP over stdio until the client disconnects.
pub async fn serve_stdio(engine: Engine) -> Result<(), Box<dyn std::error::Error>> {
    let server = TicadServer::new(engine);
    let running = server.serve(rmcp::transport::stdio()).await?;
    running.waiting().await?;
    Ok(())
}

/// Serve MCP over streamable HTTP at `http://ADDR/mcp` until Ctrl-C. Every client session
/// drives the same board. Only loopback hosts are accepted by default.
pub async fn serve_http(engine: Engine, addr: &str) -> Result<(), Box<dyn std::error::Error>> {
    use rmcp::transport::streamable_http_server::{session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService};
    let shared = Arc::new(Mutex::new(engine));
    let service = StreamableHttpService::new(move || Ok(TicadServer::shared(shared.clone())), LocalSessionManager::default().into(), StreamableHttpServerConfig::default());
    let router = axum::Router::new().nest_service("/mcp", service);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!("ticad mcp: http://{}/mcp", listener.local_addr()?);
    axum::serve(listener, router).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await?;
    Ok(())
}
