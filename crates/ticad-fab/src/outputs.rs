//! User-defined outputs: BOMs and placement lists described by templates in a project config
//! (`ticad.toml` next to the board). No vendor format is built in; a vendor's BOM or
//! pick-and-place layout is just a config (see `examples/outputs/`).
//!
//! ```toml
//! [fields]                       # netlist fields copied onto footprints at import
//! carry  = ["*"]                 # glob patterns (default: all)
//! ignore = ["description"]
//!
//! [[output]]
//! file      = "{board}-bom.csv"
//! kind      = "bom"              # bom: one row per group; placement: one row per part
//! group_by  = ["{value}", "{footprint}"]
//! skip      = ["dnp", "exclude_from_bom"]
//! sort      = "{ref}"
//! separator = ","
//! quote     = "needed"           # always | needed | never
//! columns   = [["Qty", "{qty}"], ["Refs", "{refs}"], ["Value", "{value}"], ["MPN", "{field:mpn}"]]
//! ```
//!
//! Placeholders: `{ref}` (in a BOM row: the first), `{refs}` (natural order, joined with
//! `refs_separator`), `{qty}` (parts fitted: DNP ones count 0), `{value}` (the netlist's value),
//! `{footprint}` (Lib:Name), `{footprint_name}`, `{lib}`, `{field:NAME}` / `{field:NAME|default}`
//! (empty when missing), `{board}`; placement only: `{x}`, `{y}` (mm, y down), `{y_up}` (mm, y up
//! as KiCad pos files), `{rot}` (0..360), `{rot180}` (-180..180], `{side}` (top/bottom),
//! `{side:Top|Bottom}`. Numbers take a precision, `{x:.4}`. `{{` and `}}` are literal braces.
//!
//! The board is read as the active variant resolves it (`Board::resolved`): a part's fitted
//! state (for `dnp` in `skip` and `{qty}`) and its field values (`{value}`, `{field:NAME}`) come
//! from the variant, while geometry and designators do not change. With no variant active the
//! board is read as it stands.
//! Each placeholder takes only its own kind of argument; anything else is an error at load.
//!
//! Rules: rows are in natural order of `sort` (R2 before R10). In a BOM, a column that is not
//! part of the grouping (it does not use `{ref}`, `{refs}` or `{qty}`) must be the same for every
//! part of a row, else rendering fails naming the parts (add it to `group_by`); without
//! `group_by` every part is its own row. Placement placeholders are refused in a BOM, and with
//! `quote = "never"` a cell that would need quoting is an error. Output is UTF-8, a header row,
//! `\n` line endings, no byte-order mark, and identical for identical input.

use serde::Deserialize;
use std::path::{Path, PathBuf};
use ticad_model::units::Point;
use ticad_model::{Board, Footprint, LayerId};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub fields: Fields,
    #[serde(default, rename = "output")]
    pub outputs: Vec<OutputSpec>,
}

/// Which netlist component fields are copied onto footprints.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fields {
    #[serde(default = "all")]
    pub carry: Vec<String>,
    #[serde(default)]
    pub ignore: Vec<String>,
}

fn all() -> Vec<String> {
    vec!["*".into()]
}

impl Default for Fields {
    fn default() -> Self {
        Fields { carry: all(), ignore: Vec::new() }
    }
}

