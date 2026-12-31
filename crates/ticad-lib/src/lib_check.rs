//! Library-wide quality checks (T3.161, REQ_LIB_057, ARCH_LIB_008): every footprint of a library
//! is checked, one task per footprint, with the footprint checker and the user's library rules.
//!
//! The rules are an ordinary rule file (`.kicad_dru` syntax). A rule has a `severity` (`error`
//! when not given), for some constraints a `layer`, and no `condition`. Only `line_width`,
//! `text_height`, `text_thickness` and `silk_clearance` (a silkscreen layer) take a `layer`:
//!
//! | constraint | values | what is checked |
//! |---|---|---|
//! | `silk_clearance` | `(min L)` | silkscreen to the pads of its side |
//! | `courtyard_margin` | `(min L)` | pads and fabrication drawings inside the courtyard |
//! | `line_width` | `(min L)` `(max L)` | the width of drawn lines |
//! | `text_height` | `(min L)` `(max L)` | the height of drawn texts |
//! | `text_thickness` | `(min L)` `(max L)` | the pen of drawn texts |
//! | `required_field` | `(allowed NAME...)` | every named field has a value |
//! | `footprint_name` | `(allowed REGEX...)` | the whole name matches one of the expressions |
//! | `footprint_<defect>` | none | sets the severity of a footprint checker defect |
//!
//! Where several rules of one of the first five kinds cover a layer, the last one applies, as in
//! board rules. Every `required_field` and `footprint_name` rule applies.

use std::path::PathBuf;
use std::sync::Mutex;

use ticad_drc::checks::footprint_def::FootprintDefect;
use ticad_drc::{Severity, Violation};
use ticad_geom::index::{graphic_prims, pad_prims};
use ticad_geom::prim::gap;
use ticad_geom::{ItemRef, P, Prim};
use ticad_model::annot::vars::resolved_graphic;
use ticad_model::netclass::Regex;
use ticad_model::par::TaskCtx;
use ticad_model::{Board, Footprint, Graphic, GraphicGeom, LayerId, Nm, Point};
use ticad_sexpr::Sexpr;

use crate::check::{LibRules, check_named};
use crate::library::{LibError, Library};
use crate::pretty::PrettyLibrary;
use crate::report::{FootprintResult, Issue, Report};

/// The layers a library rule covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleLayer {
    Any,
    Outer,
    Inner,
    One(LayerId),
}

impl RuleLayer {
    fn covers(self, l: LayerId) -> bool {
        let outer = l == LayerId::F_CU || l == LayerId::B_CU;
        match self {
            RuleLayer::Any => true,
            RuleLayer::Outer => outer,
            RuleLayer::Inner => l.is_copper() && !outer,
            RuleLayer::One(x) => x == l,
        }
    }
}

/// What a library rule asks of a footprint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Demand {
    SilkClearance(Nm),
    CourtyardMargin(Nm),
    LineWidth(Option<Nm>, Option<Nm>),
    TextHeight(Option<Nm>, Option<Nm>),
    TextThickness(Option<Nm>, Option<Nm>),
    RequiredFields(Vec<String>),
    Name(Vec<String>),
}

/// One of the user's library rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryRule {
    pub name: String,
    pub severity: Severity,
    pub layer: RuleLayer,
    pub demand: Demand,
}

const LIMITS: [&str; 5] = ["silk_clearance", "courtyard_margin", "line_width", "text_height", "text_thickness"];
const LISTS: [&str; 2] = ["required_field", "footprint_name"];

