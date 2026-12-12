//! Structural board edits: adding footprints from a netlist, placement tables, the board
//! outline. These change the file's tree, so they rebuild the session (undo history and
//! checkpoints are cleared; saving stays lossless).

use crate::{Engine, EngineError, R};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use ticad_core::ops::ItemRef;
use ticad_core::Op;
use ticad_model::area::{HeightLimit, KeepIn, RoomBinding};
use ticad_model::*;
use ticad_project::{PathVarError, PathVars, Project, read_user_vars, vars_from_table};
use ticad_sexpr::Sexpr;

fn at(s: &str) -> Sexpr {
    Sexpr::Atom(s.to_owned())
}
fn st(s: &str) -> Sexpr {
    Sexpr::Str(s.to_owned())
}
fn l(v: Vec<Sexpr>) -> Sexpr {
    Sexpr::List(v)
}
fn uuid_node() -> Sexpr {
    l(vec![at("uuid"), st(&ticad_core::new_uuid())])
}
fn xy(head: &str, x: f64, y: f64) -> Sexpr {
    l(vec![at(head), at(&fmt_num(x)), at(&fmt_num(y))])
}
fn fmt_num(v: f64) -> String {
    let s = format!("{:.6}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

/// Design-block layout placement carried in a netlist for a component.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignBlockPlacement {
    pub block_name: String,
    pub pos: Point,
    pub angle: f64,
    pub layer: Option<LayerId>,
}

/// One component of a netlist.
#[derive(Debug, Clone)]
pub struct NetComp {
    pub reference: String,
    pub value: String,
    pub footprint: String,
    /// Extra fields (mpn, manufacturer, ...), in file order.
    pub props: Vec<(String, String)>,
    /// Library and part name (`libsource lib` and `libsource part`): the key into the netlist's
    /// `libparts`. A part name alone is not unique across libraries.
    pub lib: String,
    pub part: String,
    /// Persistent hierarchical symbol path (from `(path ...)` or `(sheetpath (tstamps ...))` + `(tstamps ...)`).
    pub symbol_path: String,
    /// Schematic group name this component belongs to, if any.
    pub group: Option<String>,
}

/// One gate-swap group: equivalent gates of a component or library part, where each gate is
/// `(gate_name, pad_numbers_in_correspondence_order)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateSwapGroup {
    pub gates: Vec<(String, Vec<String>)>,
}

/// A parsed KiCad netlist (`.net`).
#[derive(Debug, Clone)]
pub struct Netlist {
    pub comps: Vec<NetComp>,
    /// (ref, pin) -> net name.
    pub pins: BTreeMap<(String, String), String>,
    /// Pins each library part declares as deliberately unconnected (`libparts`, type no_connect),
    /// keyed by (lib, part).
    pub no_connect: BTreeMap<(String, String), BTreeSet<String>>,
    /// (ref, pin) -> (pin function name, electrical pin type). Taken from the net node when the
    /// netlist gives it there (KiCad 6+ writes `pinfunction` and `pintype` on each node), else from
    /// the component's library part. Covers unconnected pins too. `~` and empty names are left out.
    pub pin_info: BTreeMap<(String, String), (Option<String>, Option<String>)>,
    /// Net name -> net class name (from `(class "...")` on `(net ...)`).
    pub net_classes: BTreeMap<String, String>,
    /// Design block layout placements keyed by component reference.
    pub design_blocks: BTreeMap<String, DesignBlockPlacement>,
    /// Pin swap groups per `(lib, part)`: each inner `Vec<String>` is a group of equivalent pin numbers.
    pub part_pin_swap_groups: BTreeMap<(String, String), Vec<Vec<String>>>,
    /// Gate swap groups per `(lib, part)`.
    pub part_gate_swap_groups: BTreeMap<(String, String), Vec<GateSwapGroup>>,
    /// Component-level pin swap groups keyed by `reference`.
    pub comp_pin_swap_groups: BTreeMap<String, Vec<Vec<String>>>,
    /// Component-level gate swap groups keyed by `reference`.
    pub comp_gate_swap_groups: BTreeMap<String, Vec<GateSwapGroup>>,
    /// Raw netlist text as read from disk, for keeping the last imported netlist with the project.
    pub source_text: String,
    /// Design rules carried in the netlist (net classes, diff pairs, directives, length groups).
    pub rules: crate::eco::rules::NetlistRules,
}

impl From<ticad_interop::import::netlist::Netlist> for Netlist {
    fn from(nl: ticad_interop::import::netlist::Netlist) -> Self {
        let comps = nl
            .comps
            .into_iter()
            .map(|c| NetComp {
                reference: c.reference,
                value: c.value,
                footprint: c.footprint,
                props: c.props,
                lib: c.lib,
                part: c.part,
                symbol_path: c.symbol_path,
                group: c.group,
            })
            .collect();
        Netlist {
            comps,
            pins: nl.pins,
            no_connect: BTreeMap::new(),
            pin_info: BTreeMap::new(),
            net_classes: BTreeMap::new(),
            design_blocks: BTreeMap::new(),
            part_pin_swap_groups: BTreeMap::new(),
            part_gate_swap_groups: BTreeMap::new(),
            comp_pin_swap_groups: BTreeMap::new(),
            comp_gate_swap_groups: BTreeMap::new(),
            source_text: nl.source_text,
            rules: crate::eco::rules::NetlistRules::default(),
        }
    }
}

fn comp_symbol_path(comp: &Sexpr) -> String {
    if let Some(p) = comp.child_str("path").filter(|s| !s.is_empty()) {
        return p.to_owned();
    }
    let Some(ts) = comp.child_str("tstamps").or_else(|| comp.child_str("tstamp")).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    if ts.starts_with('/') {
        return ts.to_owned();
    }
    let sheet_ts = comp.child("sheetpath").and_then(|s| s.child_str("tstamps")).unwrap_or("/");
    if sheet_ts.is_empty() {
        format!("/{ts}")
    } else if sheet_ts.ends_with('/') {
        format!("{sheet_ts}{ts}")
    } else {
        format!("{sheet_ts}/{ts}")
    }
}

pub fn read_netlist(path: &Path) -> R<Netlist> {
    let src = std::fs::read_to_string(path).map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
    parse_netlist(&src).map_err(|e| EngineError(format!("{}: {}", path.display(), e.0)))
}

/// Parse a netlist from its text, choosing the native S-expression, generic keyword ASCII,
/// or Telesis reader from the content.
pub fn parse_netlist(src: &str) -> R<Netlist> {
    let trimmed = src.trim_start_matches('\u{feff}').trim_start();
    if trimmed.is_empty() {
        return Err(EngineError("line 1: empty netlist".into()));
    }
    if trimmed.starts_with('(') {
        return parse_sexpr_netlist(src);
    }
    let first_line = trimmed.lines().next().unwrap_or("").trim();
    if first_line.starts_with('$') {
        return ticad_interop::import::netlist::read_telesis::parse_telesis(src)
            .map(Netlist::from)
            .map_err(|e| EngineError(e.0));
    }
    if first_line.eq_ignore_ascii_case("*PADS-PCB*")
        || first_line.eq_ignore_ascii_case("*PART*")
        || first_line.eq_ignore_ascii_case("*NET*")
        || first_line.eq_ignore_ascii_case("PARTS")
        || first_line.eq_ignore_ascii_case("NETS")
    {
        return ticad_interop::import::netlist::read_ascii::parse_ascii(src)
            .map(Netlist::from)
            .map_err(|e| EngineError(e.0));
    }
    Err(EngineError(
        "line 1: unrecognized netlist format (expected '(', Telesis '$PACKAGES'/'$NETS', or ASCII '*PART*'/'PARTS')".into(),
    ))
}

/// Parse a KiCad-compatible S-expression netlist from its text.
fn parse_sexpr_netlist(src: &str) -> R<Netlist> {
    let tree = ticad_sexpr::parse(src).map_err(|e| EngineError(e.to_string()))?;
    let mut comps = Vec::new();
    let mut comp_pin_swap_groups: BTreeMap<String, Vec<Vec<String>>> = BTreeMap::new();
    let mut comp_gate_swap_groups: BTreeMap<String, Vec<GateSwapGroup>> = BTreeMap::new();
    if let Some(c) = tree.child("components") {
        for comp in c.children("comp") {
            let Some(r) = comp.child_str("ref") else { continue };
            let (cpin, cgate) = parse_swap_groups_on(comp);
            if !cpin.is_empty() {
                comp_pin_swap_groups.insert(r.to_owned(), cpin);
            }
            if !cgate.is_empty() {
                comp_gate_swap_groups.insert(r.to_owned(), cgate);
            }
            let mut props: Vec<(String, String)> = Vec::new();
            for p in comp.children("property") {
                if let (Some(n), Some(v)) = (p.child_str("name"), p.child_str("value")) {
                    props.push((n.to_owned(), v.to_owned()));
                }
            }
            if let Some(f) = comp.child("fields") {
                for fl in f.children("field") {
                    if let (Some(n), Some(v)) = (fl.child_str("name"), fl.arg(1).and_then(|x| x.as_str()))
                        && !props.iter().any(|(k, _)| k == n) {
                            props.push((n.to_owned(), v.to_owned()));
                        }
                }
            }
            let source = comp.child("libsource");
            comps.push(NetComp {
                reference: r.to_owned(),
                value: comp.child_str("value").unwrap_or("").to_owned(),
                footprint: comp.child_str("footprint").unwrap_or("").to_owned(),
                props,
                lib: source.and_then(|l| l.child_str("lib")).unwrap_or("").to_owned(),
                part: source.and_then(|l| l.child_str("part")).unwrap_or("").to_owned(),
                symbol_path: comp_symbol_path(comp),
                group: comp.child_str("group").filter(|s| !s.is_empty()).map(str::to_owned),
            });
        }
    }
    // A pin's function and type as the netlist gives them: `~` and empty names are no name.
    let clean = |v: Option<&str>| v.filter(|s| !s.is_empty() && *s != "~").map(str::to_owned);
    let mut pins = BTreeMap::new();
    let mut net_classes = BTreeMap::new();
    let mut node_pin_info: BTreeMap<(String, String), (Option<String>, Option<String>)> = BTreeMap::new();
    if let Some(nets) = tree.child("nets") {
        for net in nets.children("net") {
            let name = net.child_str("name").unwrap_or("").to_owned();
            if !name.is_empty()
                && let Some(cls) = net.child_str("class").filter(|s| !s.is_empty())
            {
                net_classes.insert(name.clone(), cls.to_owned());
            }
            for node in net.children("node") {
                if let (Some(r), Some(p)) = (node.child_str("ref"), node.child_str("pin")) {
                    pins.insert((r.to_owned(), p.to_owned()), name.clone());
                    let (function, ty) = (clean(node.child_str("pinfunction")), clean(node.child_str("pintype")));
                    if function.is_some() || ty.is_some() {
                        node_pin_info.insert((r.to_owned(), p.to_owned()), (function, ty));
                    }
                }
            }
        }
    }
    // Library parts are identified by (lib, part): the same part name in two libraries is two parts.
    type LibPartKey = (String, String);
    type LibPinInfo = (String, Option<String>, Option<String>);
    let mut no_connect: BTreeMap<LibPartKey, BTreeSet<String>> = BTreeMap::new();
    let mut part_pins: BTreeMap<LibPartKey, Vec<LibPinInfo>> = BTreeMap::new();
    let mut part_pin_swap_groups: BTreeMap<LibPartKey, Vec<Vec<String>>> = BTreeMap::new();
    let mut part_gate_swap_groups: BTreeMap<LibPartKey, Vec<GateSwapGroup>> = BTreeMap::new();
    if let Some(lp) = tree.child("libparts") {
        for part in lp.children("libpart") {
            let Some(name) = part.child_str("part") else { continue };
            let key = (part.child_str("lib").unwrap_or("").to_owned(), name.to_owned());
            let (mut p_swaps, g_swaps) = parse_swap_groups_on(part);
            if !g_swaps.is_empty() {
                part_gate_swap_groups.insert(key.clone(), g_swaps);
            }
            if let Some(ps) = part.child("pins") {
                let mut list = Vec::new();
                let mut by_swap_group: BTreeMap<String, Vec<String>> = BTreeMap::new();
                for pin in ps.children("pin") {
                    let Some(num) = pin.child_str("num") else { continue };
                    if pin.child_str("type") == Some("no_connect") {
                        no_connect.entry(key.clone()).or_default().insert(num.to_owned());
                    }
                    if let Some(sg) = pin.child_str("swap_group").filter(|s| !s.is_empty()) {
                        by_swap_group.entry(sg.to_owned()).or_default().push(num.to_owned());
                    }
                    list.push((num.to_owned(), clean(pin.child_str("name")), clean(pin.child_str("type"))));
                }
                for (_, grp) in by_swap_group {
                    if grp.len() >= 2 {
                        p_swaps.push(grp);
                    }
                }
                part_pins.insert(key.clone(), list);
            }
            if !p_swaps.is_empty() {
                part_pin_swap_groups.insert(key, p_swaps);
            }
        }
    }
    // Pin function and type: the net node's own values win; the library part fills the rest.
    let mut pin_info = node_pin_info;
    for c in &comps {
        for (num, function, ty) in part_pins.get(&(c.lib.clone(), c.part.clone())).into_iter().flatten() {
            pin_info.entry((c.reference.clone(), num.clone())).or_insert((function.clone(), ty.clone()));
        }
    }
    if let Some(grps) = tree.child("groups") {
        for g in grps.children("group") {
            let Some(gname) = g.arg(0).and_then(Sexpr::as_str).filter(|s| !s.is_empty()) else { continue };
            if let Some(members) = g.child("members") {
                for m in members.args().iter().filter_map(Sexpr::as_str) {
                    if let Some(c) = comps.iter_mut().find(|c| c.reference == m)
                        && c.group.is_none()
                    {
                        c.group = Some(gname.to_owned());
                    }
                }
            }
        }
    }
    let mut design_blocks: BTreeMap<String, DesignBlockPlacement> = BTreeMap::new();
    if let Some(blocks) = tree.child("design_blocks") {
        for blk in blocks.children("design_block") {
            let block_name = blk
                .child_str("name")
                .or_else(|| blk.arg(0).and_then(Sexpr::as_str))
                .unwrap_or("")
                .to_owned();
            if block_name.is_empty() {
                continue;
            }
            for comp in blk.children("comp") {
                let Some(r) = comp.child_str("ref") else { continue };
                let Some(at_node) = comp.child("at") else { continue };
                let x = at_node.arg(0).and_then(Sexpr::as_f64).unwrap_or(0.0);
                let y = at_node.arg(1).and_then(Sexpr::as_f64).unwrap_or(0.0);
                let angle = at_node.arg(2).and_then(Sexpr::as_f64).unwrap_or(0.0);
                let layer = comp.child_str("layer").and_then(LayerId::from_name);
                design_blocks.insert(
                    r.to_owned(),
                    DesignBlockPlacement {
                        block_name: block_name.clone(),
                        pos: Point::mm(x, y),
                        angle,
                        layer,
                    },
                );
            }
        }
    }
    let rules = crate::eco::rules::parse_netlist_rules(&tree);
    Ok(Netlist {
        comps,
        pins,
        no_connect,
        pin_info,
        net_classes,
        design_blocks,
        part_pin_swap_groups,
        part_gate_swap_groups,
        comp_pin_swap_groups,
        comp_gate_swap_groups,
        source_text: src.to_owned(),
        rules,
    })
}

