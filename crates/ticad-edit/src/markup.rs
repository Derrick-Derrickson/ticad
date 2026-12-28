//! Review markup (T4.035, REQ_RUL_202, ARCH_UI_018): arrows, shapes and text on a user layer whose
//! function is [`REVIEW_MARKUP_FUNCTION`].
//!
//! The layer is an ordinary board layer, so the layer panel lists and toggles it and the graphic
//! and text tools draw on it. It is recognised by its function, never by its name, and the Gerber
//! writer leaves it out ([`Board::is_review_markup`]).
//!
//! The `markup.*` commands all commit through [`commit`], which accepts only commits of the review
//! kind ([`is_markup_commit`]): they change markup and nothing of the design.

use crate::appearance::{Appearance, AppearanceHandle};
use crate::commands::draw::parse_xy_for;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::ops::{self, BoardPart, ItemRef, Op};
use ticad_core::new_uuid;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::geom::arc_points;
pub use ticad_model::layerdefs::REVIEW_MARKUP_FUNCTION;
use ticad_model::{to_mm, Board, Graphic, GraphicGeom, Item, LayerId, NetId, Nm, Point, Shape};
use ticad_render::overlay::{GlyphKind, OverlayColor, OverlayList, OverlayToken, StrokePattern};

/// The name a new markup layer gets (with a number when another layer has it).
pub const LAYER_NAME: &str = "Review Markup";

/// The long dash that sets markup apart from layer graphics and from the other overlays (UIG-045).
pub const MARKUP_PATTERN: StrokePattern = StrokePattern::Dashed { dash_px: 14.0, gap_px: 4.0 };

const OVERLAY_WIDTH_PX: f32 = 2.0;
const OVERLAY_GLYPH_PX: f32 = 12.0;
const ARC_ERROR_NM: f64 = 10_000.0;
/// Furthest a markup point may be from the origin on either axis (1 km).
const MAX_COORDINATE_MM: f64 = 1_000_000.0;
/// Default length of an arrow head; a short arrow gets a head of half its length.
const ARROW_HEAD_NM: Nm = 2_000_000;
/// Cosine and sine of the angle (25 degrees) between the shaft and each head stroke.
const HEAD_COS: f64 = 0.906_307_787_036_65;
const HEAD_SIN: f64 = 0.422_618_261_740_699_4;

/// Whether `ops`, applied in order to `board`, change review markup and nothing else: graphics and
/// texts added to, replaced on or removed from a markup layer, and new markup layers. This is the
/// review kind of commit, which a viewer may make.
pub fn is_markup_commit(board: &Board, ops: &[Op]) -> bool {
    let mut layers = layers_only(board);
    ops.iter().all(|op| is_markup_op(board, &mut layers, op))
}

/// A board holding only the layer definitions of `board`, which is cheap to change and ask.
fn layers_only(board: &Board) -> Board {
    let mut only = Board::default();
    only.layers = board.layers.clone();
    only
}

/// `layers` holds the layer definitions as the earlier ops of the commit left them.
fn is_markup_op(board: &Board, layers: &mut Board, op: &Op) -> bool {
    let marked = |layers: &Board, item: &Item| match item {
        Item::Graphic(g) => layers.is_review_markup(g.layer),
        Item::Text(t) => layers.is_review_markup(t.layer),
        _ => false,
    };
    let stored = |layers: &Board, r: &ItemRef| ops::find_item(board, r).is_some_and(|i| marked(layers, &i));
    match op {
        Op::Add(item) | Op::Insert { item, .. } => marked(layers, item),
        Op::Replace(item) => marked(layers, item) && stored(layers, &ItemRef::new(item.kind(), item.uuid())),
        Op::Remove(r) => stored(layers, r),
        Op::Group(inner) => inner.iter().all(|o| is_markup_op(board, layers, o)),
        Op::SetBoardPart(BoardPart::Layers(next)) => {
            let Some((old, added)) = next.split_at_checked(layers.layers.len()) else { return false };
            let ok = old == layers.layers.as_slice()
                && added.iter().all(|d| d.function.as_deref() == Some(REVIEW_MARKUP_FUNCTION));
            layers.layers = next.clone();
            ok && added.iter().all(|d| layers.is_review_markup(d.id))
        }
        _ => false,
    }
}