impl Fields {
    /// Should netlist field `name` be copied onto the footprint? Reference, Value and
    /// Footprint are the footprint's own and never copied.
    pub fn carries(&self, name: &str) -> bool {
        let n = name.to_ascii_lowercase();
        if matches!(n.as_str(), "reference" | "value" | "footprint") {
            return false;
        }
        let m = |p: &String| ticad_model::glob_match(&p.to_ascii_lowercase(), &n);
        self.carry.iter().any(m) && !self.ignore.iter().any(m)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Bom,
    Placement,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quote {
    Always,
    #[default]
    Needed,
    Never,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputSpec {
    /// File name template, e.g. "{board}-bom.csv".
    pub file: String,
    #[serde(default)]
    pub kind: Kind,
    /// (header, value template) per column.
    pub columns: Vec<(String, String)>,
    /// BOM: parts whose templates render equal share a row (none: one row per part).
    #[serde(default)]
    pub group_by: Vec<String>,
    /// Footprint attributes that leave a part out (dnp, exclude_from_bom, exclude_from_pos_files,
    /// smd, through_hole, board_only).
    #[serde(default)]
    pub skip: Vec<String>,
    /// Row order (natural order of this template; default "{ref}").
    #[serde(default)]
    pub sort: Option<String>,
    #[serde(default = "comma")]
    pub separator: String,
    #[serde(default)]
    pub quote: Quote,
    /// BOM: separator inside `{refs}` (default ",").
    #[serde(default = "comma")]
    pub refs_separator: String,
    /// A label for the output (not used in the file).
    #[serde(default)]
    pub name: Option<String>,
    /// Coordinate origin for placement outputs (`absolute` default, `user`, `aux`, `placement`, or `drill`).
    #[serde(default)]
    pub origin: Option<String>,
}

fn comma() -> String {
    ",".into()
}

/// Load `path` (TOML).
pub fn load(path: &Path) -> Result<Config, String> {
    let s = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    toml::from_str(&s).map_err(|e| format!("{}: {e}", path.display()))
}

/// The project config next to a board: `ticad.toml` in its folder, if any.
pub fn project_config_path(board: &Path) -> Option<PathBuf> {
    
    board.parent().map(|d| d.join("ticad.toml")).filter(|p| p.exists())
}

/// One template, parsed.
enum Seg {
    Lit(String),
    Key { key: String, arg: Option<String> },
}

fn parse(t: &str) -> Result<Vec<Seg>, String> {
    let mut out = Vec::new();
    let mut lit = String::new();
    let cs: Vec<char> = t.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        match cs[i] {
            '{' if cs.get(i + 1) == Some(&'{') => {
                lit.push('{');
                i += 2;
            }
            '}' if cs.get(i + 1) == Some(&'}') => {
                lit.push('}');
                i += 2;
            }
            '{' => {
                let end = cs[i..].iter().position(|&c| c == '}').ok_or_else(|| format!("unclosed {{ in \"{t}\""))? + i;
                let inner: String = cs[i + 1..end].iter().collect();
                if !lit.is_empty() {
                    out.push(Seg::Lit(std::mem::take(&mut lit)));
                }
                let (key, arg) = match inner.split_once(':') {
                    Some((k, a)) => (k.to_owned(), Some(a.to_owned())),
                    None => (inner.clone(), None),
                };
                const KEYS: [&str; 18] = ["ref", "refs", "qty", "value", "footprint", "footprint_name", "lib", "field", "board", "x", "y", "y_up", "rot", "rot180", "side", "layer", "fitted", "dnp"];
                if !KEYS.contains(&key.as_str()) {
                    return Err(format!("unknown placeholder {{{key}}} in \"{t}\""));
                }
                let bad = |why: &str| Err(format!("{{{inner}}}: {why} (in \"{t}\")"));
                match (key.as_str(), arg.as_deref()) {
                    ("field", None) | ("field", Some("")) => return bad("needs a field name, e.g. {field:mpn}"),
                    ("field", _) => {}
                    ("x" | "y" | "y_up" | "rot" | "rot180", Some(a)) if !(a.starts_with('.') && a[1..].parse::<u8>().is_ok()) => {
                        return bad("a number takes a precision like :.4");
                    }
                    ("side" | "layer", Some(a)) if a.split('|').count() != 2 => return bad("takes TOP|BOTTOM, e.g. {side:Top|Bottom}"),
                    ("fitted" | "dnp", Some(a)) if a.split('|').count() != 2 => return bad("takes YES|NO, e.g. {fitted:Yes|No}"),
                    ("x" | "y" | "y_up" | "rot" | "rot180" | "side" | "layer" | "fitted" | "dnp", _) => {}
                    (_, Some(_)) => return bad("takes no argument"),
                    _ => {}
                }
                out.push(Seg::Key { key, arg });
                i = end + 1;
            }
            c => {
                lit.push(c);
                i += 1;
            }
        }
    }
    if !lit.is_empty() {
        out.push(Seg::Lit(lit));
    }
    Ok(out)
}

/// What a template is rendered against: one part, or a BOM group of parts.
struct Ctx<'a> {
    board: &'a str,
    parts: &'a [&'a Footprint],
    refs_sep: &'a str,
    origin: Point,
}

fn num(v: f64, arg: Option<&str>) -> String {
    match arg.and_then(|a| a.strip_prefix('.')).and_then(|p| p.parse::<usize>().ok()) {
        Some(p) => format!("{v:.p$}"),
        None => {
            let s = format!("{v:.6}");
            let s = s.trim_end_matches('0').trim_end_matches('.');
            if s == "-0" { "0".into() } else { s.into() }
        }
    }
}