fn parse_gate_node(node: &Sexpr) -> Option<(String, Vec<String>)> {
    let args: Vec<String> = node
        .args()
        .iter()
        .filter_map(Sexpr::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if args.len() >= 2 {
        Some((args[0].clone(), args[1..].to_vec()))
    } else {
        None
    }
}

fn parse_swap_groups_on(node: &Sexpr) -> (Vec<Vec<String>>, Vec<GateSwapGroup>) {
    let mut pin_groups = Vec::new();
    let mut gate_groups = Vec::new();
    if let Some(sg) = node.child("swap_groups") {
        for p in sg.children("pins").chain(sg.children("pin_group")) {
            let grp: Vec<String> = p
                .args()
                .iter()
                .filter_map(Sexpr::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            if grp.len() >= 2 {
                pin_groups.push(grp);
            }
        }
        let direct_gates: Vec<(String, Vec<String>)> = sg.children("gate").filter_map(parse_gate_node).collect();
        if direct_gates.len() >= 2 {
            gate_groups.push(GateSwapGroup { gates: direct_gates });
        }
        for sub in sg.children("gates").chain(sg.children("group")) {
            let gates: Vec<(String, Vec<String>)> = sub.children("gate").filter_map(parse_gate_node).collect();
            if gates.len() >= 2 {
                gate_groups.push(GateSwapGroup { gates });
            }
        }
    }
    if let Some(psg) = node.child("pin_swap_groups") {
        for item in psg.args() {
            if let Some(list) = item.as_list() {
                let grp: Vec<String> = list
                    .iter()
                    .filter_map(Sexpr::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                if grp.len() >= 2 {
                    pin_groups.push(grp);
                }
            }
        }
    }
    if let Some(gsg) = node.child("gate_swap_groups") {
        for sub in gsg.children("group").chain(gsg.children("gates")) {
            let gates: Vec<(String, Vec<String>)> = sub.children("gate").filter_map(parse_gate_node).collect();
            if gates.len() >= 2 {
                gate_groups.push(GateSwapGroup { gates });
            }
        }
    }
    (pin_groups, gate_groups)
}


/// The environment for path variables: KiCad's footprint directory variables default to the
/// system's share directory when unset.
fn kicad_env(name: &str) -> Option<String> {
    std::env::var(name).ok().or_else(|| (name.starts_with("KICAD") && name.ends_with("_FOOTPRINT_DIR")).then(|| "/usr/share/kicad/footprints".to_string()))
}

/// Library name -> directory, from a KiCad `fp-lib-table`. Entries whose URI cannot be resolved
/// (an undefined or cyclic path variable) are left out and their problems are added to `problems`.
fn lib_table(path: &Path, vars: &PathVars, problems: &mut Vec<PathVarError>) -> Vec<(String, PathBuf)> {
    let Ok(src) = std::fs::read_to_string(path) else { return Vec::new() };
    let Ok(t) = ticad_sexpr::parse(&src) else { return Vec::new() };
    t.children("lib")
        .filter_map(|lb| {
            let name = lb.child_str("name")?.to_owned();
            match vars.resolve_path_with_env(lb.child_str("uri")?, kicad_env) {
                Ok(dir) => Some((name, dir)),
                Err(e) => {
                    problems.push(e);
                    None
                }
            }
        })
        .collect()
}

/// Where footprints are looked up, in order.
pub struct FootprintLibs {
    dirs: Vec<PathBuf>,
    tables: Vec<(String, PathBuf)>,
    /// Path variables used by a library table entry but defined nowhere.
    undefined: Vec<String>,
    /// Path variables used by a library table entry that refer to themselves.
    cyclic: Vec<String>,
    /// Why the user configuration could not be read, if it could not.
    user_error: Option<String>,
}

/// The user's path variables, the `[paths]` of `ticad`'s user configuration file. A file that
/// cannot be read or parsed contributes nothing, and its error is returned for reporting.
fn user_vars() -> (BTreeMap<String, String>, Option<String>) {
    // ARCH_UI_012: this ad-hoc file should move into the Prefs store once it exists.
    let Some(p) = ticad_platform::config_dir().map(|b| b.join("ticad").join("paths.toml")) else { return (BTreeMap::new(), None) };
    match read_user_vars(&p) {
        Ok(v) => (v, None),
        Err(e) => (BTreeMap::new(), Some(e.to_string())),
    }
}

impl FootprintLibs {
    /// Libraries for a board, with the user's path variables read from the user configuration.
    pub fn new(extra: &[PathBuf], board: Option<&Path>) -> FootprintLibs {
        let (user, user_error) = user_vars();
        Self::build(extra, board, user, user_error)
    }

    /// As `new`, with the user's `[paths]` given by the caller.
    pub fn with_user_vars(extra: &[PathBuf], board: Option<&Path>, user: BTreeMap<String, String>) -> FootprintLibs {
        Self::build(extra, board, user, None)
    }

    fn build(extra: &[PathBuf], board: Option<&Path>, user: BTreeMap<String, String>, user_error: Option<String>) -> FootprintLibs {
        let board_dir = board.and_then(|b| std::fs::canonicalize(b).ok()).and_then(|b| b.parent().map(Path::to_path_buf));
        let mut dirs: Vec<PathBuf> = extra.to_vec();
        if let Some(d) = &board_dir {
            dirs.push(d.clone());
        }
        // Path variables (REQ_UI_223): the design's own, then the user's configuration.
        let project = board.and_then(|b| Project::open_lenient(b).ok()).map(|p| vars_from_table(p.config())).unwrap_or_default();
        let vars = PathVars::new(board_dir.clone().unwrap_or_default(), project, user);
        let mut problems = Vec::new();
        let mut tables = Vec::new();
        if let Some(d) = &board_dir {
            tables.extend(lib_table(&d.join("fp-lib-table"), &vars, &mut problems));
        }
        // The newest KiCad configuration's global table.
        if let Some(base) = ticad_platform::config_dir() {
            let cfg = base.join("kicad");
            let mut vers: Vec<PathBuf> = std::fs::read_dir(&cfg).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.join("fp-lib-table").exists()).collect();
            vers.sort_by(|a, b| {
                let v = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).map(|n| n.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>()).unwrap_or_default();
                v(b).cmp(&v(a))
            });
            if let Some(v) = vers.first() {
                tables.extend(lib_table(&v.join("fp-lib-table"), &vars, &mut problems));
            }
        }
        let mut undefined = BTreeSet::new();
        let mut cyclic = BTreeSet::new();
        for p in problems {
            match p {
                PathVarError::Undefined { name, .. } => undefined.insert(name),
                PathVarError::Cycle { name, .. } => cyclic.insert(name),
            };
        }
        FootprintLibs { dirs, tables, undefined: undefined.into_iter().collect(), cyclic: cyclic.into_iter().collect(), user_error }
    }

    /// Text saying why library entries were left out: undefined or cyclic path variables, and
    /// an unreadable user configuration. Empty when there is nothing to say.
    pub fn undefined_note(&self) -> String {
        let mut parts = Vec::new();
        if !self.undefined.is_empty() {
            let names: Vec<String> = self.undefined.iter().map(|n| format!("${{{n}}}")).collect();
            parts.push(format!("undefined path variables {}", names.join(", ")));
        }
        if !self.cyclic.is_empty() {
            let names: Vec<String> = self.cyclic.iter().map(|n| format!("${{{n}}}")).collect();
            parts.push(format!("path variables refer to themselves {}", names.join(", ")));
        }
        if let Some(e) = &self.user_error {
            parts.push(format!("user path variables not read: {e}"));
        }
        if parts.is_empty() { String::new() } else { format!("; {}", parts.join("; ")) }
    }

    /// Find "Lib:Name" as a `.kicad_mod` file; on failure, the places searched.
    pub fn find(&self, lib_id: &str) -> Result<PathBuf, Vec<PathBuf>> {
        let (lib, name) = lib_id.split_once(':').unwrap_or(("", lib_id));
        let file = format!("{name}.kicad_mod");
        let mut tried = Vec::new();
        let mut cands: Vec<PathBuf> = Vec::new();
        for d in &self.dirs {
            if !lib.is_empty() {
                cands.push(d.join(format!("{lib}.pretty")).join(&file));
            }
            let stem = d.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if d.extension().is_some_and(|e| e == "pretty") && (lib.is_empty() || stem == lib) {
                cands.push(d.join(&file));
            }
            cands.push(d.join(&file));
        }
        for (n, dir) in &self.tables {
            if n == lib {
                cands.push(dir.join(&file));
            }
        }
        if !lib.is_empty() {
            cands.push(PathBuf::from(format!("/usr/share/kicad/footprints/{lib}.pretty")).join(&file));
        }
        for c in cands {
            if c.is_file() {
                return Ok(c);
            }
            if !tried.contains(&c) {
                tried.push(c);
            }
        }
        Err(tried)
    }
}

/// Every `(uuid ...)`/`(tstamp ...)` in a tree replaced with a fresh one.
fn refresh_uuids(e: &mut Sexpr) {
    let Some(list) = e.as_list_mut() else { return };
    if matches!(list.first(), Some(Sexpr::Atom(h)) if h == "uuid" || h == "tstamp") && list.len() == 2 {
        list[1] = st(&ticad_core::new_uuid());
        return;
    }
    for c in list.iter_mut() {
        refresh_uuids(c);
    }
}

/// A hidden footprint property.
fn prop_node(k: &str, v: &str) -> Sexpr {
    l(vec![
        at("property"),
        st(k),
        st(v),
        l(vec![at("at"), at("0"), at("0"), at("0")]),
        l(vec![at("layer"), st("F.Fab")]),
        l(vec![at("hide"), at("yes")]),
        uuid_node(),
        l(vec![at("effects"), l(vec![at("font"), l(vec![at("size"), at("1"), at("1")]), l(vec![at("thickness"), at("0.15")])])]),
    ])
}

/// The visible reference designator of a footprint that the library gives none.
fn reference_node(reference: &str) -> Sexpr {
    l(vec![
        at("property"),
        st("Reference"),
        st(reference),
        l(vec![at("at"), at("0"), at("-1.5"), at("0")]),
        l(vec![at("layer"), st("F.SilkS")]),
        uuid_node(),
        l(vec![at("effects"), l(vec![at("font"), l(vec![at("size"), at("1"), at("1")]), l(vec![at("thickness"), at("0.15")])])]),
    ])
}

/// A board `(footprint ...)` node for a library footprint.
pub(crate) fn footprint_node(m: &Sexpr, c: &NetComp, pos: (f64, f64), fields: &ticad_fab::outputs::Fields) -> Result<Sexpr, String> {
    let mut m = m.clone();
    refresh_uuids(&mut m);
    let list = m.as_list().ok_or("not a footprint file")?;
    if list.first().and_then(|h| h.as_str()) != Some("footprint") && list.first().and_then(|h| h.as_str()) != Some("module") {
        return Err("not a footprint file".into());
    }
    let mut out = vec![at("footprint"), st(&c.footprint)];
    let mut placed = false;
    let mut have: BTreeSet<String> = BTreeSet::new();
    for ch in list.iter().skip(2) {
        match ch.head() {
            Some("version") | Some("generator") | Some("generator_version") | Some("tedit") | Some("uuid") | Some("tstamp") | Some("at") => continue,
            Some("layer") if !placed => {
                out.push(ch.clone());
                out.push(uuid_node());
                out.push(xy("at", pos.0, pos.1));
                placed = true;
                continue;
            }
            Some("property") => {
                let mut p = ch.clone();
                let name = p.arg(0).and_then(|x| x.as_str()).unwrap_or("").to_owned();
                have.insert(name.to_ascii_lowercase());
                let v = match name.as_str() {
                    "Reference" => Some(c.reference.as_str()),
                    "Value" => Some(c.value.as_str()),
                    _ => c.props.iter().find(|(k, _)| k.eq_ignore_ascii_case(&name)).map(|(_, v)| v.as_str()),
                };
                if let (Some(v), Some(list)) = (v, p.as_list_mut())
                    && list.len() > 2 {
                        list[2] = st(v);
                    }
                out.push(p);
                continue;
            }
            Some("fp_text") => {
                let mut p = ch.clone();
                let kind = p.arg(0).and_then(|x| x.as_str()).unwrap_or("").to_owned();
                // KiCad 6/7 text: an `fp_text reference` is the footprint's designator.
                if kind == "reference" || kind == "value" {
                    have.insert(kind.clone());
                }
                if let Some(list) = p.as_list_mut() {
                    if kind == "reference" && list.len() > 2 {
                        list[2] = st(&c.reference);
                    } else if kind == "value" && list.len() > 2 {
                        list[2] = st(&c.value);
                    }
                }
                out.push(p);
                continue;
            }
            _ => {}
        }
        out.push(ch.clone());
    }
    if !placed {
        out.insert(2, l(vec![at("layer"), st("F.Cu")]));
        out.insert(3, uuid_node());
        out.insert(4, xy("at", pos.0, pos.1));
    }
    // Sourcing fields from the netlist, as hidden properties after the existing ones.
    let insert_at = out.iter().rposition(|x| x.is("property")).map(|i| i + 1).unwrap_or(5.min(out.len()));
    let mut extra = Vec::new();
    // A library footprint without a reference property still needs its designator.
    if !have.contains("reference") {
        extra.push(reference_node(&c.reference));
    }
    if !have.contains("value") && !c.value.is_empty() {
        extra.push(prop_node("Value", &c.value));
    }
    for (k, v) in c.props.iter().filter(|(k, _)| fields.carries(k) && !have.contains(&k.to_ascii_lowercase())) {
        extra.push(prop_node(k, v));
    }
    for (k, e) in extra.into_iter().enumerate() {
        out.insert(insert_at + k, e);
    }
    if !c.symbol_path.is_empty() {
        let path_at = out.iter().rposition(|x| x.is("property")).map(|i| i + 1).unwrap_or(out.len());
        out.insert(path_at, l(vec![at("path"), st(&c.symbol_path)]));
    }
    Ok(l(out))
}

impl Engine {
    /// Plan a netlist update against the current board snapshot without modifying the board,
    /// storing the resulting [`crate::eco::Eco`] as `pending_eco` and returning its summary.
    pub fn plan_netlist_with(
        &mut self,
        path: &Path,
        libs: &[PathBuf],
        remove_extra: bool,
        replace_footprints: bool,
    ) -> R<String> {
        let (cfg, _) = self.project_config()?;
        let board_path = self.s()?.path.clone();
        let opts = crate::eco::PlanOptions {
            libs: libs.to_vec(),
            board_path,
            fields: cfg.fields,
            remove_extra,
            replace_footprints,
            ..Default::default()
        };
        self.plan_netlist_with_options(path, opts)
    }

    /// Plan a netlist update using full [`crate::eco::PlanOptions`].
    pub fn plan_netlist_with_options(&mut self, path: &Path, mut opts: crate::eco::PlanOptions) -> R<String> {
        let nl = read_netlist(path)?;
        if opts.board_path.is_none() {
            opts.board_path = self.s()?.path.clone();
        }
        let snap = self.snapshot()?;
        let mut eco = crate::eco::plan_update(&snap, &nl, &opts)?;
        eco.source_path = Some(path.to_path_buf());
        let summary = eco.summary();
        self.set_pending_eco(eco);
        Ok(summary)
    }

    /// Apply the pending netlist ECO (from `plan_netlist_with`) in one commit, optionally
    /// excluding specific change IDs.
    pub fn apply_netlist(&mut self, exclude: &[&str]) -> R<String> {
        let arc_eco = self
            .take_pending_eco()
            .ok_or_else(|| EngineError("no planned netlist update; run netlist.plan first".into()))?;
        let mut eco = std::sync::Arc::try_unwrap(arc_eco).unwrap_or_else(|a| (*a).clone());
        eco.exclude(exclude);
        eco.apply(self)
    }

    /// Apply a single pending `AddFootprint` change (and its dependent changes) from
    /// `pending_eco`, optionally placing it at `at`, and update `pending_eco` in place.
    /// Returns the added footprint's UUID.
    pub fn apply_pending_footprint(&mut self, reference: &str, at: Option<Point>) -> R<String> {
        let arc_eco = self
            .pending_eco
            .clone()
            .ok_or_else(|| EngineError("no planned netlist update; run netlist.plan first".into()))?;
        let mut sub_eco = (*arc_eco).clone();
        let target_uuid = sub_eco
            .changes
            .iter()
            .find_map(|c| match &c.kind {
                crate::eco::ChangeKind::AddFootprint {
                    reference: r,
                    footprint,
                    ..
                } if c.included && r == reference => Some(footprint.uuid.clone()),
                _ => None,
            })
            .ok_or_else(|| {
                EngineError(format!(
                    "component '{reference}' is not in the pending netlist additions"
                ))
            })?;

        let mut applied_ids = std::collections::BTreeSet::new();
        for c in &mut sub_eco.changes {
            if !c.included {
                continue;
            }
            let belongs = match &mut c.kind {
                crate::eco::ChangeKind::AddFootprint {
                    reference: r,
                    footprint,
                    ..
                } if r == reference => {
                    if let Some(pos) = at {
                        let mut tmp = Board::new();
                        tmp.footprints.push((**footprint).clone());
                        let _ = ticad_core::ops::apply(
                            &mut tmp,
                            Op::PlaceFootprint {
                                reference: footprint.reference.clone(),
                                pos,
                                angle: footprint.angle,
                            },
                        );
                        **footprint = tmp.footprints[0].clone();
                    }
                    true
                }
                crate::eco::ChangeKind::ChangeNet { uuid, .. }
                | crate::eco::ChangeKind::ChangePinInfo { uuid, .. }
                | crate::eco::ChangeKind::ChangeValue { uuid, .. }
                | crate::eco::ChangeKind::ChangeField { uuid, .. }
                | crate::eco::ChangeKind::RemoveField { uuid, .. }
                | crate::eco::ChangeKind::LinkSymbolPath { uuid, .. }
                | crate::eco::ChangeKind::ApplyDesignBlockLayout { uuid, .. } => {
                    uuid == &target_uuid
                }
                crate::eco::ChangeKind::TransferGroup { footprint_uuid, .. } => {
                    footprint_uuid == &target_uuid
                }
                _ => false,
            };
            if belongs {
                applied_ids.insert(c.id.clone());
            } else {
                c.included = false;
            }
        }

        sub_eco.apply(self)?;

        let mut remaining = (*arc_eco).clone();
        remaining.changes.retain(|c| !applied_ids.contains(&c.id));
        if remaining.changes.iter().any(|c| c.included) {
            remaining.base_rev = self.snapshot()?.rev;
            self.set_pending_eco(remaining);
        } else {
            self.clear_pending_eco();
        }
        Ok(target_uuid)
    }

    /// Update the board from a netlist: plan the update and apply it in one commit.
    pub fn import_netlist_with(&mut self, path: &Path, libs: &[PathBuf]) -> R<String> {
        let nl = read_netlist(path)?;
        let (cfg, _) = self.project_config()?;
        let board_path = self.s()?.path.clone();
        let opts = crate::eco::PlanOptions {
            libs: libs.to_vec(),
            board_path,
            fields: cfg.fields,
            ..Default::default()
        };
        let snap = self.snapshot()?;
        let mut eco = crate::eco::plan_update(&snap, &nl, &opts)?;
        eco.source_path = Some(path.to_path_buf());
        eco.apply(self)
    }

    /// Report differences between the rules carried in `path` and the rules on the board.
    pub fn netlist_rule_diff(&self, path: &Path) -> R<String> {
        let nl = read_netlist(path)?;
        let board = self.board()?;
        Ok(crate::eco::rules::rule_diff(board, &nl).format())
    }

    /// Compute the back-annotation change list comparing the current board against the last
    /// imported netlist (`<board>.ticad.net`) plus any logged pin/gate swaps.
    pub fn back_annotation(&self) -> R<crate::eco::ChangeList> {
        let snap = self.snapshot()?;
        let last_nl = self
            .s()
            .ok()
            .and_then(|s| s.path.as_deref())
            .and_then(|bp| Project::open_lenient(bp).ok())
            .and_then(|proj| proj.last_netlist().ok().flatten());
        match last_nl {
            Some(text) => {
                let nl = parse_netlist(&text)?;
                Ok(crate::eco::back_annotation(&snap, &nl))
            }
            None => Ok(crate::eco::back_annotation_swaps_only(&snap)),
        }
    }

    /// Swap two equivalent pins (`REF.PAD`) within a swap group, updating attached copper and
    /// logging the swap for back-annotation in one commit.
    pub fn swap_pins(&mut self, pad_a: &str, pad_b: &str) -> R<String> {
        let snap = self.snapshot()?;
        let nl = self.last_parsed_netlist()?;
        let (ops, msg) = crate::eco::swap::plan_pin_swap(&snap, nl.as_ref(), pad_a, pad_b)?;
        self.apply(ops)?;
        Ok(msg)
    }

    /// Swap two equivalent gates (`GATE_A`, `GATE_B`) on component `reference` within a swap
    /// group, updating attached copper and logging the swap for back-annotation in one commit.
    pub fn swap_gates(&mut self, reference: &str, gate_a: &str, gate_b: &str) -> R<String> {
        let snap = self.snapshot()?;
        let nl = self.last_parsed_netlist()?;
        let (ops, msg) =
            crate::eco::swap::plan_gate_swap(&snap, nl.as_ref(), reference, gate_a, gate_b)?;
        self.apply(ops)?;
        Ok(msg)
    }

    pub(crate) fn last_parsed_netlist(&self) -> R<Option<Netlist>> {
        let last_nl = self
            .s()
            .ok()
            .and_then(|s| s.path.as_deref())
            .and_then(|bp| Project::open_lenient(bp).ok())
            .and_then(|proj| proj.last_netlist().ok().flatten());
        last_nl.map(|text| parse_netlist(&text)).transpose()
    }

    /// Review the back-annotation change list, or write the documented S-expression text form to
    /// `out_path` when provided.
    pub fn back_annotation_report(&self, out_path: Option<&Path>) -> R<String> {
        let cl = self.back_annotation()?;
        if let Some(p) = out_path {
            let text = cl.to_back_annotation_text();
            std::fs::write(p, &text)
                .map_err(|e| EngineError(format!("{}: {e}", p.display())))?;
            return Ok(format!(
                "wrote {} back-annotation change(s) to {}",
                cl.len(),
                p.display()
            ));
        }
        Ok(cl.format_review())
    }

    /// Export the board's current connectivity to `path` in the native `.net` format.
    pub fn export_netlist(&self, path: &Path) -> R<String> {
        let snap = self.snapshot()?;
        let text = crate::eco::export_netlist(&snap);
        std::fs::write(path, &text)
            .map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
        Ok(format!("exported netlist to {}", path.display()))
    }

    /// Place footprints from a table: CSV/TSV with a header naming ref, x, y and optionally
    /// rotation and side (KiCad `.pos` CSV works too), or headerless `ref,x,y[,rot]`.
    pub fn place_table(&mut self, path: &Path) -> R<String> {
        let src = std::fs::read_to_string(path).map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
        let rows: Vec<Vec<String>> = src
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| l.split(if l.contains('\t') { '\t' } else { ',' }).map(|c| c.trim().trim_matches('"').to_owned()).collect())
            .collect();
        let Some(first) = rows.first() else { return Err(EngineError(format!("{}: empty table", path.display()))) };
        let has_header = first.get(1).is_some_and(|c| c.parse::<f64>().is_err());
        let col = |names: &[&str], dflt: Option<usize>| -> Option<usize> {
            if has_header {
                first.iter().position(|h| names.iter().any(|n| h.eq_ignore_ascii_case(n)))
            } else {
                dflt
            }
        };
        let cr = col(&["ref", "reference", "designator", "refdes"], Some(0)).ok_or_else(|| EngineError("no ref column (ref/reference/designator)".into()))?;
        let cx = col(&["x", "posx", "pos x", "mid x", "x_mm"], Some(1)).ok_or_else(|| EngineError("no x column (x/posx/mid x)".into()))?;
        let cy = col(&["y", "posy", "pos y", "mid y", "y_mm"], Some(2)).ok_or_else(|| EngineError("no y column (y/posy/mid y)".into()))?;
        let crot = col(&["rot", "rotation", "angle"], Some(3));
        let cside = col(&["side", "layer"], None);
        // KiCad .pos files give y upwards (negated).
        let kicad_pos = has_header && first.iter().any(|h| h.eq_ignore_ascii_case("posy"));
        let b = self.board()?;
        let mut ops = Vec::new();
        let mut problems: Vec<String> = Vec::new();
        for (i, r) in rows.iter().enumerate().skip(has_header as usize) {
            let line = i + 1;
            let Some(reference) = r.get(cr).filter(|s| !s.is_empty()) else { continue };
            let Some(f) = b.footprint(reference) else {
                problems.push(format!("row {line}: no footprint {reference}"));
                continue;
            };
            let num = |c: Option<usize>| c.and_then(|c| r.get(c)).and_then(|s| s.trim_end_matches("mm").parse::<f64>().ok());
            let (Some(x), Some(y)) = (num(Some(cx)), num(Some(cy))) else {
                problems.push(format!("row {line}: bad x/y for {reference}"));
                continue;
            };
            let y = if kicad_pos { -y } else { y };
            let angle = num(crot).unwrap_or(f.angle);
            if let Some(side) = cside.and_then(|c| r.get(c)) {
                let bottom = matches!(side.to_ascii_lowercase().as_str(), "bottom" | "b" | "back" | "b.cu");
                if bottom != (f.layer == LayerId::B_CU) {
                    problems.push(format!("row {line}: {reference} is on {} (moving between sides is not supported yet)", f.layer));
                    continue;
                }
            }
            if f.locked {
                problems.push(format!("row {line}: {reference} is locked"));
                continue;
            }
            ops.push(Op::PlaceFootprint { reference: reference.clone(), pos: Point::mm(x, y), angle });
        }
        let n = ops.len();
        self.apply(ops)?;
        let mut o = format!("placed {n} footprint(s) from {} (one undo step)", path.display());
        for p in problems.iter().take(20) {
            o.push_str(&format!("\n  {p}"));
        }
        if let Ok(s) = self.placement_score(0) {
            o.push_str(&format!("\n{}", s.lines().next().unwrap_or("")));
        }
        Ok(o)
    }

    /// Replace the board outline (Edge.Cuts) with a polygon, or a rectangle with corner radius.
    pub fn set_outline(&mut self, shape: Outline) -> R<String> {
        const OUTLINE_WIDTH_NM: Nm = 50_000;
        let mut ops: Vec<Op> = self.board()?.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).map(|g| Op::Remove(ItemRef::new(ItemKind::Graphic, g.uuid.clone()))).collect();
        let removed = ops.len();

        let desc = match &shape {
            Outline::Rect { x0, y0, x1, y1, r } => {
                let (x0, x1, y0, y1) = (x0.min(*x1), x0.max(*x1), y0.min(*y1), y0.max(*y1));
                let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
                if r <= 0.0 {
                    ops.push(crate::graphics::rect_op(LayerId::EDGE_CUTS, (x0, y0), (x1, y1), OUTLINE_WIDTH_NM)?);
                } else {
                    let k = r * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
                    ops.push(crate::graphics::line_op(LayerId::EDGE_CUTS, (x0 + r, y0), (x1 - r, y0), OUTLINE_WIDTH_NM)?);
                    ops.push(crate::graphics::line_op(LayerId::EDGE_CUTS, (x1, y0 + r), (x1, y1 - r), OUTLINE_WIDTH_NM)?);
                    ops.push(crate::graphics::line_op(LayerId::EDGE_CUTS, (x1 - r, y1), (x0 + r, y1), OUTLINE_WIDTH_NM)?);
                    ops.push(crate::graphics::line_op(LayerId::EDGE_CUTS, (x0, y1 - r), (x0, y0 + r), OUTLINE_WIDTH_NM)?);
                    ops.push(crate::graphics::arc_op(LayerId::EDGE_CUTS, (x1 - r, y0), (x1 - k, y0 + k), (x1, y0 + r), OUTLINE_WIDTH_NM)?);
                    ops.push(crate::graphics::arc_op(LayerId::EDGE_CUTS, (x1, y1 - r), (x1 - k, y1 - k), (x1 - r, y1), OUTLINE_WIDTH_NM)?);
                    ops.push(crate::graphics::arc_op(LayerId::EDGE_CUTS, (x0 + r, y1), (x0 + k, y1 - k), (x0, y1 - r), OUTLINE_WIDTH_NM)?);
                    ops.push(crate::graphics::arc_op(LayerId::EDGE_CUTS, (x0, y0 + r), (x0 + k, y0 + k), (x0 + r, y0), OUTLINE_WIDTH_NM)?);
                }
                format!("{}x{} mm rectangle at {},{}{}", fmt_num(x1 - x0), fmt_num(y1 - y0), fmt_num(x0), fmt_num(y0), if r > 0.0 { format!(", corner radius {}", fmt_num(r)) } else { String::new() })
            }
            Outline::Poly(pts) => {
                if pts.len() < 3 {
                    return Err(EngineError("an outline polygon needs at least 3 points".into()));
                }
                for i in 0..pts.len() {
                    ops.push(crate::graphics::line_op(LayerId::EDGE_CUTS, pts[i], pts[(i + 1) % pts.len()], OUTLINE_WIDTH_NM)?);
                }
                format!("{}-sided polygon", pts.len())
            }
        };
        self.apply(ops)?;
        self.scene = None;
        self.discard_route();
        self.invalidate_drc();
        let b = self.board()?;
        let bodies = ticad_route::board_bodies(b);
        let outside: Vec<&str> = if bodies.is_empty() {
            Vec::new()
        } else {
            b.footprints
                .iter()
                .filter(|f| !ticad_geom::contour::pt_in_bodies(ticad_geom::P::from(f.pos), &bodies))
                .map(|f| f.reference.as_str())
                .collect()
        };
        let mut o = format!("outline set: {desc} ({removed} old Edge.Cuts item(s) removed; this cannot be undone: undo history and checkpoints are cleared, so save a copy first if you may want the old outline). Refill zones (fill) if any follow the outline.");
        if !outside.is_empty() {
            o.push_str(&format!("\n  footprints now outside the outline ({}): {}", outside.len(), outside.iter().take(30).copied().collect::<Vec<_>>().join(" ")));
        }
        Ok(o)
    }
}

