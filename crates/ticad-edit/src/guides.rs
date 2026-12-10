//! Named guide lines, snap points, and reference points (T2.098: REQ_UI_060, REQ_UI_061,
//! REQ_BRD_231, ARCH_UI_007, ARCH_MODEL_006).

use crate::params::{ParamSpec, ParamType};
use crate::prefs::{PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
use crate::snap::{SnapContext, SnapGuide, SnapKind, SnapResult, SnapSource};
use ticad_core::ops::BoardPart;
use ticad_core::{Op, Snapshot};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::guides::{GuideLine, GuideOrientation, GuideSet, SnapPoint};
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::units::{Nm, Point};
use ticad_model::Board;

/// Preference key for guide/snap-point snap radius in nanometres.
pub const PREF_GUIDE_SNAP_DISTANCE: &str = "editor.snap_guide_distance_nm";

/// Default guide/snap-point snap radius: 0.5 mm (`500_000` nm).
pub const DEFAULT_GUIDE_SNAP_DISTANCE_NM: Nm = 500_000;

/// Register guide snapping preferences into `schema`.
pub fn register_guide_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_GUIDE_SNAP_DISTANCE).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_GUIDE_SNAP_DISTANCE,
            "Editor",
            "Guide snap distance (nm)",
            "Maximum distance in nanometres for snapping to guide lines and snap points.",
            PrefValue::Int(DEFAULT_GUIDE_SNAP_DISTANCE_NM),
        ));
    }
}

/// Snap source for named guide lines (`REQ_UI_060`) and snap/reference points (`REQ_UI_061`, `REQ_BRD_231`).
pub struct GuideSnapSource {
    prefs: Option<PrefsHandle>,
    radius_nm: Nm,
}

impl Default for GuideSnapSource {
    fn default() -> Self {
        Self::new()
    }
}

impl GuideSnapSource {
    /// Create a guide snap source with the default 0.5 mm snap radius.
    pub fn new() -> Self {
        Self {
            prefs: None,
            radius_nm: DEFAULT_GUIDE_SNAP_DISTANCE_NM,
        }
    }

    /// Create a guide snap source with an explicit snap radius in nanometres.
    pub fn with_radius(radius_nm: Nm) -> Self {
        Self {
            prefs: None,
            radius_nm: radius_nm.max(0),
        }
    }

    /// Create a guide snap source backed by user preferences.
    pub fn with_prefs(prefs: PrefsHandle) -> Self {
        let _ = prefs.register_schema(register_guide_prefs);
        Self {
            prefs: Some(prefs),
            radius_nm: DEFAULT_GUIDE_SNAP_DISTANCE_NM,
        }
    }

    fn effective_radius(&self) -> Nm {
        self.prefs
            .as_ref()
            .and_then(|p| p.get(PREF_GUIDE_SNAP_DISTANCE))
            .and_then(|v| v.as_int())
            .map(|v| v.max(0))
            .unwrap_or(self.radius_nm)
    }
}

fn dist_sq(a: Point, b: Point) -> i128 {
    let dx = (a.x as i128) - (b.x as i128);
    let dy = (a.y as i128) - (b.y as i128);
    dx * dx + dy * dy
}

impl SnapSource for GuideSnapSource {
    fn kind(&self) -> SnapKind {
        SnapKind::Guide
    }