fn render(segs: &[Seg], c: &Ctx) -> String {
    let f = c.parts[0];
    let mut o = String::new();
    for s in segs {
        match s {
            Seg::Lit(l) => o.push_str(l),
            Seg::Key { key, arg } => {
                let a = arg.as_deref();
                let mm = |n: i64| n as f64 / 1e6;
                let rot = f.angle.rem_euclid(360.0);
                let v = match key.as_str() {
                    "board" => c.board.to_owned(),
                    "ref" => f.reference.clone(),
                    "refs" => c.parts.iter().map(|p| p.reference.as_str()).collect::<Vec<_>>().join(c.refs_sep),
                    "qty" => c.parts.iter().filter(|p| !p.has_attr("dnp")).count().to_string(),
                    "value" => f.value.clone(),
                    "footprint" => f.lib_id.clone(),
                    "footprint_name" => f.lib_id.rsplit(':').next().unwrap_or("").to_owned(),
                    "lib" => f.lib_id.split_once(':').map_or("", |x| x.0).to_owned(),
                    "field" => {
                        let (name, dflt) = a.unwrap_or("").split_once('|').map_or((a.unwrap_or(""), ""), |(n, d)| (n, d));
                        f.prop(name).filter(|v| !v.is_empty()).unwrap_or(dflt).to_owned()
                    }
                    "x" => {
                        let rel = crate::origin::relative_point(f.pos, c.origin);
                        num(mm(rel.x), a)
                    }
                    "y" => {
                        let rel = crate::origin::relative_point(f.pos, c.origin);
                        num(mm(rel.y), a)
                    }
                    "y_up" => {
                        let rel = crate::origin::relative_point(f.pos, c.origin);
                        num(-mm(rel.y), a)
                    }
                    "rot" => num(rot, a),
                    "rot180" => num(if rot > 180.0 { rot - 360.0 } else { rot }, a),
                    "side" | "layer" => {
                        let bottom = f.layer == LayerId::B_CU;
                        match a.and_then(|x| x.split_once('|')) {
                            Some((top, bot)) => (if bottom { bot } else { top }).to_owned(),
                            None => (if bottom { "bottom" } else { "top" }).to_owned(),
                        }
                    }
                    "fitted" => {
                        let is_fitted = !f.has_attr("dnp");
                        match a.and_then(|x| x.split_once('|')) {
                            Some((yes, no)) => (if is_fitted { yes } else { no }).to_owned(),
                            None => (if is_fitted { "yes" } else { "no" }).to_owned(),
                        }
                    }
                    "dnp" => {
                        let is_dnp = f.has_attr("dnp");
                        match a.and_then(|x| x.split_once('|')) {
                            Some((yes, no)) => (if is_dnp { yes } else { no }).to_owned(),
                            None => (if is_dnp { "dnp" } else { "" }).to_owned(),
                        }
                    }
                    _ => String::new(),
                };
                o.push_str(&v);
            }
        }
    }
    o
}

fn cell(s: &str, sep: &str, q: Quote) -> Result<String, String> {
    let needs = s.contains(sep) || s.contains('"') || s.contains('\n') || s.contains('\r');
    Ok(match q {
        Quote::Always => format!("\"{}\"", s.replace('"', "\"\"")),
        Quote::Needed if needs => format!("\"{}\"", s.replace('"', "\"\"")),
        Quote::Never if needs => return Err(format!("{s:?} contains the separator, a quote or a line break, and quote = \"never\"")),
        _ => s.to_owned(),
    })
}

/// Render one output: (file name, contents).
pub fn render_output(b: &Board, board_name: &str, spec: &OutputSpec) -> Result<(String, String), String> {
    render_output_for_board(b, board_name, &crate::framework::Settings::new(), spec)
}

/// Render one output from a [`Snapshot`] and generator [`Settings`], applying `variant` and
/// `not_fitted` settings via [`crate::variant::components_for_output`].
pub fn render_output_with_settings(
    snapshot: &crate::framework::Snapshot,
    settings: &crate::framework::Settings,
    spec: &OutputSpec,
) -> Result<(String, String), String> {
    let view = crate::variant::components_for_output(snapshot, settings)?;
    render_output_from_components(&snapshot.board, &snapshot.name, &view, spec)
}

fn render_output_for_board(
    b: &Board,
    board_name: &str,
    settings: &crate::framework::Settings,
    spec: &OutputSpec,
) -> Result<(String, String), String> {
    let view = crate::variant::components_for_board(b, settings)?;
    render_output_from_components(b, board_name, &view, spec)
}