/// Where a template named on the command line lives. A path (through the path variables) is
/// used as given; a bare name that is not a directory is looked up in the user's template folder.
fn template_source(t: &Path, vars: &PathVars) -> R<PathBuf> {
    let resolved = vars.resolve_path(&t.to_string_lossy()).map_err(|e| EngineError(format!("template {}: {e}", t.display())))?;
    let bare = t.components().count() == 1 && !t.is_absolute();
    if resolved.is_dir() || !bare {
        return Ok(resolved);
    }
    if let Some(d) = ticad_platform::data_dir().map(|b| b.join("ticad").join("templates").join(t))
        && d.is_dir() {
            return Ok(d);
        }
    Err(EngineError(format!("template {}: not a directory, and not in the user template folder ({})", t.display(), ticad_platform::data_dir().map_or("no data dir".into(), |b| b.join("ticad").join("templates").display().to_string()))))
}

/// An empty KiCad 10 board with `copper` copper layers (2, 4, 6, ...). Inner layers named in
/// `planes` are typed `power` (kept free of auto-routed tracks).
pub fn board_template(copper: usize, planes: &[String]) -> Result<String, String> {
    if !(1..=32).contains(&copper) || (copper > 1 && copper % 2 == 1) {
        return Err(format!("{copper} copper layers: use 1, 2, 4, 6, ... 32"));
    }
    let mut cu: Vec<(u32, String)> = vec![(0, "F.Cu".into())];
    for i in 1..copper.saturating_sub(1) {
        cu.push((2 + 2 * i as u32, format!("In{i}.Cu")));
    }
    if copper > 1 {
        cu.push((2, "B.Cu".into()));
    }
    for p in planes {
        if !cu.iter().any(|(_, n)| n == p) || p == "F.Cu" || p == "B.Cu" {
            return Err(format!("plane layer {p} is not an inner layer of a {copper}-layer board"));
        }
    }
    let mut t = String::from("(kicad_pcb\n\t(version 20260206)\n\t(generator \"ticad\")\n\t(generator_version \"0.1\")\n\t(general\n\t\t(thickness 1.6)\n\t\t(legacy_teardrops no)\n\t)\n\t(paper \"A4\")\n\t(layers\n");
    for (id, n) in &cu {
        let kind = if planes.contains(n) { "power" } else { "signal" };
        t.push_str(&format!("\t\t({id} \"{n}\" {kind})\n"));
    }
    for l in [
        "(9 \"F.Adhes\" user \"F.Adhesive\")",
        "(11 \"B.Adhes\" user \"B.Adhesive\")",
        "(13 \"F.Paste\" user)",
        "(15 \"B.Paste\" user)",
        "(5 \"F.SilkS\" user \"F.Silkscreen\")",
        "(7 \"B.SilkS\" user \"B.Silkscreen\")",
        "(1 \"F.Mask\" user)",
        "(3 \"B.Mask\" user)",
        "(17 \"Dwgs.User\" user \"User.Drawings\")",
        "(19 \"Cmts.User\" user \"User.Comments\")",
        "(25 \"Edge.Cuts\" user)",
        "(27 \"Margin\" user)",
        "(31 \"F.CrtYd\" user \"F.Courtyard\")",
        "(29 \"B.CrtYd\" user \"B.Courtyard\")",
        "(35 \"F.Fab\" user)",
        "(33 \"B.Fab\" user)",
    ] {
        t.push_str(&format!("\t\t{l}\n"));
    }
    t.push_str("\t)\n\t(setup\n\t\t(pad_to_mask_clearance 0)\n\t\t(allow_soldermask_bridges_in_footprints no)\n\t)\n)\n");
    Ok(t)
}