/// Apply a commit of the review kind; anything else is refused and the board is unchanged.
pub fn commit(e: &mut Engine, ops: Vec<Op>) -> Result<(), String> {
    if !is_markup_commit(e.board().map_err(|x| x.0)?, &ops) {
        return Err("review markup may not change the design".into());
    }
    e.s_mut().map_err(|x| x.0)?.apply_review("Review markup", ops).map_err(|x| x.0)
}

/// Draw the dashed outline of every graphic and a square at the anchor of every text on a visible
/// markup layer, so that markup differs from layer graphics by pattern and shape as well as colour
/// (UIG-045, UIG-133).
pub fn overlay(board: &Board, appearance: &Appearance, out: &mut OverlayList) {
    let shown = |l: LayerId| board.is_review_markup(l) && appearance.is_layer_visible(l);
    if !board.layers.iter().any(|d| shown(d.id)) {
        return;
    }
    let color = OverlayColor::Token(OverlayToken::Info);
    let mm = |p: Point| (to_mm(p.x), to_mm(p.y));
    for g in board.graphics.iter().filter(|g| shown(g.layer)) {
        match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => out.line(mm(*a), mm(*b), color, OVERLAY_WIDTH_PX, MARKUP_PATTERN),
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                let points = arc_points(*start, *mid, *end, ARC_ERROR_NM).into_iter().map(mm).collect();
                out.polyline(points, false, color, OVERLAY_WIDTH_PX, MARKUP_PATTERN);
            }
            GraphicGeom::Simple(Shape::Circle { center, radius }) => {
                out.circle(mm(*center), to_mm(*radius), Some(color), None, OVERLAY_WIDTH_PX, MARKUP_PATTERN);
            }
            GraphicGeom::Simple(Shape::Rect { a, b }) => {
                let (min, max) = (Point::new(a.x.min(b.x), a.y.min(b.y)), Point::new(a.x.max(b.x), a.y.max(b.y)));
                out.rect(mm(min), mm(max), Some(color), None, OVERLAY_WIDTH_PX, MARKUP_PATTERN);
            }
            GraphicGeom::Poly(points) => {
                out.polyline(points.iter().copied().map(mm).collect(), true, color, OVERLAY_WIDTH_PX, MARKUP_PATTERN);
            }
            // Footprint texts only; board texts are `Board::texts`.
            GraphicGeom::Text { .. } => {}
        }
    }
    for t in board.texts.iter().filter(|t| shown(t.layer)) {
        out.glyph_marker(mm(t.at), GlyphKind::Square, color, OVERLAY_GLYPH_PX, None);
    }
}

/// The markup layer of the open board and, when it has none yet, the op that adds it.
fn target_layer(e: &Engine) -> Result<(LayerId, Option<Op>), String> {
    let board = e.board().map_err(|x| x.0)?;
    if let Some(id) = board.review_markup_layer() {
        return Ok((id, None));
    }
    let mut next = layers_only(board);
    let name = std::iter::once(LAYER_NAME.to_owned())
        .chain((2..).map(|n| format!("{LAYER_NAME} {n}")))
        .find(|n| next.layer_by_name(n).is_none())
        .expect("an unused name");
    let id = next.add_user_layer(&name, REVIEW_MARKUP_FUNCTION).map_err(|x| x.to_string())?;
    Ok((id, Some(Op::SetBoardPart(BoardPart::Layers(next.layers)))))
}

/// Commit `items` on the markup layer, adding the layer first if need be, and show the layer.
fn place(e: &mut Engine, appearance: &AppearanceHandle, layer: (LayerId, Option<Op>), items: Vec<Item>) -> Result<(), String> {
    let (id, add_layer) = layer;
    let ops = add_layer.into_iter().chain(items.into_iter().map(Op::Add)).collect();
    commit(e, ops)?;
    appearance.set_layer_visible(id, true);
    Ok(())
}