impl LibRules {
    /// The rules of a library rule file, or every problem of the file.
    pub fn parse(text: &str) -> Result<LibRules, Vec<String>> {
        let problems = validate(text);
        if !problems.is_empty() {
            return Err(problems);
        }
        let (parsed, dropped) = ticad_rules::file::parse_rules_checked(text);
        if !dropped.is_empty() {
            return Err(dropped);
        }
        let mut out = LibRules::default();
        let mut problems = Vec::new();
        for r in parsed.into_iter().filter(|r| r.enabled) {
            let severity = match r.severity {
                ticad_rules::Severity::Ignore => Severity::Ignore,
                ticad_rules::Severity::Warning => Severity::Warning,
                ticad_rules::Severity::Error => Severity::Error,
            };
            let kind = r.kind.as_str();
            if let Some(d) = FootprintDefect::ALL.into_iter().find(|d| d.id() == kind) {
                out.severities.insert(d, severity);
                continue;
            }
            for (layer, v) in &r.values.0 {
                let layer = match layer {
                    ticad_rules::LayerSel::Any => RuleLayer::Any,
                    ticad_rules::LayerSel::Outer => RuleLayer::Outer,
                    ticad_rules::LayerSel::Inner => RuleLayer::Inner,
                    ticad_rules::LayerSel::One(l) => RuleLayer::One(*l),
                };
                if v.min.zip(v.max).is_some_and(|(min, max)| min > max) {
                    problems.push(format!("rule \"{}\": the minimum of {kind} is greater than its maximum", r.name));
                }
                let demand = match kind {
                    "silk_clearance" => Demand::SilkClearance(v.min.unwrap_or(0)),
                    "courtyard_margin" => Demand::CourtyardMargin(v.min.unwrap_or(0)),
                    "line_width" => Demand::LineWidth(v.min, v.max),
                    "text_height" => Demand::TextHeight(v.min, v.max),
                    "text_thickness" => Demand::TextThickness(v.min, v.max),
                    "required_field" => Demand::RequiredFields(r.choices.clone()),
                    _ => Demand::Name(r.choices.clone()),
                };
                out.rules.push(LibraryRule { name: r.name.clone(), severity, layer, demand });
            }
        }
        if problems.is_empty() { Ok(out) } else { Err(problems) }
    }

    /// The rule of the kind `of` picks that applies on layer `l`: the last that covers it, unless
    /// that one is ignored.
    fn limit<T>(&self, l: Option<LayerId>, of: impl Fn(&Demand) -> Option<T>) -> Option<(&LibraryRule, T)> {
        self.rules
            .iter()
            .rev()
            .filter(|r| l.is_none_or(|l| r.layer.covers(l)))
            .find_map(|r| of(&r.demand).map(|v| (r, v)))
            .filter(|(r, _)| r.severity != Severity::Ignore)
    }
}

/// `text` with every comment (from `#` to the end of its line, outside strings) removed.
fn without_comments(text: &str) -> String {
    let (mut out, mut string, mut escape, mut comment) = (String::with_capacity(text.len()), false, false, false);
    for c in text.chars() {
        if comment {
            comment = c != '\n';
        } else if string {
            string = escape || c != '"';
            escape = !escape && c == '\\';
        } else {
            string = c == '"';
            comment = c == '#';
        }
        if !comment {
            out.push(c);
        }
    }
    out
}

/// What the rule file reader would pass over in silence, and what has no meaning for a library.
fn validate(text: &str) -> Vec<String> {
    let root = match ticad_sexpr::parse(&format!("(rules {})", without_comments(text))) {
        Ok(root) => root,
        Err(e) => return vec![format!("syntax error: {e}")],
    };
    let mut out = Vec::new();
    for form in root.args() {
        if form.is("rule") {
            validate_rule(form, &mut out);
        } else if !form.is("version") {
            let head = form.head().or_else(|| form.as_str()).unwrap_or("?");
            out.push(format!("unknown form `{head}`: a rule file holds (version 1) and (rule ...) forms"));
        }
    }
    out
}

fn validate_rule(rule: &Sexpr, out: &mut Vec<String>) {
    let name = rule.arg(0).and_then(Sexpr::as_str).unwrap_or("");
    let mut bad = |m: String| out.push(format!("rule \"{name}\": {m}"));
    if rule.child("condition").is_some() {
        bad("a library rule takes no condition".to_owned());
    }
    if let Some(s) = rule.child_str("severity")
        && !["error", "warning", "ignore"].contains(&s)
    {
        bad(format!("unknown severity `{s}`: use error, warning or ignore"));
    }
    let layer = rule.child_str("layer");
    if let Some(l) = layer
        && !["outer", "inner"].contains(&l)
        && LayerId::from_name(l).is_none()
    {
        bad(format!("unknown layer `{l}`"));
    }
    if rule.child("constraint").is_none() {
        bad("it has no constraint".to_owned());
    }
    for c in rule.children("constraint") {
        let kind = c.arg(0).and_then(Sexpr::as_str).unwrap_or("");
        let values = c.args().get(1..).unwrap_or_default();
        if LIMITS.contains(&kind) {
            if layer.is_some() && kind == "courtyard_margin" {
                bad(format!("{kind} takes no layer"));
            }
            // On any other layer the rule would never apply.
            if let Some(l) = layer
                && kind == "silk_clearance"
                && (["outer", "inner"].contains(&l)
                    || LayerId::from_name(l).is_some_and(|l| l != LayerId::F_SILKS && l != LayerId::B_SILKS))
            {
                bad(format!("{kind} takes only a silkscreen layer, not `{l}`"));
            }
            let one_sided = ["silk_clearance", "courtyard_margin"].contains(&kind);
            for v in values {
                let head = v.head().unwrap_or("?");
                if head != "min" && (one_sided || head != "max") {
                    bad(format!("{kind} takes {}, not `{head}`", if one_sided { "(min ...)" } else { "(min ...) and (max ...)" }));
                } else if !v.arg(0).and_then(Sexpr::as_str).is_some_and(is_length) {
                    bad(format!("{kind} {head} needs a length with a unit (mm, mil, in or um), such as 0.15mm"));
                }
            }
            if values.is_empty() {
                bad(format!("{kind} needs {}", if one_sided { "(min ...)" } else { "a min or max value" }));
            }
        } else if LISTS.contains(&kind) {
            if layer.is_some() {
                bad(format!("{kind} takes no layer"));
            }
            let words: Vec<&str> = values.iter().filter(|v| v.is("allowed")).flat_map(|v| v.args()).filter_map(Sexpr::as_str).collect();
            if words.is_empty() || values.iter().any(|v| !v.is("allowed")) {
                bad(format!("{kind} takes (allowed ...) with at least one word"));
            }
            if kind == "footprint_name" {
                for w in words {
                    if let Err(e) = Regex::new_full(w) {
                        bad(format!("invalid name pattern `{w}`: {e}"));
                    }
                }
            }
        } else if FootprintDefect::ALL.iter().any(|d| d.id() == kind) {
            if layer.is_some() || !values.is_empty() {
                bad(format!("{kind} takes no layer and no values, only a severity"));
            }
        } else {
            bad(format!(
                "unknown constraint `{kind}`: a library rule has {}, {} or a footprint checker defect",
                LIMITS.join(", "),
                LISTS.join(", ")
            ));
        }
    }
}