    fn try_snap(
        &self,
        raw: Point,
        _context: &SnapContext,
        snapshot: &Snapshot,
    ) -> Option<SnapResult> {
        let guides = &snapshot.board.guides;
        if guides.is_empty() {
            return None;
        }
        let radius = self.effective_radius();
        let radius_sq = (radius as i128) * (radius as i128);

        // 1. Named snap/reference points take precedence within radius.
        let mut best_pt: Option<(i128, &SnapPoint)> = None;
        for pt in &guides.points {
            let d2 = dist_sq(raw, pt.pos);
            if d2 <= radius_sq && best_pt.is_none_or(|(best_d2, _)| d2 < best_d2) {
                best_pt = Some((d2, pt));
            }
        }
        if let Some((_, pt)) = best_pt {
            return Some(SnapResult {
                point: pt.pos,
                kind: SnapKind::Guide,
                guides: vec![SnapGuide {
                    a: pt.pos,
                    b: pt.pos,
                    label: Some(pt.name.clone()),
                }],
            });
        }

        // 2. Named guide lines (and intersections of nearby guide lines).
        let mut candidates: Vec<(Nm, Point, &GuideLine)> = Vec::new();
        for line in &guides.lines {
            let (proj, dist) = line.orientation.project(line.anchor, raw);
            if dist <= radius {
                candidates.push((dist, proj, line));
            }
        }
        if candidates.is_empty() {
            return None;
        }
        candidates.sort_by_key(|(dist, _, line)| (*dist, line.name.as_str()));

        // Check if two nearby non-parallel guide lines intersect within radius of `raw`.
        if candidates.len() >= 2 {
            let mut best_ix: Option<(i128, Point, &GuideLine, &GuideLine)> = None;
            for i in 0..candidates.len() {
                for j in (i + 1)..candidates.len() {
                    let l1 = candidates[i].2;
                    let l2 = candidates[j].2;
                    if let Some(ix) = l1.intersect(l2) {
                        let d2 = dist_sq(raw, ix);
                        if d2 <= radius_sq && best_ix.is_none_or(|(bd2, ..)| d2 < bd2) {
                            best_ix = Some((d2, ix, l1, l2));
                        }
                    }
                }
            }
            if let Some((_, ix, l1, l2)) = best_ix {
                return Some(SnapResult {
                    point: ix,
                    kind: SnapKind::Guide,
                    guides: vec![
                        SnapGuide {
                            a: l1.anchor,
                            b: ix,
                            label: Some(l1.name.clone()),
                        },
                        SnapGuide {
                            a: l2.anchor,
                            b: ix,
                            label: Some(l2.name.clone()),
                        },
                    ],
                });
            }
        }

        let (_, proj, line) = candidates[0];
        Some(SnapResult {
            point: proj,
            kind: SnapKind::Guide,
            guides: vec![SnapGuide {
                a: line.anchor,
                b: proj,
                label: Some(line.name.clone()),
            }],
        })
    }
}

pub use ticad_model::guides::resolve_ref_point;

/// Parse a typed point (`ref:NAME` or `X,Y` with optional unit suffixes).
pub fn parse_typed_point(
    board: &Board,
    raw: &str,
    default_unit: LengthUnit,
) -> Result<Point, String> {
    if let Some(pt) = resolve_ref_point(board, raw)? {
        return Ok(pt);
    }
    let trimmed = raw.trim();
    let (x_str, y_str) = trimmed
        .split_once(',')
        .ok_or_else(|| format!("invalid point '{trimmed}': expected X,Y or ref:NAME"))?;
    if y_str.contains(',') {
        return Err(format!("invalid point '{trimmed}': expected two values X,Y"));
    }
    let x = parse_length(x_str.trim(), default_unit)
        .map_err(|e| format!("invalid point X '{}': {e}", x_str.trim()))?;
    let y = parse_length(y_str.trim(), default_unit)
        .map_err(|e| format!("invalid point Y '{}': {e}", y_str.trim()))?;
    Ok(Point::new(x, y))
}

/// Parse a typed point (`ref:NAME` or `X,Y`) and return `(x_mm, y_mm)`.
pub fn parse_typed_point_mm(
    board: &Board,
    raw: &str,
    default_unit: LengthUnit,
) -> Result<(f64, f64), String> {
    let pt = parse_typed_point(board, raw, default_unit)?;
    Ok((pt.x as f64 / 1_000_000.0, pt.y as f64 / 1_000_000.0))
}

fn done(r: Result<String, String>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(s) => Reply::error(s),
    }
}