impl Engine {
    /// Create an empty board file (refuses to overwrite) and open it.
    pub fn new_board(&mut self, path: &Path, copper: usize, planes: &[String], outline: Option<Outline>) -> R<String> {
        if path.exists() {
            return Err(EngineError(format!("{} already exists", path.display())));
        }
        let t = board_template(copper, planes).map_err(EngineError)?;
        std::fs::write(path, t).map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
        self.open(path)?;
        let mut o = format!("created {} ({copper} copper layers{})", path.display(), if planes.is_empty() { String::new() } else { format!("; planes: {}", planes.join(", ")) });
        if let Some(ol) = outline {
            let r = self.set_outline(ol)?;
            o.push_str(&format!("\n{}", r.lines().next().unwrap_or("")));
            self.save(None)?;
        }
        Ok(o)
    }

    /// Create a board from a template project directory (REQ_BRD_082) or from the default
    /// board with a saved rule file applied (REQ_RUL_022). Give one of `template` and `rules`,
    /// not both. Paths go through the path variables (the user's `[paths]`, with the new board's
    /// folder as the project directory). A bare template name that is not a directory is looked
    /// up in the user's template folder (`<platform data dir>/ticad/templates`). Without a
    /// template, `copper`, `planes` and `outline` make the board. Nothing is written when a
    /// target already exists.
    pub fn new_board_from(&mut self, path: &Path, template: Option<&Path>, rules: Option<&Path>, copper: usize, planes: &[String], outline: Option<Outline>) -> R<String> {
        if template.is_some() && rules.is_some() {
            return Err(EngineError("give template= or rules=, not both: a template carries its own design rules".into()));
        }
        if path.exists() {
            return Err(EngineError(format!("{} already exists", path.display())));
        }
        let (user, user_error) = user_vars();
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
        let vars = PathVars::new(dir, BTreeMap::new(), user);
        let with_note = |e: EngineError| match &user_error {
            Some(u) => EngineError(format!("{} (user path variables not read: {u})", e.0)),
            None => e,
        };
        if let Some(t) = template {
            let src = template_source(t, &vars).map_err(with_note)?;
            ticad_project::new_from_template_with(&src, path, &mut ticad_core::new_uuid).map_err(|e| EngineError(e.to_string()))?;
            self.open(path)?;
            return Ok(format!("created {} from template {}", path.display(), src.display()));
        }
        let Some(r) = rules else {
            return self.new_board(path, copper, planes, outline);
        };
        // Check everything that can refuse before the board or the rules file is written.
        let src = vars.resolve_path(&r.to_string_lossy()).map_err(|e| with_note(EngineError(format!("rules {}: {e}", r.display()))))?;
        ticad_project::rules_target(path).map_err(|e| EngineError(e.to_string()))?;
        std::fs::read_to_string(&src).map_err(|e| EngineError(format!("rules {}: {e}", src.display())))?;
        if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| EngineError(format!("{}: {e}", dir.display())))?;
        }
        ticad_project::apply_rule_template(&src, path).map_err(|e| EngineError(format!("rules {}: {e}", src.display())))?;
        let o = match self.new_board(path, copper, planes, outline) {
            Ok(o) => o,
            Err(e) => {
                // Undo both files so a failed command leaves nothing behind (the target was checked free above).
                let _ = std::fs::remove_file(path.with_extension("kicad_dru"));
                let _ = std::fs::remove_file(path);
                return Err(e);
            }
        };
        let re = self.reload_rules()?;
        Ok(format!("{o}\n{re}"))
    }

    /// Write the current board as a template named `name` in directory `dir` (REQ_BRD_082): the
    /// board without components, nets and routing, with the design rules and project settings
    /// of the open design copied beside it.
    pub fn save_template(&self, dir: &Path, name: &str) -> R<String> {
        let s = self.s()?;
        let text = s.to_kicad_string();
        ticad_project::save_template(&text, dir, name).map_err(|e| EngineError(e.to_string()))?;
        if let Some(src) = &s.path {
            for ext in ["kicad_pro", "kicad_dru"] {
                let f = src.with_extension(ext);
                if f.exists() {
                    std::fs::copy(&f, dir.join(format!("{name}.{ext}"))).map_err(|e| EngineError(format!("{}: {e}", f.display())))?;
                }
            }
        }
        Ok(format!("saved template {name} to {}", dir.display()))
    }
}