fn graphics(e: &mut Engine, appearance: &AppearanceHandle, width: Option<Nm>, what: &str, geoms: Vec<GraphicGeom>) -> Result<String, String> {
    let layer = target_layer(e)?;
    let width = match width {
        Some(w) if w > 0 => w,
        Some(_) => return Err("stroke width must be positive".into()),
        None => e.board().map_err(|x| x.0)?.text_graphic_defaults.for_layer(layer.0).line_width,
    };
    let items = geoms
        .into_iter()
        .map(|geom| Item::Graphic(Graphic { geom, layer: layer.0, width, filled: false, net: NetId::NONE, uuid: new_uuid() }))
        .collect();
    place(e, appearance, layer, items)?;
    Ok(format!("added markup {what}"))
}

fn point(e: &Engine, p: &Params, name: &str) -> Result<Point, String> {
    coordinate(e, p.str(name).unwrap_or_default().trim(), name)
}

fn coordinate(e: &Engine, s: &str, label: &str) -> Result<Point, String> {
    let (x, y) = parse_xy_for(e, s, label)?;
    // `Point::mm` would turn NaN into 0 and saturate a huge value.
    if [x, y].iter().any(|v| !v.is_finite() || v.abs() > MAX_COORDINATE_MM) {
        return Err(format!("{label}: coordinates must be within {MAX_COORDINATE_MM} mm"));
    }
    Ok(Point::mm(x, y))
}

fn ends(e: &Engine, p: &Params) -> Result<(Point, Point), String> {
    let (a, b) = (point(e, p, "start")?, point(e, p, "end")?);
    if a == b {
        return Err("start and end points must be distinct".into());
    }
    Ok((a, b))
}

/// The shaft from `a` to `b` and the two head strokes at `b`.
fn arrow(a: Point, b: Point) -> Vec<GraphicGeom> {
    let (dx, dy) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
    let length = (dx * dx + dy * dy).sqrt();
    let head = (ARROW_HEAD_NM as f64).min(length / 2.0);
    let (ux, uy) = (dx / length * head, dy / length * head);
    let barb = |sin: f64| {
        let x = ux * HEAD_COS - uy * sin;
        let y = ux * sin + uy * HEAD_COS;
        Point::new(b.x + x.round() as Nm, b.y + y.round() as Nm)
    };
    [(a, b), (b, barb(HEAD_SIN)), (b, barb(-HEAD_SIN))]
        .into_iter()
        .map(|(a, b)| GraphicGeom::Simple(Shape::Segment { a, b }))
        .collect()
}

fn geometry(e: &Engine, p: &Params, id: &str) -> Result<Vec<GraphicGeom>, String> {
    let shape = match id {
        "markup.arrow" => {
            let (a, b) = ends(e, p)?;
            return Ok(arrow(a, b));
        }
        "markup.line" => {
            let (a, b) = ends(e, p)?;
            Shape::Segment { a, b }
        }
        "markup.rect" => {
            let (a, b) = ends(e, p)?;
            if a.x == b.x || a.y == b.y {
                return Err("rectangle corners must differ in x and in y".into());
            }
            Shape::Rect { a, b }
        }
        "markup.circle" => {
            let center = point(e, p, "center")?;
            let radius = p.length("radius").filter(|&r| r > 0).ok_or("radius must be positive")?;
            Shape::Circle { center, radius }
        }
        _ => {
            let points = p
                .str("points")
                .unwrap_or_default()
                .split_whitespace()
                .map(|s| coordinate(e, s, "points"))
                .collect::<Result<Vec<_>, _>>()?;
            if points.len() < 3 {
                return Err("a polygon needs at least three points".into());
            }
            return Ok(vec![GraphicGeom::Poly(points)]);
        }
    };
    Ok(vec![GraphicGeom::Simple(shape)])
}

fn text(e: &mut Engine, appearance: &AppearanceHandle, p: &Params) -> Result<String, String> {
    let content = p.str("text").unwrap_or_default();
    if content.is_empty() {
        return Err("text must not be empty".into());
    }
    let layer = target_layer(e)?;
    let at = Point::new(p.length("x").unwrap_or(0), p.length("y").unwrap_or(0));
    let uuid = new_uuid();
    let mut item = e.new_text_with_defaults(&uuid, content, at, layer.0).map_err(|x| x.0)?;
    if let Some(s) = p.length("size") {
        if s <= 0 {
            return Err("text size must be positive".into());
        }
        item.size = (s, s);
        item.thickness = s / 8;
    }
    place(e, appearance, layer, vec![Item::Text(item)])?;
    Ok(format!("added markup text {uuid}"))
}