fn edit_guides(
    e: &mut Engine,
    f: impl FnOnce(&mut GuideSet) -> Result<String, String>,
) -> Result<String, String> {
    let current = e.board().map_err(|x| x.0)?.guides.clone();
    let mut next = current.clone();
    let msg = f(&mut next)?;
    if next == current {
        return Ok(msg);
    }
    e.apply(vec![Op::SetBoardPart(BoardPart::Guides(next))])
        .map_err(|x| x.0)?;
    Ok(msg)
}

fn spec(
    id: &str,
    title: &str,
    description: &str,
    params: Vec<ParamSpec>,
    example: &str,
) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("Place/Guides".into());
    s.keywords = id
        .split(['.', '_'])
        .chain(title.split_whitespace())
        .map(|k| k.to_lowercase())
        .collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

fn cmd_guide_add(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default().to_string();
    let orientation = GuideOrientation::parse(p.str("orientation").unwrap_or("horizontal"))?;
    let x = p.length("x").unwrap_or(0);
    let y = p.length("y").unwrap_or(0);
    let color = p
        .str("color")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    edit_guides(e, |g| {
        g.add_line(GuideLine {
            name: name.clone(),
            orientation,
            anchor: Point::new(x, y),
            color,
        })?;
        Ok(format!("added {} guide line '{}'", orientation.as_str(), name))
    })
}

fn cmd_guide_rename(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default();
    let new_name = p.str("new_name").unwrap_or_default();
    edit_guides(e, |g| {
        g.rename_line(name, new_name)?;
        Ok(format!("renamed guide line '{name}' to '{new_name}'"))
    })
}

fn cmd_guide_move(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default();
    let x = p.length("x").ok_or_else(|| "missing X coordinate".to_string())?;
    let y = p.length("y").ok_or_else(|| "missing Y coordinate".to_string())?;
    edit_guides(e, |g| {
        g.move_line(name, Point::new(x, y))?;
        Ok(format!("moved guide line '{name}'"))
    })
}

fn cmd_guide_delete(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default();
    edit_guides(e, |g| {
        g.remove_line(name)?;
        Ok(format!("deleted guide line '{name}'"))
    })
}

fn cmd_guide_list(e: &Engine) -> Result<String, String> {
    let g = &e.board().map_err(|x| x.0)?.guides;
    if g.is_empty() {
        return Ok("no guide lines or snap points".into());
    }
    let mut lines = Vec::new();
    for l in &g.lines {
        let c = l.color.as_deref().unwrap_or("-");
        lines.push(format!(
            "line {} {} {},{} color={}",
            l.name,
            l.orientation.as_str(),
            ticad_model::fmt_mm(l.anchor.x),
            ticad_model::fmt_mm(l.anchor.y),
            c
        ));
    }
    for pt in &g.points {
        let c = pt.color.as_deref().unwrap_or("-");
        lines.push(format!(
            "point {} {},{} color={}",
            pt.name,
            ticad_model::fmt_mm(pt.pos.x),
            ticad_model::fmt_mm(pt.pos.y),
            c
        ));
    }
    Ok(lines.join("\n"))
}

fn cmd_point_add(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default().to_string();
    let x = p.length("x").ok_or_else(|| "missing X coordinate".to_string())?;
    let y = p.length("y").ok_or_else(|| "missing Y coordinate".to_string())?;
    let color = p
        .str("color")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    edit_guides(e, |g| {
        g.add_point(SnapPoint {
            name: name.clone(),
            pos: Point::new(x, y),
            color,
        })?;
        Ok(format!("added snap point '{name}'"))
    })
}

fn rewrite_ref_anchor(
    anchor: &mut Option<ticad_model::annot::Anchor>,
    old: &str,
    new: &str,
) -> bool {
    if let Some(ticad_model::annot::Anchor::RefPoint { name }) = anchor
        && name == old
    {
        *name = new.to_string();
        return true;
    }
    false
}