fn is_length(s: &str) -> bool {
    ["mm", "mil", "in", "um"]
        .iter()
        .find_map(|u| s.strip_suffix(u))
        .and_then(|n| n.parse::<f64>().ok())
        .is_some_and(|n| n.is_finite() && n >= 0.0)
}

/// Whether the field `name` of `f` has a value.
fn has_field(f: &Footprint, name: &str) -> bool {
    let set = |s: &str| !s.trim().is_empty() && s.trim() != "~";
    match name.to_ascii_lowercase().as_str() {
        "description" if set(&f.description) => true,
        "keywords" => set(&f.keywords),
        "datasheet" if set(&f.datasheet) => true,
        _ => f.fields.iter().any(|x| x.name.eq_ignore_ascii_case(name) && set(&x.text)),
    }
}

fn centre(g: &Graphic) -> Point {
    let r = ticad_model::geom::graphic_bbox(g);
    Point::new((r.min.x + r.max.x) / 2, (r.min.y + r.max.y) / 2)
}

/// A point of a primitive's own area.
fn point_of(p: &Prim) -> Option<P> {
    match p {
        Prim::Cap { a, .. } => Some(*a),
        Prim::Poly { pts } => pts.first().copied(),
        Prim::Arc { c, rad, a0, .. } => Some(P::new(c.x + rad * a0.cos(), c.y + rad * a0.sin())),
    }
}

/// Whether `p` is inside the rings, a ring inside a ring being a hole.
fn inside(rings: &[Vec<Point>], p: P) -> bool {
    let mut odd = false;
    for ring in rings {
        for (i, a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            let (ay, by) = (a.y as f64, b.y as f64);
            if (ay > p.y) != (by > p.y) && p.x < a.x as f64 + (p.y - ay) / (by - ay) * (b.x - a.x) as f64 {
                odd = !odd;
            }
        }
    }
    odd
}

fn smallest_gap(a: &[Prim], b: &[Prim]) -> f64 {
    a.iter().flat_map(|p| b.iter().map(move |q| gap(p, q))).fold(f64::INFINITY, f64::min)
}