/// A board outline.
pub enum Outline {
    Rect { x0: f64, y0: f64, x1: f64, y1: f64, r: f64 },
    Poly(Vec<(f64, f64)>),
}

/// What makes a rule area more than a keep-out: its keep-in mark, its height limits and its room
/// binding. The default is a plain keep-out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AreaMark {
    pub keep_in: Option<KeepIn>,
    pub height: Option<HeightLimit>,
    pub room: Option<RoomBinding>,
}

impl AreaMark {
    /// Set the keep-in mark and height data on a zone (the keep-out flags stay as they are).
    fn apply_to(&self, zone: &mut Zone) {
        if self.keep_in.is_none() && self.height.is_none() {
            return;
        }
        let k = zone.keepout.get_or_insert_with(Keepout::default);
        if self.keep_in.is_some() {
            k.keep_in = self.keep_in;
        }
        if self.height.is_some() {
            k.height = self.height;
        }
    }
}

/// Settings for a new zone or rule area, or changes to an existing one (`None` = leave as is).
#[derive(Clone, Debug, Default)]
pub struct ZoneSettings {
    pub name: Option<String>,
    pub priority: Option<u32>,
    /// Clearance to other nets (mm).
    pub clearance: Option<f64>,
    /// Minimum copper width (mm).
    pub min_width: Option<f64>,
    pub thermal_gap: Option<f64>,
    pub thermal_bridge: Option<f64>,
    /// "thermal", "solid", "none" or "thru_hole_only" (solid for through-hole, thermal for SMD).
    pub connect: Option<String>,
    /// Island removal: "remove", "keep", or a minimum area in mm² (remove smaller ones).
    pub islands: Option<String>,
    /// Rule areas: what is allowed inside (true = allowed).
    pub allow_tracks: Option<bool>,
    pub allow_vias: Option<bool>,
    pub allow_pads: Option<bool>,
    pub allow_pour: Option<bool>,
    pub allow_footprints: Option<bool>,
    /// Zone degassing voids: `Some(Some(d))` enables, `Some(None)` disables (`degassing=none`).
    pub degassing: Option<Option<ticad_model::defaults::ZoneDegassing>>,
}

impl ZoneSettings {
    /// Parse `key=value` words (clearance=0.2 min=0.25 priority=1 thermal=0.5,0.5
    /// connect=solid islands=remove name=GND tracks=no vias=yes pads=yes pour=no footprints=yes).
    pub fn parse(words: &[&str]) -> Result<ZoneSettings, String> {
        let mut z = ZoneSettings::default();
        let yn = |v: &str| match v {
            "yes" | "y" | "allowed" | "1" | "true" => Ok(true),
            "no" | "n" | "not_allowed" | "0" | "false" => Ok(false),
            _ => Err(format!("'{v}': use yes or no")),
        };
        let num = |k: &str, v: &str| v.trim_end_matches("mm").parse::<f64>().map_err(|_| format!("{k}={v}: not a number"));
        for w in words {
            let Some((k, v)) = w.split_once('=') else { return Err(format!("'{w}': expected key=value")) };
            match k {
                "name" => z.name = Some(v.to_owned()),
                "priority" | "prio" => z.priority = Some(v.parse().map_err(|_| format!("priority={v}: not a number"))?),
                "clearance" | "clr" => z.clearance = Some(num(k, v)?),
                "min" | "min_width" | "minwidth" => z.min_width = Some(num(k, v)?),
                "thermal" => {
                    let (g, b) = v.split_once(',').ok_or("thermal=GAP,BRIDGE")?;
                    z.thermal_gap = Some(num(k, g)?);
                    z.thermal_bridge = Some(num(k, b)?);
                }
                "thermal_gap" => z.thermal_gap = Some(num(k, v)?),
                "thermal_bridge" | "spoke" => z.thermal_bridge = Some(num(k, v)?),
                "connect" | "pads_connect" => {
                    if !matches!(v, "thermal" | "solid" | "none" | "thru_hole_only") {
                        return Err(format!("connect={v}: thermal, solid, none or thru_hole_only"));
                    }
                    z.connect = Some(v.to_owned());
                }
                "islands" => {
                    if !(matches!(v, "remove" | "keep") || v.parse::<f64>().is_ok()) {
                        return Err(format!("islands={v}: remove, keep, or a minimum area in mm²"));
                    }
                    z.islands = Some(v.to_owned());
                }
                "tracks" => z.allow_tracks = Some(yn(v)?),
                "vias" => z.allow_vias = Some(yn(v)?),
                "pads" => z.allow_pads = Some(yn(v)?),
                "pour" | "copperpour" | "fill" => z.allow_pour = Some(yn(v)?),
                "footprints" => z.allow_footprints = Some(yn(v)?),
                "degassing" | "degas" => {
                    if matches!(v.to_ascii_lowercase().as_str(), "none" | "off" | "no") {
                        z.degassing = Some(None);
                    } else {
                        let parts: Vec<&str> = v.split(',').collect();
                        if parts.len() != 3 {
                            return Err("degassing=SHAPE,SIZE,PITCH (e.g. degassing=circle,0.8,2.5) or degassing=none".into());
                        }
                        let shape = ticad_model::defaults::DegassingShape::from_name(parts[0])
                            .ok_or_else(|| format!("degassing shape '{}': use circle or square", parts[0]))?;
                        let size = mm_f64(num(k, parts[1])?);
                        let pitch = mm_f64(num(k, parts[2])?);
                        if size <= 0 || pitch <= size {
                            return Err("degassing requires size > 0 and pitch > size".into());
                        }
                        z.degassing = Some(Some(ticad_model::defaults::ZoneDegassing { shape, size, pitch }));
                    }
                }
                _ => return Err(format!("unknown zone setting '{k}'")),
            }
        }
        Ok(z)
    }
}