fn is_ref_anchor(anchor: &Option<ticad_model::annot::Anchor>, target: &str) -> bool {
    matches!(anchor, Some(ticad_model::annot::Anchor::RefPoint { name }) if name == target)
}

fn dim_uses_ref_point(dim: &ticad_model::annot::Dimension, target: &str) -> bool {
    [&dim.a, &dim.b, &dim.c].into_iter().any(|a| is_ref_anchor(a, target))
}

fn format_affected_anchors(dims: usize, leaders: usize) -> Option<String> {
    match (dims, leaders) {
        (0, 0) => None,
        (d, 0) => Some(format!("{d} dimension(s)")),
        (0, l) => Some(format!("{l} leader(s)")),
        (d, l) => Some(format!("{d} dimension(s), {l} leader(s)")),
    }
}

fn cmd_point_rename(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default();
    let new_name = p.str("new_name").unwrap_or_default().trim();
    let board = e.board().map_err(|x| x.0)?;
    let mut next = board.guides.clone();
    next.rename_point(name, new_name)?;
    let mut ops = vec![Op::SetBoardPart(BoardPart::Guides(next))];
    let mut updated_dims = 0usize;
    for dim in &board.dimensions {
        let mut d = dim.clone();
        let changed = rewrite_ref_anchor(&mut d.a, name, new_name)
            | rewrite_ref_anchor(&mut d.b, name, new_name)
            | rewrite_ref_anchor(&mut d.c, name, new_name);
        if changed {
            ops.push(Op::Replace(ticad_model::item::Item::Dimension(d)));
            updated_dims += 1;
        }
    }
    let mut updated_leaders = 0usize;
    for leader in &board.leaders {
        let mut l = leader.clone();
        if rewrite_ref_anchor(&mut l.target, name, new_name) {
            ops.push(Op::Replace(ticad_model::item::Item::Leader(l)));
            updated_leaders += 1;
        }
    }
    e.apply(ops).map_err(|x| x.0)?;
    if let Some(summary) = format_affected_anchors(updated_dims, updated_leaders) {
        Ok(format!("renamed snap point '{name}' to '{new_name}' (updated {summary})"))
    } else {
        Ok(format!("renamed snap point '{name}' to '{new_name}'"))
    }
}

fn cmd_point_move(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default();
    let x = p.length("x").ok_or_else(|| "missing X coordinate".to_string())?;
    let y = p.length("y").ok_or_else(|| "missing Y coordinate".to_string())?;
    edit_guides(e, |g| {
        g.move_point(name, Point::new(x, y))?;
        Ok(format!("moved snap point '{name}'"))
    })
}

fn cmd_point_delete(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default();
    let board = e.board().map_err(|x| x.0)?;
    let lost_dims = board.dimensions.iter().filter(|d| dim_uses_ref_point(d, name)).count();
    let lost_leaders = board.leaders.iter().filter(|l| is_ref_anchor(&l.target, name)).count();
    edit_guides(e, |g| {
        g.remove_point(name)?;
        if let Some(summary) = format_affected_anchors(lost_dims, lost_leaders) {
            Ok(format!("deleted snap point '{name}' ({summary} lost their anchor)"))
        } else {
            Ok(format!("deleted snap point '{name}'"))
        }
    })
}