fn render_output_from_components(
    b: &Board,
    board_name: &str,
    view: &[crate::variant::OutputComponent],
    spec: &OutputSpec,
) -> Result<(String, String), String> {
    let cols: Vec<(String, Vec<Seg>)> = spec.columns.iter().map(|(h, t)| parse(t).map(|s| (h.clone(), s))).collect::<Result<_, _>>()?;
    let group: Vec<Vec<Seg>> = if spec.group_by.is_empty() { vec![parse("{ref}")?] } else { spec.group_by.iter().map(|t| parse(t)).collect::<Result<_, _>>()? };
    // Placement placeholders mean nothing for a BOM row.
    if spec.kind == Kind::Bom {
        for t in spec.columns.iter().map(|(_, t)| t).chain(spec.group_by.iter()).chain(spec.sort.iter()) {
            for k in ["{x", "{y", "{y_up", "{rot", "{side", "{layer"] {
                if t.contains(&format!("{k}}}")) || t.contains(&format!("{k}:")) {
                    return Err(format!("{}: {k}}} is a placement placeholder; a BOM row has no position (in \"{t}\")", spec.file));
                }
            }
        }
    }
    let sort = parse(spec.sort.as_deref().unwrap_or("{ref}"))?;
    let origin_mode = match spec.origin.as_deref() {
        Some(s) => crate::origin::OutputOrigin::parse(s)?,
        None => crate::origin::OutputOrigin::Absolute,
    };
    let origin = crate::origin::resolve_placement_origin(b, origin_mode);
    let file = render(&parse(&spec.file)?, &Ctx { board: board_name, parts: &[&dummy()], refs_sep: ",", origin: Point::ZERO });
    let parts: Vec<&Footprint> = view
        .iter()
        .map(|c| &c.footprint)
        .filter(|f| !f.reference.is_empty() && !f.reference.starts_with('#'))
        .filter(|f| !spec.skip.iter().any(|a| f.has_attr(a)))
        .collect();
    let sep = spec.separator.as_str();
    if spec.quote == Quote::Never && spec.refs_separator.contains(sep) && spec.columns.iter().any(|(_, t)| t.contains("{refs}")) {
        return Err(format!("{}: quote = \"never\" with {{refs}} joined by the column separator \"{sep}\" would split rows; set refs_separator or quote", spec.file));
    }
    // Columns describing the whole row (vs. each part, which must then agree).
    let row_level: Vec<bool> = spec.columns.iter().map(|(_, t)| t.contains("{ref}") || t.contains("{refs}") || t.contains("{qty}")).collect();
    let mut mixed: Option<String> = None;
    let mut rows: Vec<(Vec<(String, u64)>, String)> = Vec::new();
    let mut bad_cell: Option<String> = None;
    let mut push = |ps: &[&Footprint]| {
        let c = Ctx { board: board_name, parts: ps, refs_sep: &spec.refs_separator, origin };
        let mut cells = Vec::new();
        for (_, t) in &cols {
            match cell(&render(t, &c), sep, spec.quote) {
                Ok(x) => cells.push(x),
                Err(e) => {
                    bad_cell.get_or_insert(format!("{}: {}: {e}", spec.file, ps[0].reference));
                    cells.push(String::new());
                }
            }
        }
        rows.push((crate::natural_key(&render(&sort, &c)), cells.join(sep)));
    };
    match spec.kind {
        Kind::Placement => {
            for f in &parts {
                push(std::slice::from_ref(f));
            }
        }
        Kind::Bom => {
            let mut groups: Vec<(Vec<String>, Vec<&Footprint>)> = Vec::new();
            for f in &parts {
                let one = [*f];
                let c = Ctx { board: board_name, parts: &one, refs_sep: ",", origin: Point::ZERO };
                let k: Vec<String> = group.iter().map(|g| render(g, &c)).collect();
                match groups.iter_mut().find(|(gk, _)| *gk == k) {
                    Some((_, v)) => v.push(f),
                    None => groups.push((k, vec![f])),
                }
            }
            for (_, mut v) in groups {
                v.sort_by_key(|f| crate::natural_key(&f.reference));
                if mixed.is_none() {
                    for (ci, (h, t)) in cols.iter().enumerate() {
                        if row_level[ci] {
                            continue;
                        }
                        let vals: Vec<(String, String)> = v
                            .iter()
                            .map(|f| {
                                let one = [*f];
                                (f.reference.clone(), render(t, &Ctx { board: board_name, parts: &one, refs_sep: ",", origin: Point::ZERO }))
                            })
                            .collect();
                        if vals.iter().any(|(_, x)| *x != vals[0].1) {
                            mixed = Some(format!(
                                "{}: column \"{h}\" differs within one row ({}); add it to group_by",
                                spec.file,
                                vals.iter().map(|(r, x)| format!("{r}={x:?}")).collect::<Vec<_>>().join(", ")
                            ));
                            break;
                        }
                    }
                }
                push(&v);
            }
        }
    }
    if let Some(m) = mixed.or(bad_cell) {
        return Err(m);
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = String::new();
    let head: Vec<String> = cols.iter().map(|(h, _)| cell(h, sep, spec.quote)).collect::<Result<_, _>>().map_err(|e| format!("{}: header: {e}", spec.file))?;
    out.push_str(&head.join(sep));
    out.push('\n');
    for (_, l) in rows {
        out.push_str(&l);
        out.push('\n');
    }
    Ok((file, out))
}

/// A footprint for rendering file-name templates (only `{board}` is meaningful there).
fn dummy() -> Footprint {
    Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        heights: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        lib_id: String::new(),
        reference: String::new(),
        value: String::new(),
        pos: Default::default(),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: Vec::new(),
        graphics: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        uuid: String::new(),
    }
}
