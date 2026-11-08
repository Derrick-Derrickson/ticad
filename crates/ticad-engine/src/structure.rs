//! Structural board edits: adding footprints from a netlist, placement tables, the board
//! outline. These change the file's tree, so they rebuild the session (undo history and
//! checkpoints are cleared; saving stays lossless).

use crate::{unrouted_count, Engine, EngineError, R};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use ticad_core::Op;
use ticad_model::*;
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

/// One component of a netlist.
#[derive(Debug, Clone)]
pub struct NetComp {
    pub reference: String,
    pub value: String,
    pub footprint: String,
    /// Extra fields (mpn, manufacturer, LCSC, ...), in file order.
    pub props: Vec<(String, String)>,
}

/// A parsed KiCad netlist (`.net`).
pub struct Netlist {
    pub comps: Vec<NetComp>,
    /// (ref, pin) -> net name.
    pub pins: BTreeMap<(String, String), String>,
}

pub fn read_netlist(path: &Path) -> R<Netlist> {
    let src = std::fs::read_to_string(path).map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
    let tree = ticad_sexpr::parse(&src).map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
    let mut comps = Vec::new();
    if let Some(c) = tree.child("components") {
        for comp in c.children("comp") {
            let Some(r) = comp.child_str("ref") else { continue };
            let mut props: Vec<(String, String)> = Vec::new();
            for p in comp.children("property") {
                if let (Some(n), Some(v)) = (p.child_str("name"), p.child_str("value")) {
                    props.push((n.to_owned(), v.to_owned()));
                }
            }
            if let Some(f) = comp.child("fields") {
                for fl in f.children("field") {
                    if let (Some(n), Some(v)) = (fl.child_str("name"), fl.arg(1).and_then(|x| x.as_str())) {
                        if !props.iter().any(|(k, _)| k == n) {
                            props.push((n.to_owned(), v.to_owned()));
                        }
                    }
                }
            }
            comps.push(NetComp {
                reference: r.to_owned(),
                value: comp.child_str("value").unwrap_or("").to_owned(),
                footprint: comp.child_str("footprint").unwrap_or("").to_owned(),
                props,
            });
        }
    }
    let mut pins = BTreeMap::new();
    if let Some(nets) = tree.child("nets") {
        for net in nets.children("net") {
            let name = net.child_str("name").unwrap_or("").to_owned();
            for node in net.children("node") {
                if let (Some(r), Some(p)) = (node.child_str("ref"), node.child_str("pin")) {
                    pins.insert((r.to_owned(), p.to_owned()), name.clone());
                }
            }
        }
    }
    Ok(Netlist { comps, pins })
}

/// Properties copied from the netlist onto footprints (so BOM/CPL exports can use them).
/// Everything else (description, board-rev, ...) is design-level and left out.
fn wanted_prop(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    matches!(n.as_str(), "mpn" | "manufacturer" | "lcsc" | "lcsc part" | "lcsc part #" | "jlcpcb part #" | "datasheet" | "supplier" | "supplier part")
}

/// Expand `${VAR}` in a library-table URI.
fn expand(uri: &str, board_dir: Option<&Path>) -> String {
    let mut out = String::new();
    let mut rest = uri;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('}') else { break };
        let var = &rest[i + 2..i + j];
        let val = if var == "KIPRJMOD" {
            board_dir.map(|d| d.display().to_string())
        } else {
            std::env::var(var).ok().or_else(|| (var.starts_with("KICAD") && var.ends_with("_FOOTPRINT_DIR")).then(|| "/usr/share/kicad/footprints".to_string()))
        };
        out.push_str(&val.unwrap_or_default());
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out
}

/// Library name -> directory, from a KiCad `fp-lib-table`.
fn lib_table(path: &Path, board_dir: Option<&Path>) -> Vec<(String, PathBuf)> {
    let Ok(src) = std::fs::read_to_string(path) else { return Vec::new() };
    let Ok(t) = ticad_sexpr::parse(&src) else { return Vec::new() };
    t.children("lib").filter_map(|lb| Some((lb.child_str("name")?.to_owned(), PathBuf::from(expand(lb.child_str("uri")?, board_dir))))).collect()
}

/// Where footprints are looked up, in order.
pub struct FootprintLibs {
    dirs: Vec<PathBuf>,
    tables: Vec<(String, PathBuf)>,
}