fn child_list<'a>(list: &'a mut [Sexpr], head: &str) -> Option<&'a mut Vec<Sexpr>> {
    list.iter_mut().find(|x| x.is(head)).and_then(|x| x.as_list_mut())
}

/// Set `(head value)` among `list`'s children (replacing, or adding before `before` heads).
fn set_child(list: &mut Vec<Sexpr>, head: &str, value: Sexpr) {
    let node = l(vec![at(head), value]);
    match list.iter_mut().find(|x| x.is(head)) {
        Some(c) => *c = node,
        None => {
            let pos = list.iter().position(|x| x.is("polygon") || x.is("filled_polygon")).unwrap_or(list.len());
            list.insert(pos, node);
        }
    }
}

/// Apply settings to a `(zone ...)` node.
fn apply_zone_settings(node: &mut Sexpr, z: &ZoneSettings) {
    let Some(list) = node.as_list_mut() else { return };
    if let Some(n) = &z.name {
        set_child(list, "name", st(n));
    }
    if let Some(p) = z.priority {
        set_child(list, "priority", at(&p.to_string()));
    }
    if let Some(m) = z.min_width {
        set_child(list, "min_thickness", at(&fmt_num(m)));
    }
    if z.clearance.is_some() || z.connect.is_some() {
        if !list.iter().any(|x| x.is("connect_pads")) {
            let pos = list.iter().position(|x| x.is("min_thickness") || x.is("polygon")).unwrap_or(list.len());
            list.insert(pos, l(vec![at("connect_pads"), l(vec![at("clearance"), at("0.2")])]));
        }
        let cp = child_list(list, "connect_pads").unwrap();
        if let Some(c) = z.clearance {
            match cp.iter_mut().find(|x| x.is("clearance")) {
                Some(x) => *x = l(vec![at("clearance"), at(&fmt_num(c))]),
                None => cp.push(l(vec![at("clearance"), at(&fmt_num(c))])),
            }
        }
        if let Some(mode) = &z.connect {
            // `(connect_pads [yes|no|thru_hole_only] (clearance ..))`; no keyword = thermal reliefs.
            cp.retain(|x| !matches!(x, Sexpr::Atom(a) if a == "yes" || a == "no" || a == "thru_hole_only"));
            let kw = match mode.as_str() {
                "solid" => Some("yes"),
                "none" => Some("no"),
                "thru_hole_only" => Some("thru_hole_only"),
                _ => None,
            };
            if let Some(kw) = kw {
                cp.insert(1, at(kw));
            }
        }
    }
    if z.thermal_gap.is_some() || z.thermal_bridge.is_some() || z.islands.is_some() {
        if !list.iter().any(|x| x.is("fill")) {
            let pos = list.iter().position(|x| x.is("polygon")).unwrap_or(list.len());
            list.insert(pos, l(vec![at("fill"), at("yes")]));
        }
        let f = child_list(list, "fill").unwrap();
        let mut put = |h: &str, v: String| match f.iter_mut().find(|x| x.is(h)) {
            Some(x) => *x = l(vec![at(h), at(&v)]),
            None => f.push(l(vec![at(h), at(&v)])),
        };
        if let Some(g) = z.thermal_gap {
            put("thermal_gap", fmt_num(g));
        }
        if let Some(b) = z.thermal_bridge {
            put("thermal_bridge_width", fmt_num(b));
        }
        if let Some(i) = &z.islands {
            match i.as_str() {
                "remove" => put("island_removal_mode", "0".into()),
                "keep" => put("island_removal_mode", "1".into()),
                area => {
                    put("island_removal_mode", "2".into());
                    put("island_area_min", area.to_owned());
                }
            }
        }
    }
    let ko = [("tracks", z.allow_tracks), ("vias", z.allow_vias), ("pads", z.allow_pads), ("copperpour", z.allow_pour), ("footprints", z.allow_footprints)];
    if ko.iter().any(|(_, v)| v.is_some())
        && let Some(k) = child_list(list, "keepout") {
            for (h, v) in ko {
                if let Some(v) = v {
                    let val = at(if v { "allowed" } else { "not_allowed" });
                    match k.iter_mut().find(|x| x.is(h)) {
                        Some(x) => *x = l(vec![at(h), val]),
                        None => k.push(l(vec![at(h), val])),
                    }
                }
            }
        }
}

/// Which zone a selector names: "NAME", "NET@LAYER", "NET", or a uuid prefix.
pub(crate) fn zone_matches(b: &Board, z: &Zone, sel: &str) -> bool {
    if !z.name.is_empty() && z.name == sel {
        return true;
    }
    if sel.len() >= 6 && z.uuid.starts_with(sel) {
        return true;
    }
    let (net, layer) = sel.split_once('@').map_or((sel, None), |(n, l)| (n, Some(l)));
    b.net_name(z.net) == net && !z.net.is_none() && layer.is_none_or(|l| z.layers.iter().any(|x| x.name() == l))
}

impl Engine {
    /// Add a copper zone of `net` (or, with `net` None, a rule area) on `layers`, bounded by
    /// `shape` (default: the board outline). Zones are filled straight away.
    pub fn add_zone(&mut self, net: Option<&str>, layers: &[String], shape: Option<Outline>, z: &ZoneSettings) -> R<String> {
        self.add_zone_marked(net, layers, shape, z, &AreaMark::default())
    }

    /// Add a rule area of the kind `mark` describes (keep-out, keep-in, height area or room) as
    /// one commit. A keep-out is `add_zone` with no mark; the other kinds are the same zone with
    /// the keep-in mark, height data or room binding set on it.
    pub fn add_area(&mut self, layers: &[String], shape: Option<Outline>, z: &ZoneSettings, mark: &AreaMark) -> R<String> {
        self.add_zone_marked(None, layers, shape, z, mark)
    }