/// The violations of the user's rules by footprint 0 of `b`, whose name is `name`.
pub(crate) fn rule_violations(b: &Board, name: &str, rules: &LibRules) -> Vec<Violation> {
    let mut out = Vec::new();
    if rules.rules.is_empty() {
        return out;
    }
    let f = &b.footprints[0];
    let mut add = |r: &LibraryRule,
                   kind: &'static str,
                   what: String,
                   items: Vec<ItemRef>,
                   pos: Point,
                   layer: Option<LayerId>,
                   required: Option<Nm>,
                   actual: Option<Nm>| {
        let message = format!("{}: {what}", r.name);
        out.push(Violation::new(b, kind, message, items, pos, layer, required, actual).with_severity(r.severity));
    };
    let whole = || vec![ItemRef::Footprint(0)];

    for r in rules.rules.iter().filter(|r| r.severity != Severity::Ignore) {
        match &r.demand {
            Demand::Name(patterns) if !name.is_empty() => {
                if !patterns.iter().any(|p| Regex::new_full(p).is_ok_and(|p| p.is_match(name))) {
                    let what = format!("the name does not match {}", patterns.join(" or "));
                    add(r, "library_footprint_name", what, whole(), f.pos, None, None, None);
                }
            }
            Demand::RequiredFields(fields) => {
                for field in fields.iter().filter(|n| !has_field(f, n)) {
                    let what = format!("field \"{field}\" is missing");
                    add(r, "library_required_field", what, whole(), f.pos, None, None, None);
                }
            }
            _ => {}
        }
    }

    // The limit broken, if any.
    let broken = |v: Nm, min: Option<Nm>, max: Option<Nm>| min.filter(|&m| v < m).or_else(|| max.filter(|&m| v > m));
    let drawn: Vec<(usize, std::borrow::Cow<'_, Graphic>)> =
        f.board_graphics().map(|(i, g)| (i, resolved_graphic(b, Some(f), g))).collect();
    for (i, g) in &drawn {
        let l = Some(g.layer);
        let items = || vec![ItemRef::FpGraphic { fp: 0, idx: *i as u32 }];
        if let GraphicGeom::Text { item, .. } = &g.geom {
            if item.text.is_empty() {
                continue;
            }
            let heights = rules.limit(l, |d| match d {
                Demand::TextHeight(min, max) => Some((*min, *max)),
                _ => None,
            });
            if let Some((r, (min, max))) = heights
                && let Some(required) = broken(item.size.0, min, max)
            {
                let what = format!("height of text \"{}\"", item.text);
                add(r, "library_text_height", what, items(), item.at, l, Some(required), Some(item.size.0));
            }
            let pens = rules.limit(l, |d| match d {
                Demand::TextThickness(min, max) => Some((*min, *max)),
                _ => None,
            });
            if let Some((r, (min, max))) = pens
                && let Some(required) = broken(item.thickness, min, max)
            {
                let what = format!("thickness of text \"{}\"", item.text);
                add(r, "library_text_thickness", what, items(), item.at, l, Some(required), Some(item.thickness));
            }
        } else if g.width > 0 || !g.filled {
            let widths = rules.limit(l, |d| match d {
                Demand::LineWidth(min, max) => Some((*min, *max)),
                _ => None,
            });
            if let Some((r, (min, max))) = widths
                && let Some(required) = broken(g.width, min, max)
            {
                add(r, "library_line_width", "line width".to_owned(), items(), centre(g), l, Some(required), Some(g.width));
            }
        }
    }

    for (silk, mask, copper) in [
        (LayerId::F_SILKS, LayerId::F_MASK, LayerId::F_CU),
        (LayerId::B_SILKS, LayerId::B_MASK, LayerId::B_CU),
    ] {
        let Some((r, min)) = rules.limit(Some(silk), |d| match d {
            Demand::SilkClearance(min) => Some(*min),
            _ => None,
        }) else {
            continue;
        };
        let pads: Vec<(usize, Vec<Prim>)> = f
            .pads
            .iter()
            .enumerate()
            .filter(|(_, p)| p.layers.contains(mask) || p.layers.contains(copper))
            .map(|(j, p)| (j, if p.layers.contains(copper) { pad_prims(&p.on_layer(copper)) } else { pad_prims(p) }))
            .collect();
        for (i, g) in drawn.iter().filter(|(_, g)| g.layer == silk) {
            let prims = graphic_prims(g);
            // One violation per drawing: its nearest pad.
            let nearest = pads
                .iter()
                .map(|(j, pad)| (smallest_gap(&prims, pad), *j))
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let Some((distance, j)) = nearest.filter(|(d, _)| d.is_finite()) else { continue };
            let actual = distance.max(0.0).round() as Nm;
            if actual < min {
                let items = vec![ItemRef::FpGraphic { fp: 0, idx: *i as u32 }, ItemRef::Pad { fp: 0, pad: j as u32 }];
                let what = format!("silkscreen to pad {}", f.pads[j].number);
                add(r, "library_silk_clearance", what, items, f.pads[j].pos, Some(silk), Some(min), Some(actual));
            }
        }
    }

    let Some((r, min)) = rules.limit(None, |d| match d {
        Demand::CourtyardMargin(min) => Some(*min),
        _ => None,
    }) else {
        return out;
    };
    for (courtyard, copper, fab) in
        [(LayerId::F_CRTYD, LayerId::F_CU, LayerId::F_FAB), (LayerId::B_CRTYD, LayerId::B_CU, LayerId::B_FAB)]
    {
        // A missing or open courtyard is the footprint checker's to report.
        let Some(area) = f.courtyard(courtyard) else { continue };
        let edges: Vec<Prim> = area
            .rings
            .iter()
            .flat_map(|ring| ring.iter().enumerate().map(|(i, a)| Prim::cap(*a, ring[(i + 1) % ring.len()], 0)))
            .collect();
        let margin = |prims: &[Prim]| -> Option<Nm> {
            prims
                .iter()
                .filter_map(|p| {
                    let d = smallest_gap(std::slice::from_ref(p), &edges);
                    let within = point_of(p).is_some_and(|at| inside(&area.rings, at));
                    let d = if within { d.max(0.0) } else { 0.0 };
                    d.is_finite().then(|| d.round() as Nm)
                })
                .min()
        };
        let pads = f.pads.iter().enumerate().filter(|(_, p)| p.layers.contains(copper)).map(|(j, p)| {
            (ItemRef::Pad { fp: 0, pad: j as u32 }, format!("pad {}", p.number), p.pos, pad_prims(&p.on_layer(copper)))
        });
        let body = drawn
            .iter()
            .filter(|(_, g)| g.layer == fab && !matches!(g.geom, GraphicGeom::Text { .. }))
            .map(|(i, g)| (ItemRef::FpGraphic { fp: 0, idx: *i as u32 }, "body outline".to_owned(), centre(g), graphic_prims(g)));
        for (item, what, pos, prims) in pads.chain(body) {
            if let Some(actual) = margin(&prims).filter(|&a| a < min) {
                let what = format!("courtyard margin of {what}");
                add(r, "library_courtyard_margin", what, vec![item], pos, Some(courtyard), Some(min), Some(actual));
            }
        }
    }
    out
}

/// A `.pretty` directory read without keeping what was read, so that checking a large library
/// holds only the footprints being worked on. Read-only.
pub struct Uncached(PathBuf);

impl Uncached {
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        Self(dir.into())
    }
}