impl FootprintLibs {
    pub fn new(extra: &[PathBuf], board: Option<&Path>) -> FootprintLibs {
        let board_dir = board.and_then(|b| std::fs::canonicalize(b).ok()).and_then(|b| b.parent().map(Path::to_path_buf));
        let mut dirs: Vec<PathBuf> = extra.to_vec();
        if let Some(d) = &board_dir {
            dirs.push(d.clone());
        }
        let mut tables = Vec::new();
        if let Some(d) = &board_dir {
            tables.extend(lib_table(&d.join("fp-lib-table"), Some(d)));
        }
        // The newest KiCad configuration's global table.
        if let Some(home) = std::env::var_os("HOME") {
            let cfg = PathBuf::from(home).join(".config/kicad");
            let mut vers: Vec<PathBuf> = std::fs::read_dir(&cfg).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.join("fp-lib-table").exists()).collect();
            vers.sort_by(|a, b| {
                let v = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).map(|n| n.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>()).unwrap_or_default();
                v(b).cmp(&v(a))
            });
            if let Some(v) = vers.first() {
                tables.extend(lib_table(&v.join("fp-lib-table"), board_dir.as_deref()));
            }
        }
        FootprintLibs { dirs, tables }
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

/// Set (or add) properties on an existing board footprint node.
fn set_props(node: &mut Sexpr, props: &[(String, String)]) {
    let Some(list) = node.as_list_mut() else { return };
    for (k, v) in props {
        match list.iter_mut().find(|x| x.is("property") && x.arg(0).and_then(|a| a.as_str()).is_some_and(|n| n.eq_ignore_ascii_case(k))) {
            Some(p) => {
                if let Some(pl) = p.as_list_mut() {
                    if pl.len() > 2 {
                        pl[2] = st(v);
                    }
                }
            }
            None => {
                let pos = list.iter().rposition(|x| x.is("property")).map(|i| i + 1).unwrap_or(list.len());
                list.insert(pos, prop_node(k, v));
            }
        }
    }
}

/// A board `(footprint ...)` node for a library footprint.
fn footprint_node(m: &Sexpr, c: &NetComp, pos: (f64, f64)) -> Result<Sexpr, String> {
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
                if let (Some(v), Some(list)) = (v, p.as_list_mut()) {
                    if list.len() > 2 {
                        list[2] = st(v);
                    }
                }
                out.push(p);
                continue;
            }
            Some("fp_text") => {
                let mut p = ch.clone();
                let kind = p.arg(0).and_then(|x| x.as_str()).unwrap_or("").to_owned();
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
    for (k, v) in c.props.iter().filter(|(k, _)| wanted_prop(k) && !have.contains(&k.to_ascii_lowercase())) {
        extra.push(prop_node(k, v));
    }
    for (k, e) in extra.into_iter().enumerate() {
        out.insert(insert_at + k, e);
    }
    Ok(l(out))
}