    fn add_zone_marked(&mut self, net: Option<&str>, layers: &[String], shape: Option<Outline>, z: &ZoneSettings, mark: &AreaMark) -> R<String> {
        let b = self.board()?;
        if let Some(room) = &mark.room {
            match room {
                RoomBinding::Group(g) if !b.groups.iter().any(|x| x.uuid == *g) => {
                    return Err(EngineError(format!("no group with uuid {g} on the board")));
                }
                RoomBinding::Sheet(p) | RoomBinding::Class(p) if p.trim().is_empty() => {
                    return Err(EngineError("a room needs a sheet path, a class or a group".into()));
                }
                _ => {}
            }
        }
        if layers.is_empty() {
            return Err(EngineError("a zone needs at least one layer".into()));
        }
        let mut lids = Vec::new();
        for n in layers {
            let id = self.layer(n)?;
            if net.is_some() && !b.copper_stack().contains(&id) {
                return Err(EngineError(format!("{n} is not a copper layer")));
            }
            lids.push(id);
        }
        if let Some(n) = net
            && b.net(n).is_none() {
                return Err(EngineError(format!("no net '{n}' on the board (import the netlist first)")));
            }
        let pts: Vec<(f64, f64)> = match shape {
            Some(Outline::Poly(p)) => p,
            Some(Outline::Rect { x0, y0, x1, y1, .. }) => vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)],
            None => {
                let bodies = ticad_route::board_bodies(b);
                if bodies.is_empty() {
                    return Err(EngineError("the board has no closed outline: give the zone's corners".into()));
                } else if bodies.len() == 1 {
                    bodies[0].outer.iter().map(|p| (p.x / 1e6, p.y / 1e6)).collect()
                } else {
                    let mut min_x = f64::INFINITY;
                    let mut min_y = f64::INFINITY;
                    let mut max_x = f64::NEG_INFINITY;
                    let mut max_y = f64::NEG_INFINITY;
                    for p in bodies.iter().flat_map(|body| body.outer.iter()) {
                        let x = p.x / 1e6;
                        let y = p.y / 1e6;
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x);
                        max_y = max_y.max(y);
                    }
                    vec![(min_x, min_y), (max_x, min_y), (max_x, max_y), (min_x, max_y)]
                }
            }
        };
        let zone_defaults = b.zone_defaults;
        let dup_note = z
            .name
            .as_deref()
            .and_then(|n| crate::setup::zone_defaults::duplicate_name_note(b, n, &[]));
        let s = self.s_mut()?;
        let mut tree = s.current_tree();
        let list = tree.as_list_mut().ok_or_else(|| EngineError("bad board tree".into()))?;
        // Numbered-net boards (net declarations at the top) need the number too.
        let legacy: Option<String> = net.and_then(|n| {
            list.iter().filter(|x| x.is("net")).find_map(|x| (x.arg(1).and_then(|a| a.as_str()) == Some(n)).then(|| x.arg(0).and_then(|a| a.as_str()).unwrap_or("0").to_owned()))
        });
        let has_decls = list.iter().any(|x| x.is("net"));
        let mut node = vec![at("zone")];
        match (net, has_decls) {
            (Some(n), true) => {
                node.push(l(vec![at("net"), at(legacy.as_deref().unwrap_or("0"))]));
                node.push(l(vec![at("net_name"), st(n)]));
            }
            (Some(n), false) => node.push(l(vec![at("net"), st(n)])),
            (None, true) => {
                node.push(l(vec![at("net"), at("0")]));
                node.push(l(vec![at("net_name"), st("")]));
            }
            (None, false) => {}
        }
        if lids.len() == 1 {
            node.push(l(vec![at("layer"), st(&lids[0].name())]));
        } else {
            let mut v = vec![at("layers")];
            v.extend(lids.iter().map(|l| st(&l.name())));
            node.push(l(v));
        }
        node.push(uuid_node());
        node.push(l(vec![at("hatch"), at("edge"), at("0.5")]));
        if net.is_some() {
            let mut cp = vec![at("connect_pads")];
            match zone_defaults.pad_connection {
                ticad_model::board::ZoneConnection::Full => cp.push(at("yes")),
                ticad_model::board::ZoneConnection::None => cp.push(at("no")),
                ticad_model::board::ZoneConnection::ThtThermal => cp.push(at("thru_hole_only")),
                ticad_model::board::ZoneConnection::Thermal => {}
            }
            cp.push(l(vec![at("clearance"), at(&crate::mm(zone_defaults.clearance))]));
            node.push(l(cp));
            node.push(l(vec![at("min_thickness"), at(&crate::mm(zone_defaults.min_width))]));
            node.push(l(vec![at("filled_areas_thickness"), at("no")]));
            let mut fill_node = vec![
                at("fill"),
                at("yes"),
                l(vec![at("thermal_gap"), at(&crate::mm(zone_defaults.thermal_gap))]),
                l(vec![at("thermal_bridge_width"), at(&crate::mm(zone_defaults.thermal_bridge_width))]),
            ];
            if zone_defaults.fill_mode == ticad_model::defaults::ZoneFillMode::Hatch {
                fill_node.push(l(vec![at("mode"), at("hatch")]));
                fill_node.push(l(vec![at("hatch_thickness"), at(&crate::mm(zone_defaults.hatch_width))]));
                fill_node.push(l(vec![at("hatch_gap"), at(&crate::mm(zone_defaults.hatch_gap))]));
                let deg = zone_defaults.hatch_orientation as f64 / ticad_model::numeric::UDEG_PER_DEG as f64;
                fill_node.push(l(vec![at("hatch_orientation"), at(&format!("{deg}"))]));
            }
            node.push(l(fill_node));
        } else {
            node.push(l(vec![at("connect_pads"), l(vec![at("clearance"), at("0")])]));
            node.push(l(vec![at("min_thickness"), at("0.25")]));
            node.push(l(vec![at("filled_areas_thickness"), at("no")]));
            let a = |h: &str, v: Option<bool>, d: bool| l(vec![at(h), at(if v.unwrap_or(d) { "allowed" } else { "not_allowed" })]);
            node.push(l(vec![
                at("keepout"),
                a("tracks", z.allow_tracks, false),
                a("vias", z.allow_vias, false),
                a("pads", z.allow_pads, true),
                a("copperpour", z.allow_pour, false),
                a("footprints", z.allow_footprints, true),
            ]));
        }
        let mut ptsn = vec![at("pts")];
        ptsn.extend(pts.iter().map(|p| xy("xy", p.0, p.1)));
        node.push(l(vec![at("polygon"), l(ptsn)]));
        let mut node = l(node);
        apply_zone_settings(&mut node, z);
        let numbers = s.legacy_nets();
        let mut item = s.item_from_node(&node, &numbers).ok_or_else(|| EngineError("the zone did not read back as a zone".into()))?;
        let zone_uuid = match &mut item {
            Item::Zone(zz) => {
                mark.apply_to(zz);
                Some(zz.uuid.clone())
            }
            _ => None,
        };
        // The zone and its fill are one commit.
        let mut initial_ops = vec![Op::Add(item)];
        if net.is_some()
            && let Some(Some(d)) = z.degassing
            && let Some(uuid) = zone_uuid.as_ref()
        {
            let mut degas = self.board()?.zone_degassing.clone();
            degas.insert(uuid.clone(), d);
            initial_ops.push(Op::SetBoardPart(ticad_core::ops::BoardPart::ZoneDegassing(degas)));
        }
        let (mut group, fill_msg) = match self.with_zone_fills(initial_ops, net.is_some()) {
            Ok(g) => g,
            Err(e) => {
                self.s_mut()?.discard_new_nets();
                return Err(e);
            }
        };
        if let (Some(room), Some(uuid)) = (&mark.room, zone_uuid.as_ref()) {
            let mut rooms = self.board()?.rooms.clone();
            rooms.insert(uuid.clone(), room.clone());
            group.push(Op::SetRooms(rooms));
        }
        if net.is_some()
            && let Some(uuid) = zone_uuid.as_deref()
        {
            let b_now = self.board()?;
            let style = ticad_model::defaults::ZoneFillStyle::from_defaults(&zone_defaults);
            if let Some(op) = crate::setup::zone_defaults::fill_style_op_for_new_zone(b_now, uuid, style) {
                group.push(op);
            }
        }
        self.apply_ops_with_thieving_regen(group)?;
        self.scene = None;
        self.discard_route();
        self.invalidate_drc();
        let what = match net {
            Some(n) => format!("zone [{n}]"),
            None => "rule area".into(),
        };
        let mut fill = if net.is_some() { format!("; {fill_msg}") } else { String::new() };
        // The new zone is the last one in file order.
        if let Some(zn) = self.board()?.zones.iter().last()
            && net.is_some() && zn.fills.is_empty() {
                fill.push_str(if zn.island_removal == 1 {
                    "\n  the fill is empty: nothing of the zone's area is left after clearances"
                } else {
                    "\n  the fill is empty: copper not connected to a pad or via of the net is removed as an island (islands=remove); add vias to the net's pads, or set islands=keep"
                });
            }
        let extra = dup_note.map(|n| format!(" ({n})")).unwrap_or_default();
        Ok(format!("added {what} on {} ({} corners){fill}{extra}. One undo step.", layers.join(", "), pts.len()))
    }

    /// Add a per-layer cut-out polygon inside a copper zone, then refill (T2.462, REQ_RTE_124).
    pub fn add_zone_cutout(&mut self, zone_sel: &str, layer: &str, polygon: &[(f64, f64)]) -> R<String> {
        if polygon.len() < 3 {
            return Err(EngineError("zone cut-out polygon needs at least 3 points".into()));
        }
        if polygon.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
            return Err(EngineError("zone cut-out coordinates must be finite".into()));
        }
        let area2: f64 = polygon
            .windows(2)
            .map(|w| w[0].0 * w[1].1 - w[1].0 * w[0].1)
            .sum::<f64>()
            + polygon.last().unwrap().0 * polygon[0].1
            - polygon[0].0 * polygon.last().unwrap().1;
        if area2.abs() < 1e-12 {
            return Err(EngineError("zone cut-out polygon has zero area".into()));
        }
        let lid = self.layer(layer)?;
        let b = self.board()?;
        if !b.copper_stack().contains(&lid) {
            return Err(EngineError(format!("{layer} is not a copper layer")));
        }
        let matches: Vec<&Zone> = b
            .zones
            .iter()
            .filter(|z| z.keepout.is_none() && zone_matches(b, z, zone_sel) && z.layers.contains(lid))
            .collect();
        let target = match matches.as_slice() {
            [] => return Err(EngineError(format!("no copper zone matches '{zone_sel}' on {layer}"))),
            [z] => (*z).clone(),
            _ => return Err(EngineError(format!("multiple zones match '{zone_sel}' on {layer}; use a zone name or uuid prefix"))),
        };
        let pts: Vec<Point> = polygon.iter().map(|&(x, y)| Point::mm(x, y)).collect();
        let mut cutouts = b.zone_cutouts.clone();
        cutouts.entry(target.uuid.clone()).or_default().push((lid, pts));
        let ops = vec![Op::SetBoardPart(ticad_core::ops::BoardPart::ZoneCutouts(cutouts))];
        let (group, fill_msg) = self.with_zone_fills(ops, true)?;
        self.apply_ops_with_thieving_regen(group)?;
        self.scene = None;
        self.discard_route();
        self.invalidate_drc();
        Ok(format!("added cut-out ({} corners) on {layer}; {fill_msg}. One undo step.", polygon.len()))
    }

    /// Change settings of the zones (or rule areas) a selector names, then refill.
    pub fn set_zone(&mut self, sel: &str, z: &ZoneSettings) -> R<String> {
        let b = self.board()?;
        let uuids: Vec<String> = b.zones.iter().filter(|zz| zone_matches(b, zz, sel)).map(|zz| zz.uuid.clone()).collect();
        if uuids.is_empty() {
            return Err(EngineError(format!("no zone matches '{sel}' (use a zone name, NET, NET@LAYER or a uuid prefix; ?z lists them)")));
        }
        let dup_note = z
            .name
            .as_deref()
            .and_then(|n| crate::setup::zone_defaults::duplicate_name_note(b, n, &uuids));
        let s = self.s_mut()?;
        let numbers = s.legacy_nets();
        let mut tree = s.current_tree();
        let mut ops = Vec::new();
        if let Some(list) = tree.as_list_mut() {
            for n in list.iter_mut().filter(|x| x.is("zone")) {
                if n.child_str("uuid").is_some_and(|u| uuids.iter().any(|x| x == u)) {
                    apply_zone_settings(n, z);
                    let item = s.item_from_node(n, &numbers).ok_or_else(|| EngineError("a zone did not read back after its settings changed".into()))?;
                    ops.push(Op::Replace(item));
                }
            }
        }
        if let Some(degas_opt) = z.degassing {
            let mut degas = self.board()?.zone_degassing.clone();
            for u in &uuids {
                match degas_opt {
                    Some(d) => {
                        degas.insert(u.clone(), d);
                    }
                    None => {
                        degas.remove(u);
                    }
                }
            }
            ops.push(Op::SetBoardPart(ticad_core::ops::BoardPart::ZoneDegassing(degas)));
        }
        // The changed zones and their refill are one commit.
        let (group, fill) = match self.with_zone_fills(ops, true) {
            Ok(g) => g,
            Err(e) => {
                self.s_mut()?.discard_new_nets();
                return Err(e);
            }
        };
        self.apply_ops_with_thieving_regen(group)?;
        self.scene = None;
        self.discard_route();
        self.invalidate_drc();
        let extra = dup_note.map(|n| format!(" ({n})")).unwrap_or_default();
        Ok(format!("updated {} zone(s) matching '{sel}'; {fill}{extra}. One undo step.", uuids.len()))
    }

    /// Set the fill priority of the zones matching `sel`, then refill in one undo step.
    pub fn set_zone_priority(&mut self, sel: &str, priority: u32) -> R<String> {
        self.set_zone(sel, &ZoneSettings { priority: Some(priority), ..Default::default() })
    }

    /// Reorder one copper zone in the priority-ordered zone list (`up`, `down`, `top`, `bottom`),
    /// then refill in one undo step.
    pub fn reorder_zone(&mut self, sel: &str, dir: ZoneOrder) -> R<String> {
        let b = self.board()?;
        let mut ordered: Vec<(String, u32)> = b
            .zones
            .iter()
            .filter(|z| z.keepout.is_none())
            .map(|z| (z.uuid.clone(), z.priority))
            .collect();
        ordered.sort_by_key(|z| std::cmp::Reverse(z.1));

        let matches: Vec<String> = b
            .zones
            .iter()
            .filter(|z| z.keepout.is_none() && zone_matches(b, z, sel))
            .map(|z| z.uuid.clone())
            .collect();
        let target_uuid = match matches.as_slice() {
            [] => {
                return Err(EngineError(format!(
                    "no copper zone matches '{sel}' (use a zone name, NET, NET@LAYER or a uuid prefix; ?z lists them)"
                )));
            }
            [u] => u.clone(),
            _ => {
                return Err(EngineError(format!(
                    "multiple copper zones match '{sel}'; use a zone name or uuid prefix"
                )));
            }
        };

        let pos = ordered
            .iter()
            .position(|(u, _)| u == &target_uuid)
            .expect("matched copper zone must be in ordered list");

        let mut updates: Vec<(String, u32)> = Vec::new();
        match dir {
            ZoneOrder::Top => {
                if ordered.len() > 1 && !(pos == 0 && ordered[0].1 > ordered[1].1) {
                    updates.push((target_uuid.clone(), ordered[0].1.saturating_add(1)));
                }
            }
            ZoneOrder::Bottom => {
                if ordered.len() > 1 && !(pos + 1 == ordered.len() && ordered[pos].1 < ordered[pos - 1].1) {
                    let min_pri = ordered.last().unwrap().1;
                    if min_pri > 0 {
                        updates.push((target_uuid.clone(), min_pri - 1));
                    } else {
                        if ordered[pos].1 != 0 {
                            updates.push((target_uuid.clone(), 0));
                        }
                        for (i, (u, pri)) in ordered.iter().enumerate() {
                            if i != pos {
                                updates.push((u.clone(), pri.saturating_add(1)));
                            }
                        }
                    }
                }
            }
            ZoneOrder::Up => {
                if pos == 0 {
                    if ordered.len() > 1 && ordered[0].1 == ordered[1].1 {
                        updates.push((target_uuid.clone(), ordered[0].1.saturating_add(1)));
                    }
                } else {
                    let target_pri = ordered[pos - 1].1.saturating_add(1);
                    updates.push((target_uuid.clone(), target_pri));
                    if pos >= 2 {
                        let mut min_allowed = target_pri.saturating_add(1);
                        for i in (0..=pos - 2).rev() {
                            if ordered[i].1 < min_allowed {
                                updates.push((ordered[i].0.clone(), min_allowed));
                                min_allowed = min_allowed.saturating_add(1);
                            } else {
                                break;
                            }
                        }
                    }
                }
            }
            ZoneOrder::Down => {
                if pos + 1 == ordered.len() {
                    if pos > 0 && ordered[pos].1 == ordered[pos - 1].1 {
                        if ordered[pos].1 > 0 {
                            updates.push((target_uuid.clone(), ordered[pos].1 - 1));
                        } else {
                            for (u, pri) in &ordered[..pos] {
                                updates.push((u.clone(), pri.saturating_add(1)));
                            }
                        }
                    }
                } else {
                    let below_pri = ordered[pos + 1].1;
                    let floor_pri = if pos + 2 < ordered.len() { Some(ordered[pos + 2].1) } else { None };
                    if below_pri > 0 && floor_pri.is_none_or(|f| below_pri - 1 > f) {
                        updates.push((target_uuid.clone(), below_pri - 1));
                    } else {
                        let target_pri = floor_pri.map_or(0, |f| f.saturating_add(1));
                        if ordered[pos].1 != target_pri {
                            updates.push((target_uuid.clone(), target_pri));
                        }
                        let mut min_allowed = target_pri.saturating_add(1);
                        for i in (0..=pos + 1).rev() {
                            if i == pos {
                                continue;
                            }
                            if ordered[i].1 < min_allowed {
                                updates.push((ordered[i].0.clone(), min_allowed));
                                min_allowed = min_allowed.saturating_add(1);
                            } else {
                                break;
                            }
                        }
                    }
                }
            }
        }

        if updates.is_empty() {
            return Ok(format!("zone '{sel}' is already in that position"));
        }

        let s = self.s_mut()?;
        let numbers = s.legacy_nets();
        let mut tree = s.current_tree();
        let mut ops = Vec::new();
        if let Some(list) = tree.as_list_mut() {
            for n in list.iter_mut().filter(|x| x.is("zone")) {
                if let Some(u) = n.child_str("uuid")
                    && let Some(&(_, pri)) = updates.iter().find(|(uuid, _)| uuid == u)
                {
                    let zs = ZoneSettings { priority: Some(pri), ..Default::default() };
                    apply_zone_settings(n, &zs);
                    let item = s
                        .item_from_node(n, &numbers)
                        .ok_or_else(|| EngineError("a zone did not read back after its priority changed".into()))?;
                    ops.push(Op::Replace(item));
                }
            }
        }
        let (group, fill) = self.with_zone_fills(ops, true)?;
        self.s_mut()?.apply(group).map_err(|e| EngineError(e.0))?;
        self.scene = None;
        self.discard_route();
        self.invalidate_drc();
        Ok(format!("reordered zone '{sel}'; {fill}. One undo step."))
    }

    /// One line per zone and rule area, ordered by priority (highest first).
    pub fn zones_text(&self) -> R<String> {
        let b = self.board()?;
        if b.zones.is_empty() {
            return Ok("no zones".into());
        }
        let mut zones: Vec<&ticad_model::board::Zone> = b.zones.iter().collect();
        zones.sort_by_key(|z| std::cmp::Reverse(z.priority));
        let mut o = String::new();
        for z in zones {
            let layers: Vec<String> = z.layers.iter().map(|l| l.name()).collect();
            let what = match &z.keepout {
                Some(k) => {
                    let f = |a: bool| if a { "yes" } else { "no" };
                    format!("rule area: tracks={} vias={} pads={} pour={} footprints={}", f(!k.tracks), f(!k.vias), f(!k.pads), f(!k.copperpour), f(!k.footprints))
                }
                None => format!(
                    "zone [{}] priority={} clearance={} min={} thermal={},{} connect={:?} islands={} fill: {} polygon(s)",
                    b.net_name(z.net),
                    z.priority,
                    to_mm(z.clearance),
                    to_mm(z.min_thickness),
                    to_mm(z.thermal_gap),
                    to_mm(z.thermal_bridge_width),
                    z.pad_connection,
                    match z.island_removal {
                        0 => "remove".to_string(),
                        1 => "keep".to_string(),
                        _ => format!("{}", z.min_island_area),
                    },
                    z.fills.len()
                ),
            };
            o.push_str(&format!("{} {} on {} — {what}\n", if z.name.is_empty() { "-" } else { &z.name }, &z.uuid[..8.min(z.uuid.len())], layers.join(",")));
        }
        Ok(o)
    }
}