fn toggle(e: &Engine, appearance: &AppearanceHandle, p: &Params) -> Result<String, String> {
    let board = e.board().map_err(|x| x.0)?;
    let layers: Vec<LayerId> = board.layers.iter().map(|d| d.id).filter(|&l| board.is_review_markup(l)).collect();
    if layers.is_empty() {
        return Ok("no review markup on this board".into());
    }
    let visible = p.bool("visible").unwrap_or_else(|| !layers.iter().any(|&l| appearance.get().is_layer_visible(l)));
    for l in layers {
        appearance.set_layer_visible(l, visible);
    }
    Ok(format!("review markup {}", if visible { "shown" } else { "hidden" }))
}

fn reply(r: Result<String, String>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(s) => Reply::error(s),
    }
}

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = ["markup", "review", "comment", "annotate"].map(str::to_owned).to_vec();
    s.menu = Some(format!("Edit/Markup/{}", title.trim_start_matches("Markup ")));
    s.params = params;
    s.example = Some(example.into());
    s.review = true;
    s
}

fn at(name: &str) -> ParamSpec {
    ParamSpec::required(name, ParamType::Text).doc("Point 'x,y' in mm.")
}

fn width() -> ParamSpec {
    ParamSpec::optional_keep("width", ParamType::Length).unit("mm").doc("Stroke width in mm.")
}

/// Register the `markup.*` commands.
pub fn register(reg: &mut Registry) -> Result<(), String> {
    let shapes = [
        ("markup.arrow", "Markup Arrow", "Draw a review markup arrow that points at its end.", vec![at("start"), at("end"), width()], "markup.arrow 0,0 10,5"),
        ("markup.line", "Markup Line", "Draw a review markup line.", vec![at("start"), at("end"), width()], "markup.line 0,0 10,0"),
        ("markup.rect", "Markup Rectangle", "Draw a review markup rectangle between two corners.", vec![at("start"), at("end"), width()], "markup.rect 0,0 20,10"),
        (
            "markup.circle",
            "Markup Circle",
            "Draw a review markup circle.",
            vec![at("center"), ParamSpec::required("radius", ParamType::Length).unit("mm"), width()],
            "markup.circle 10,10 5",
        ),
        (
            "markup.polygon",
            "Markup Polygon",
            "Draw a closed review markup polygon.",
            vec![ParamSpec::required("points", ParamType::PointList).doc("Polygon vertices [[x, y], ...] in mm."), width()],
            "markup.polygon \"0,0 10,0 10,10\"",
        ),
    ];
    for (id, title, description, params, example) in shapes {
        let appearance = reg.appearance();
        reg.register(
            spec(id, title, description, params, example),
            Box::new(move |e: &mut Engine, p: &Params| {
                let what = id.trim_start_matches("markup.");
                reply(geometry(e, p, id).and_then(|g| graphics(e, &appearance, p.length("width"), what, g)))
            }),
        )?;
    }

    let appearance = reg.appearance();
    let length = |name: &str| ParamSpec::optional_keep(name, ParamType::Length).unit("mm");
    reg.register(
        spec(
            "markup.text",
            "Markup Text",
            "Place a review markup text at a position.",
            vec![ParamSpec::required("text", ParamType::Text), length("x"), length("y"), length("size")],
            "markup.text \"check this\" 10mm 5mm",
        ),
        Box::new(move |e: &mut Engine, p: &Params| reply(text(e, &appearance, p))),
    )?;

    let appearance = reg.appearance();
    let mut show = spec(
        "markup.toggle",
        "Markup Visibility",
        "Show or hide the review markup layer, or switch it when no state is given.",
        vec![ParamSpec::optional_keep("visible", ParamType::Bool)],
        "markup.toggle",
    );
    show.read_only = true;
    reg.register(show, Box::new(move |e: &mut Engine, p: &Params| reply(toggle(e, &appearance, p))))?;
    Ok(())
}