impl Engine {
    /// Update the board from a netlist: add footprints it lacks (from `libs`, the board's
    /// folder and KiCad's footprint libraries), set every pad net, and check netlist pins
    /// against footprint pads.
    pub fn import_netlist_with(&mut self, path: &Path, libs: &[PathBuf]) -> R<String> {
        let nl = read_netlist(path)?;
        let board_path = self.s()?.path.clone();
        let b = self.board()?;
        let on_board: BTreeSet<String> = b.footprints.iter().map(|f| f.reference.clone()).collect();
        let missing: Vec<&NetComp> = nl.comps.iter().filter(|c| !on_board.contains(&c.reference)).collect();
        let mut o = String::new();
        let mut added: Vec<String> = Vec::new();
        let mut not_found: Vec<String> = Vec::new();
        // Footprint -> (references, why) for the ones that could not be added.
        let mut failed: BTreeMap<String, (Vec<String>, String)> = BTreeMap::new();
        if !missing.is_empty() {
            let fl = FootprintLibs::new(libs, board_path.as_deref());
            let mut cache: BTreeMap<String, Result<Sexpr, String>> = BTreeMap::new();
            let mut nodes = Vec::new();
            for c in &missing {
                if c.footprint.is_empty() {
                    not_found.push(format!("{} (the netlist gives no footprint)", c.reference));
                    continue;
                }
                let m = cache.entry(c.footprint.clone()).or_insert_with(|| match fl.find(&c.footprint) {
                    Ok(p) => std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display())).and_then(|s| ticad_sexpr::parse(&s).map_err(|e| format!("{}: {e}", p.display()))),
                    Err(tried) => Err(format!("not found (looked in {})", tried.iter().take(4).map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "))),
                });
                match m {
                    Ok(m) => match footprint_node(m, c, (0.0, 0.0)) {
                        Ok(n) => {
                            nodes.push(n);
                            added.push(c.reference.clone());
                        }
                        Err(e) => failed.entry(c.footprint.clone()).or_insert_with(|| (Vec::new(), e)).0.push(c.reference.clone()),
                    },
                    Err(e) => failed.entry(c.footprint.clone()).or_insert_with(|| (Vec::new(), e.clone())).0.push(c.reference.clone()),
                }
            }
            for (fp, (refs, why)) in failed {
                not_found.push(format!("{fp} for {}: {why}", refs.join(" ")));
            }
            if !nodes.is_empty() {
                let s = self.s_mut()?;
                let mut tree = s.current_tree();
                let list = tree.as_list_mut().ok_or_else(|| EngineError("bad board tree".into()))?;
                // After the last footprint (or before the first track), as KiCad orders them.
                let pos = list.iter().rposition(|x| x.is("footprint")).map(|i| i + 1).or_else(|| list.iter().position(|x| x.is("segment") || x.is("via") || x.is("arc") || x.is("zone") || x.is("gr_line") || x.is("gr_rect"))).unwrap_or(list.len());
                for (k, n) in nodes.into_iter().enumerate() {
                    list.insert(pos + k, n);
                }
                // Nets the new pads will need are declared by the save path; just rebuild.
                s.restructure(tree).map_err(|e| EngineError(e.0))?;
                self.scene = None;
                self.route = None;
                self.drc_cache = None;
                self.arrange_new(&added)?;
            }
        }
        // Sourcing fields (LCSC, mpn, ...) onto footprints already on the board.
        let b = self.board()?;
        let mut updates: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for c in &nl.comps {
            let Some(f) = b.footprints.iter().find(|f| f.reference == c.reference) else { continue };
            let ch: Vec<(String, String)> = c.props.iter().filter(|(k, v)| wanted_prop(k) && f.prop(k) != Some(v.as_str())).cloned().collect();
            if !ch.is_empty() {
                updates.insert(f.uuid.clone(), ch);
            }
        }
        let fields_updated = updates.len();
        if !updates.is_empty() {
            let s = self.s_mut()?;
            let mut tree = s.current_tree();
            if let Some(list) = tree.as_list_mut() {
                for n in list.iter_mut().filter(|x| x.is("footprint")) {
                    if let Some(ch) = n.child_str("uuid").and_then(|u| updates.get(u)).cloned() {
                        set_props(n, &ch);
                    }
                }
            }
            s.restructure(tree).map_err(|e| EngineError(e.0))?;
            self.scene = None;
            self.route = None;
            self.drc_cache = None;
        }
        // Pad nets.
        let b = self.board()?;
        let mut ops = Vec::new();
        let mut pins_without_pad: Vec<String> = Vec::new();
        for ((r, p), net) in &nl.pins {
            match b.find_pad(&format!("{r}.{p}")) {
                Some((fi, pi)) => {
                    if b.net_name(b.footprints[fi].pads[pi].net) != net {
                        ops.push(Op::SetPadNet { reference: r.clone(), pad: p.clone(), net: net.clone() });
                    }
                }
                None if on_board.contains(r) || added.contains(r) => pins_without_pad.push(format!("{r}.{p}")),
                None => {}
            }
        }
        // Pads the netlist never mentions, and footprints that differ from the netlist's.
        let netlisted: BTreeMap<&str, &NetComp> = nl.comps.iter().map(|c| (c.reference.as_str(), c)).collect();
        let mut unused_pads: Vec<String> = Vec::new();
        let mut fp_mismatch: Vec<String> = Vec::new();
        for f in &b.footprints {
            let Some(c) = netlisted.get(f.reference.as_str()) else { continue };
            if !c.footprint.is_empty() && c.footprint != f.lib_id && !f.lib_id.ends_with(&format!(":{}", c.footprint.rsplit(':').next().unwrap_or(""))) {
                fp_mismatch.push(format!("{} (netlist {}, board {})", f.reference, c.footprint, f.lib_id));
            }
            let mut seen: BTreeSet<&str> = BTreeSet::new();
            for p in &f.pads {
                if p.number.is_empty() || p.kind == PadKind::NpThruHole || !seen.insert(p.number.as_str()) {
                    continue;
                }
                if !nl.pins.contains_key(&(f.reference.clone(), p.number.clone())) {
                    unused_pads.push(format!("{}.{}", f.reference, p.number));
                }
            }
        }
        let n = ops.len();
        self.apply(ops)?;
        let comps: BTreeSet<&str> = nl.comps.iter().map(|c| c.reference.as_str()).collect();
        let b = self.board()?;
        let extra: Vec<&str> = b.footprints.iter().map(|f| f.reference.as_str()).filter(|r| !comps.contains(r) && !r.starts_with('#') && !r.is_empty()).collect();
        let _ = writeln_s(&mut o, format!("netlist: {} components, {} pin assignments; {} pad nets changed", nl.comps.len(), nl.pins.len(), n));
        let list = |v: &[String]| {
            let mut s = v.iter().take(30).cloned().collect::<Vec<_>>().join(" ");
            if v.len() > 30 {
                s.push_str(&format!(" ... (+{})", v.len() - 30));
            }
            s
        };
        if !added.is_empty() {
            let _ = writeln_s(&mut o, format!("  added {} footprint(s) beside the board, ready to place: {}", added.len(), list(&added)));
        }
        if fields_updated > 0 {
            let _ = writeln_s(&mut o, format!("  sourcing fields (LCSC, mpn, manufacturer...) updated on {fields_updated} footprint(s)"));
        }
        if !not_found.is_empty() {
            let n: usize = nl.comps.len() - on_board.len().min(nl.comps.len()) - added.len();
            let _ = writeln_s(&mut o, format!("  NOT ADDED ({n} components):"));
            for x in not_found.iter().take(20) {
                let _ = writeln_s(&mut o, format!("    {x}"));
            }
            o.push_str("    (pass --lib DIR for project footprint folders or .pretty libraries)\n");
        }
        if !pins_without_pad.is_empty() {
            let _ = writeln_s(&mut o, format!("  PIN/PAD MISMATCH: netlist pins with no pad on the footprint ({}): {}", pins_without_pad.len(), list(&pins_without_pad)));
        }
        if !unused_pads.is_empty() {
            let _ = writeln_s(&mut o, format!("  pads the netlist does not use ({}; fine for mounting tabs, check the rest): {}", unused_pads.len(), list(&unused_pads)));
        }
        if !fp_mismatch.is_empty() {
            let _ = writeln_s(&mut o, format!("  footprint differs from the netlist ({}): {}", fp_mismatch.len(), fp_mismatch.join("; ")));
        }
        if !extra.is_empty() {
            let e: Vec<String> = extra.iter().map(|s| s.to_string()).collect();
            let _ = writeln_s(&mut o, format!("  on the board but not in the netlist ({}): {}", e.len(), list(&e)));
        }
        o.push_str(&format!("  unrouted now: {}", unrouted_count(self.board()?)));
        Ok(o)
    }