/// Direction for [`Engine::reorder_zone`] in the priority-ordered zone list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneOrder {
    Up,
    Down,
    Top,
    Bottom,
}

impl ZoneOrder {
    /// Parse `"up"`, `"down"`, `"top"`, or `"bottom"` (case-insensitive).
    pub fn parse(s: &str) -> Result<Self, EngineError> {
        match s.trim().to_ascii_lowercase().as_str() {
            "up" => Ok(Self::Up),
            "down" => Ok(Self::Down),
            "top" => Ok(Self::Top),
            "bottom" => Ok(Self::Bottom),
            other => Err(EngineError(format!(
                "invalid reorder direction '{other}'; expected up, down, top, or bottom"
            ))),
        }
    }
}

/// Netclass values to set (mm); None = leave (or, for a new class, copy Default).
#[derive(Clone, Debug, Default)]
pub struct NetclassSettings {
    pub clearance: Option<f64>,
    pub track_width: Option<f64>,
    pub via_diameter: Option<f64>,
    pub via_drill: Option<f64>,
    /// Differential pair width and gap, and the gap between a differential pair's vias (REQ_RUL_027).
    pub diff_pair_width: Option<f64>,
    pub diff_pair_gap: Option<f64>,
    pub diff_pair_via_gap: Option<f64>,
    /// Microvia diameter and drill (REQ_RUL_027).
    pub microvia_diameter: Option<f64>,
    pub microvia_drill: Option<f64>,
    /// Net name patterns assigned to the class (each tried as a `*`/`?` wildcard and as a
    /// whole-name regular expression). They move here from any other class, as do explicit
    /// assignments of the nets they match, so the class applies to those nets.
    pub patterns: Vec<String>,
    /// Patterns added to the class while the nets stay in their other classes too (several
    /// classes per net; the class priority decides which values apply).
    pub also: Vec<String>,
}

impl NetclassSettings {
    /// `clearance=0.15 width=0.25 via=0.6/0.3 diffwidth=0.2 diffgap=0.15 viagap=0.5 microvia=0.3/0.1 nets=GND,+3V3,/USB* also=/I2C_.*`
    pub fn parse(words: &[&str]) -> Result<NetclassSettings, String> {
        let mut n = NetclassSettings::default();
        let num = |k: &str, v: &str| v.trim_end_matches("mm").parse::<f64>().map_err(|_| format!("{k}={v}: not a number"));
        for w in words {
            let Some((k, v)) = w.split_once('=') else { return Err(format!("'{w}': expected key=value")) };
            match k {
                "clearance" | "clr" => n.clearance = Some(num(k, v)?),
                "width" | "track" | "track_width" => n.track_width = Some(num(k, v)?),
                "via" => {
                    let (d, h) = v.split_once('/').ok_or("via=DIAMETER/DRILL, e.g. via=0.6/0.3")?;
                    n.via_diameter = Some(num(k, d)?);
                    n.via_drill = Some(num(k, h)?);
                }
                "diffwidth" | "diff_width" => n.diff_pair_width = Some(num(k, v)?),
                "diffgap" | "diff_gap" => n.diff_pair_gap = Some(num(k, v)?),
                "viagap" | "via_gap" => n.diff_pair_via_gap = Some(num(k, v)?),
                "microvia" => {
                    let (d, h) = v.split_once('/').ok_or("microvia=DIAMETER/DRILL, e.g. microvia=0.3/0.1")?;
                    n.microvia_diameter = Some(num(k, d)?);
                    n.microvia_drill = Some(num(k, h)?);
                }
                "nets" | "net" | "pattern" => n.patterns.extend(v.split(',').filter(|p| !p.is_empty()).map(str::to_owned)),
                "also" => n.also.extend(v.split(',').filter(|p| !p.is_empty()).map(str::to_owned)),
                _ => return Err(format!("unknown netclass setting '{k}' (clearance= width= via=D/d diffwidth= diffgap= viagap= microvia=D/d nets= also=)")),
            }
        }
        Ok(n)
    }
}

impl Engine {
    /// Create or change a netclass (and assign net patterns to it). The change is one undoable
    /// commit; the board's `.kicad_pro` is written when the board is saved.
    pub fn set_netclass(&mut self, name: &str, n: &NetclassSettings) -> R<String> {
        use ticad_model::{NetClass, NetId};
        let path = self.s()?.path.clone().ok_or_else(|| EngineError("the board has no file".into()))?;
        let pro = path.with_extension("kicad_pro");
        let b = self.board()?;
        let r = &b.rules;
        let mut classes: Vec<NetClass> = r.netclasses().to_vec();
        let mut map: std::collections::HashMap<String, Vec<usize>> = r.net_to_class().clone();
        let blank = |name: &str| NetClass { name: name.to_owned(), clearance: None, track_width: None, via_diameter: None, via_drill: None, diff_pair_gap: None, microvia_diameter: None, microvia_drill: None, diff_pair_width: None, diff_pair_via_gap: None, priority: None, patterns: Vec::new() };
        // KiCad's Default class carries the board rules; it goes first, so every class index moves.
        if !classes.iter().any(|c| c.name == "Default") {
            let mut d = blank("Default");
            d.clearance = Some(r.clearance);
            d.track_width = Some(r.track_width);
            d.via_diameter = Some(r.via_size);
            d.via_drill = Some(r.via_drill);
            d.priority = Some(i64::from(i32::MAX));
            classes.insert(0, d);
            for v in map.values_mut() {
                for i in v.iter_mut() {
                    *i += 1;
                }
            }
        }
        let created = !classes.iter().any(|c| c.name == name);
        if created {
            let mut c = classes.iter().find(|c| c.name == "Default").cloned().unwrap_or_else(|| blank(name));
            c.name = name.to_owned();
            c.priority = Some(classes.iter().filter(|c| c.name != "Default").count() as i64);
            c.patterns = Vec::new();
            classes.push(c);
        }
        let k = classes.iter().position(|c| c.name == name).expect("the class is in the list");
        let mm = ticad_model::units::mm_f64;
        let c = &mut classes[k];
        let slots = [
            (n.clearance, &mut c.clearance),
            (n.track_width, &mut c.track_width),
            (n.via_diameter, &mut c.via_diameter),
            (n.via_drill, &mut c.via_drill),
            (n.diff_pair_width, &mut c.diff_pair_width),
            (n.diff_pair_gap, &mut c.diff_pair_gap),
            (n.diff_pair_via_gap, &mut c.diff_pair_via_gap),
            (n.microvia_diameter, &mut c.microvia_diameter),
            (n.microvia_drill, &mut c.microvia_drill),
        ];
        for (val, slot) in slots {
            if let Some(x) = val {
                *slot = Some(mm(x));
            }
        }
        // A pattern moves to this class from every other one; `also` only adds it here.
        for p in &n.patterns {
            for c in classes.iter_mut() {
                c.patterns.retain(|x| x != p);
            }
            classes[k].patterns.push(p.clone());
        }
        for p in &n.also {
            classes[k].patterns.retain(|x| x != p);
            classes[k].patterns.push(p.clone());
        }
        // Explicit per-net assignments win over patterns: move the nets `nets=` matches.
        if !n.patterns.is_empty() {
            for (net, cls) in map.iter_mut() {
                if n.patterns.iter().any(|p| ticad_model::netclass::pattern_matches(p, net)) {
                    *cls = vec![k];
                }
            }
        }
        self.s_mut()?.set_netclasses(classes, map).map_err(|e| EngineError(e.0))?;
        self.invalidate_drc();
        let b = self.board()?;
        let idx = b.rules.netclasses().iter().position(|c| c.name == name);
        let cls = idx.map(|k| &b.rules.netclasses()[k]);
        // Nets in the class, and those for which it is the first class (its values apply).
        let (mut members, mut first) = (0, 0);
        if let Some(k) = idx {
            for i in 1..b.nets.len() {
                let order = ticad_model::netclass::classes_of_net(b, NetId(i as u32));
                members += order.contains(&k) as usize;
                first += (order.first() == Some(&k)) as usize;
            }
        }
        Ok(format!(
            "{} netclass {name} in {}: clearance {} width {} via {}/{} | {members} net(s) in it, {first} with it as their first class",
            if created { "created" } else { "updated" },
            pro.display(),
            crate::opt_mm(cls.and_then(|c| c.clearance)),
            crate::opt_mm(cls.and_then(|c| c.track_width)),
            crate::opt_mm(cls.and_then(|c| c.via_diameter)),
            crate::opt_mm(cls.and_then(|c| c.via_drill)),
        ))
    }
}