/// Register the `guide.*` and `snap_point.*` command families.
pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register(
        spec(
            "guide.add",
            "Add guide line",
            "Place a named horizontal, vertical, or 45-degree guide line on the board.",
            vec![
                ParamSpec::required("name", ParamType::Text).doc("Unique guide line name."),
                ParamSpec::required("orientation", ParamType::Text)
                    .doc("Orientation: horizontal, vertical, 45, or -45."),
                ParamSpec::optional("x", ParamType::Length, Value::Length(0))
                    .unit("mm")
                    .doc("Anchor X coordinate on the guide line."),
                ParamSpec::optional("y", ParamType::Length, Value::Length(0))
                    .unit("mm")
                    .doc("Anchor Y coordinate on the guide line."),
                ParamSpec::optional_keep("color", ParamType::Text)
                    .doc("Optional guide colour (e.g. #ff5500)."),
            ],
            "guide.add g1 horizontal 0 10",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_guide_add(e, p))),
    )?;

    reg.register(
        spec(
            "guide.rename",
            "Rename guide line",
            "Rename an existing guide line on the board.",
            vec![
                ParamSpec::required("name", ParamType::Text).doc("Current guide line name."),
                ParamSpec::required("new_name", ParamType::Text).doc("New unique guide line name."),
            ],
            "guide.rename g1 g2",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_guide_rename(e, p))),
    )?;

    reg.register(
        spec(
            "guide.move",
            "Move guide line",
            "Move an existing guide line to a new anchor position.",
            vec![
                ParamSpec::required("name", ParamType::Text).doc("Name of the guide line to move."),
                ParamSpec::required("x", ParamType::Length)
                    .unit("mm")
                    .doc("New anchor X coordinate."),
                ParamSpec::required("y", ParamType::Length)
                    .unit("mm")
                    .doc("New anchor Y coordinate."),
            ],
            "guide.move g1 0 20",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_guide_move(e, p))),
    )?;

    reg.register(
        spec(
            "guide.delete",
            "Delete guide line",
            "Delete a named guide line from the board.",
            vec![ParamSpec::required("name", ParamType::Text).doc("Name of the guide line to delete.")],
            "guide.delete g1",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_guide_delete(e, p))),
    )?;

    let mut list_spec = spec(
        "guide.list",
        "List guides and snap points",
        "List all named guide lines and snap/reference points on the board.",
        Vec::new(),
        "guide.list",
    );
    list_spec.read_only = true;
    reg.register(
        list_spec,
        Box::new(|e: &mut Engine, _| done(cmd_guide_list(e))),
    )?;

    reg.register(
        spec(
            "snap_point.add",
            "Add snap point",
            "Place a named snap and reference point on the board.",
            vec![
                ParamSpec::required("name", ParamType::Text).doc("Unique snap/reference point name."),
                ParamSpec::required("x", ParamType::Length)
                    .unit("mm")
                    .doc("Point X coordinate."),
                ParamSpec::required("y", ParamType::Length)
                    .unit("mm")
                    .doc("Point Y coordinate."),
                ParamSpec::optional_keep("color", ParamType::Text)
                    .doc("Optional point colour (e.g. #00ccff)."),
            ],
            "snap_point.add P1 10 20",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_point_add(e, p))),
    )?;

    reg.register(
        spec(
            "snap_point.rename",
            "Rename snap point",
            "Rename an existing snap or reference point on the board.",
            vec![
                ParamSpec::required("name", ParamType::Text).doc("Current snap point name."),
                ParamSpec::required("new_name", ParamType::Text).doc("New unique snap point name."),
            ],
            "snap_point.rename P1 P2",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_point_rename(e, p))),
    )?;

    reg.register(
        spec(
            "snap_point.move",
            "Move snap point",
            "Move an existing snap or reference point to new coordinates.",
            vec![
                ParamSpec::required("name", ParamType::Text).doc("Name of the snap point to move."),
                ParamSpec::required("x", ParamType::Length)
                    .unit("mm")
                    .doc("New X coordinate."),
                ParamSpec::required("y", ParamType::Length)
                    .unit("mm")
                    .doc("New Y coordinate."),
            ],
            "snap_point.move P1 15 25",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_point_move(e, p))),
    )?;

    reg.register(
        spec(
            "snap_point.delete",
            "Delete snap point",
            "Delete a named snap or reference point from the board.",
            vec![ParamSpec::required("name", ParamType::Text).doc("Name of the snap point to delete.")],
            "snap_point.delete P1",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_point_delete(e, p))),
    )?;

    Ok(())
}