    /// Lay newly added footprints out in rows to the right of the board, by courtyard size.
    fn arrange_new(&mut self, refs: &[String]) -> R<()> {
        let b = self.board()?;
        let new: BTreeSet<&str> = refs.iter().map(String::as_str).collect();
        let others = b.footprints.iter().filter(|f| !new.contains(f.reference.as_str()));
        let mut area = b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).fold(Rect::EMPTY, |r, g| r.union(&ticad_model::geom::graphic_bbox(g)));
        if area.is_empty() {
            area = others.fold(Rect::EMPTY, |r, f| r.union(&crate::courtyard(f)));
        }
        let (x0, y0, row_w) = if area.is_empty() { (0, 0, 80_000_000) } else { (area.max.x + 5_000_000, area.min.y, area.width().max(area.height()).max(60_000_000)) };
        let mut items: Vec<(&Footprint, Rect)> = b.footprints.iter().filter(|f| new.contains(f.reference.as_str())).map(|f| (f, crate::courtyard(f))).collect();
        items.sort_by_key(|(f, r)| (std::cmp::Reverse(r.height()), f.reference.clone()));
        let gap = 1_000_000;
        let (mut x, mut y, mut row_h) = (x0, y0, 0);
        let mut ops = Vec::new();
        for (f, r) in items {
            let (w, h) = (r.width().max(1_000_000), r.height().max(1_000_000));
            if x > x0 && x + w > x0 + row_w {
                x = x0;
                y += row_h + gap;
                row_h = 0;
            }
            // Courtyard's top-left corner at (x, y).
            let off = Point::new(f.pos.x - r.min.x, f.pos.y - r.min.y);
            let p = if r.is_empty() { Point::new(x, y) } else { Point::new(x + off.x, y + off.y) };
            ops.push(Op::PlaceFootprint { reference: f.reference.clone(), pos: p, angle: f.angle });
            x += w + gap;
            row_h = row_h.max(h);
        }
        self.apply(ops)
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
            let Some(f) = b.footprints.iter().find(|f| &f.reference == reference) else {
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
        let s = self.s_mut()?;
        let mut tree = s.current_tree();
        let list = tree.as_list_mut().ok_or_else(|| EngineError("bad board tree".into()))?;
        let before = list.len();
        list.retain(|x| !(x.head().is_some_and(|h| h.starts_with("gr_")) && x.child("layer").and_then(|l| l.arg(0)).and_then(|a| a.as_str()) == Some("Edge.Cuts")));
        let removed = before - list.len();
        let stroke = || l(vec![at("stroke"), l(vec![at("width"), at("0.05")]), l(vec![at("type"), at("default")])]);
        let edge = || l(vec![at("layer"), st("Edge.Cuts")]);
        let line = |a: (f64, f64), b: (f64, f64)| l(vec![at("gr_line"), xy("start", a.0, a.1), xy("end", b.0, b.1), stroke(), edge(), uuid_node()]);
        let mut new = Vec::new();
        let desc;
        match &shape {
            Outline::Rect { x0, y0, x1, y1, r } => {
                let (x0, x1, y0, y1) = (x0.min(*x1), x0.max(*x1), y0.min(*y1), y0.max(*y1));
                let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
                if r <= 0.0 {
                    new.push(l(vec![at("gr_rect"), xy("start", x0, y0), xy("end", x1, y1), stroke(), l(vec![at("fill"), at("no")]), edge(), uuid_node()]));
                } else {
                    let k = r * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
                    new.push(line((x0 + r, y0), (x1 - r, y0)));
                    new.push(line((x1, y0 + r), (x1, y1 - r)));
                    new.push(line((x1 - r, y1), (x0 + r, y1)));
                    new.push(line((x0, y1 - r), (x0, y0 + r)));
                    let arc = |s: (f64, f64), m: (f64, f64), e: (f64, f64)| l(vec![at("gr_arc"), xy("start", s.0, s.1), xy("mid", m.0, m.1), xy("end", e.0, e.1), stroke(), edge(), uuid_node()]);
                    new.push(arc((x1 - r, y0), (x1 - k, y0 + k), (x1, y0 + r)));
                    new.push(arc((x1, y1 - r), (x1 - k, y1 - k), (x1 - r, y1)));
                    new.push(arc((x0 + r, y1), (x0 + k, y1 - k), (x0, y1 - r)));
                    new.push(arc((x0, y0 + r), (x0 + k, y0 + k), (x0 + r, y0)));
                }
                desc = format!("{}x{} mm rectangle at {},{}{}", fmt_num(x1 - x0), fmt_num(y1 - y0), fmt_num(x0), fmt_num(y0), if r > 0.0 { format!(", corner radius {}", fmt_num(r)) } else { String::new() });
            }
            Outline::Poly(pts) => {
                if pts.len() < 3 {
                    return Err(EngineError("an outline polygon needs at least 3 points".into()));
                }
                for i in 0..pts.len() {
                    new.push(line(pts[i], pts[(i + 1) % pts.len()]));
                }
                desc = format!("{}-sided polygon", pts.len());
            }
        }
        let pos = list.iter().rposition(|x| x.head().is_some_and(|h| h.starts_with("gr_")) || x.is("footprint")).map(|i| i + 1).unwrap_or(list.len());
        for (k, n) in new.into_iter().enumerate() {
            list.insert(pos + k, n);
        }
        s.restructure(tree).map_err(|e| EngineError(e.0))?;
        self.scene = None;
        self.route = None;
        self.drc_cache = None;
        let b = self.board()?;
        let outside: Vec<&str> = match ticad_route::board_outline(b) {
            Some(o) => b.footprints.iter().filter(|f| !ticad_geom::prim::pt_in_poly(ticad_geom::P::from(f.pos), &o)).map(|f| f.reference.as_str()).collect(),
            None => Vec::new(),
        };
        let mut o = format!("outline set: {desc} ({removed} old Edge.Cuts item(s) removed; this cannot be undone: undo history and checkpoints are cleared, so save a copy first if you may want the old outline). Refill zones (fill) if any follow the outline.");
        if !outside.is_empty() {
            o.push_str(&format!("\n  footprints now outside the outline ({}): {}", outside.len(), outside.iter().take(30).copied().collect::<Vec<_>>().join(" ")));
        }
        Ok(o)
    }
}

/// A board outline.
pub enum Outline {
    Rect { x0: f64, y0: f64, x1: f64, y1: f64, r: f64 },
    Poly(Vec<(f64, f64)>),
}

fn writeln_s(o: &mut String, s: String) -> std::fmt::Result {
    o.push_str(&s);
    o.push('\n');
    Ok(())
}