impl Library<Footprint> for Uncached {
    fn list(&self) -> Result<Vec<String>, LibError> {
        // A directory that is not there is not an empty library.
        std::fs::read_dir(&self.0)?;
        PrettyLibrary::open(&self.0).list()
    }

    fn load(&self, name: &str) -> Result<Footprint, LibError> {
        PrettyLibrary::open(&self.0).load(name)
    }

    fn save(&self, _: &str, _: &Footprint) -> Result<(), LibError> {
        Err(LibError::ReadOnly(self.0.display().to_string()))
    }

    fn delete(&self, _: &str) -> Result<(), LibError> {
        Err(LibError::ReadOnly(self.0.display().to_string()))
    }

    fn is_read_only(&self) -> bool {
        true
    }
}

/// Load every footprint of `library` in a task of its own and give it to `work`, which keeps what
/// it needs of it. The results are in name order whatever the number of threads.
pub(crate) fn each_footprint<L, T>(
    library: &L,
    ctx: &dyn TaskCtx,
    work: impl Fn(&str, Result<Footprint, LibError>) -> T + Sync,
) -> Result<Vec<T>, LibError>
where
    L: Library<Footprint> + Sync + ?Sized,
    T: Send,
{
    let mut names = library.list()?;
    names.sort();
    let slots: Vec<Mutex<Option<T>>> = names.iter().map(|_| Mutex::new(None)).collect();
    ctx.run_tasks(names.len(), &|i| {
        let out = work(&names[i], library.load(&names[i]));
        *slots[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(out);
    });
    slots
        .into_iter()
        .map(|s| s.into_inner().unwrap_or_else(|e| e.into_inner()))
        .collect::<Option<Vec<T>>>()
        .ok_or_else(|| LibError::Io(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled")))
}

/// Check every footprint of `library` against `rules`, one task per footprint. A footprint that
/// cannot be read is reported as such. The caller names the library in the report.
pub fn check_library<L>(library: &L, rules: &LibRules, ctx: &dyn TaskCtx) -> Result<Report, LibError>
where
    L: Library<Footprint> + Sync + ?Sized,
{
    let footprints = each_footprint(library, ctx, |name, loaded| match loaded {
        Ok(f) => {
            let issues = check_named(&f, name, rules).iter().map(Issue::of).collect();
            FootprintResult { name: name.to_owned(), error: None, issues }
        }
        Err(e) => FootprintResult { name: name.to_owned(), error: Some(e.to_string()), issues: Vec::new() },
    })?;
    Ok(Report { library: String::new(), footprints })
}
