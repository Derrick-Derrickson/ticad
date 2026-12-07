use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::{commands, Registry};
use ticad_engine::command::Params;
use ticad_engine::structure::{NetclassSettings, ZoneSettings};
use ticad_engine::{Engine, Outline};

fn registry() -> Registry {
    commands::registry()
}

/// A temporary directory, removed on drop (also when an assertion fails).
struct Dir(PathBuf);

impl std::ops::Deref for Dir {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A scratch copy of a corpus board (with its project file) and an engine that has it open.
fn open(tag: &str) -> (Engine, Dir) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/ecc83");
    let dir = std::env::temp_dir().join(format!("ticad-zc-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = Dir(dir);
    for f in ["ecc83-pp.kicad_pcb", "ecc83-pp.kicad_pro"] {
        std::fs::copy(src.join(f), dir.join(f)).unwrap();
    }
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&dir.join("ecc83-pp.kicad_pcb")).unwrap();
    (e, dir)
}

/// Reply text with elapsed-time words ("21ms", "1.2s") blanked.
fn norm(s: &str) -> String {
    // A `{:.0?}` duration: 12ms, 340µs, 7ns or 1.5s.
    let timing = |w: &str| ["ms", "µs", "ns", "s"].iter().find_map(|u| w.strip_suffix(u)).is_some_and(|n| !n.is_empty() && n.parse::<f64>().is_ok());
    s.split_inclusive([' ', '\n']).map(|w| if timing(w.trim_end().trim_end_matches(['.', ',', ':'])) { "<t> " } else { w }).collect()
}

/// `s` with every uuid (8-4-4-4-12 hex) replaced by `<uuid>`.
fn no_uuids(s: &str) -> String {
    let b = s.as_bytes();
    let is_uuid = |w: &[u8]| w.len() == 36 && w.iter().enumerate().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { *c == b'-' } else { c.is_ascii_hexdigit() });
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if i + 36 <= b.len() && s.is_char_boundary(i) && s.is_char_boundary(i + 36) && is_uuid(&b[i..i + 36]) {
            out.push_str("<uuid>");
            i += 36;
        } else {
            let c = s[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// The whole board as saved (zones with their fills included), uuids normalised.
fn board_text(e: &mut Engine, dir: &Path, tag: &str) -> String {
    let p = dir.join(format!("snap-{tag}.kicad_pcb"));
    e.save(Some(&p)).unwrap();
    no_uuids(&std::fs::read_to_string(p).unwrap())
}

/// Relative file names and contents under `dir` (Gerber creation dates blanked).
fn tree(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for f in std::fs::read_dir(&d).unwrap().flatten() {
            let p = f.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).lines().filter(|l| !l.contains("CreationDate") && !l.contains("GenerationSoftware")).collect::<Vec<_>>().join("\n");
            out.push((p.strip_prefix(dir).unwrap().display().to_string(), text));
        }
    }
    out.sort();
    out
}

fn same_board(c: &mut Engine, dc: &Path, m: &mut Engine, dm: &Path, tag: &str) {
    let (a, b) = (board_text(c, dc, tag), board_text(m, dm, tag));
    assert!(a == b, "boards differ after {tag}");
}

#[test]
fn commands_zone_check_match_engine_methods() {
    let (mut c, dc) = open("cmd");
    let (mut m, dm) = open("direct");
    let layers = vec!["F.Cu".to_string()];
    let shape = || Some(Outline::Rect { x0: 100.0, y0: 100.0, x1: 110.0, y1: 110.0, r: 0.0 });
    let net = c.board().unwrap().nets.iter().find(|n| !n.is_empty()).cloned().unwrap();
    same_board(&mut c, &dc, &mut m, &dm, "open");

    let zs = ZoneSettings::parse(&["clearance=0.3", "priority=2"]).unwrap();
    let want = m.add_zone(Some(&net), &layers, shape(), &zs).map_err(|e| e.0);
    let got = c.invoke("zone", Params::new().text("net", &net).text("layers", "F.Cu").text("rect", "100,100,110,110").text("settings", "clearance=0.3 priority=2"));
    assert_eq!(norm(&want.clone().unwrap_or_else(|e| e)), norm(&got.text));
    assert_eq!(want.is_err(), got.is_error);
    same_board(&mut c, &dc, &mut m, &dm, "zone");

    // the same zone by polygon points and by bare shape words
    let poly = Outline::Poly(vec![(120.0, 100.0), (130.0, 100.0), (130.0, 110.0)]);
    let want = m.add_zone(Some(&net), &layers, Some(poly), &ZoneSettings::default()).map_err(|e| e.0);
    let got = c.invoke("zone.add", Params::new().text("net", &net).text("layers", "F.Cu").text("points", "120,100 130,100 130,110"));
    assert_eq!(norm(&want.unwrap_or_else(|e| e)), norm(&got.text));
    same_board(&mut c, &dc, &mut m, &dm, "zone points");

    let ks = ZoneSettings::parse(&["tracks=no"]).unwrap();
    let want = m.add_zone(None, &layers, None, &ks).map_err(|e| e.0);
    let got = c.invoke("zone.keepout", Params::new().text("layers", "F.Cu").text("settings", "tracks=no"));
    assert_eq!(norm(&want.clone().unwrap_or_else(|e| e)), norm(&got.text));
    same_board(&mut c, &dc, &mut m, &dm, "keepout");

    let zs = ZoneSettings::parse(&["clearance=0.4"]).unwrap();
    let want = m.set_zone(&net, &zs).map_err(|e| e.0);
    let got = c.invoke("zoneset", Params::new().text("select", &net).text("settings", "clearance=0.4"));
    assert_eq!(norm(&want.clone().unwrap_or_else(|e| e)), norm(&got.text));
    same_board(&mut c, &dc, &mut m, &dm, "zone.set");

    // the listing names zones by a uuid prefix ("- 3c7646e0 on F.Cu ...")
    let list = |t: &str| t.lines().map(|l| l.split_whitespace().enumerate().map(|(i, w)| if i == 1 { "<id>" } else { w }).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n");
    let got = c.invoke("?z", Params::new());
    assert_eq!(list(&got.text), list(&m.zones_text().unwrap()));
    assert_eq!(norm(&c.invoke("zones_fill", Params::new()).text), norm(&m.fill_zones().unwrap()));
    same_board(&mut c, &dc, &mut m, &dm, "fill");

    let ns = NetclassSettings::parse(&["clearance=0.2", "width=0.3"]).unwrap();
    let want = m.set_netclass("Wide", &ns).map_err(|e| e.0);
    let got = c.invoke("netclass.set", Params::new().text("name", "Wide").text("settings", "clearance=0.2 width=0.3"));
    assert_eq!(norm(&want.clone().unwrap_or_else(|e| e).replace(dm.to_str().unwrap(), "<d>")), norm(&got.text.replace(dc.to_str().unwrap(), "<d>")));
    assert_eq!(want.is_err(), got.is_error);
    // The project file is written by the save.
    c.save(None).unwrap();
    m.save(None).unwrap();
    let pro = |d: &Path| std::fs::read_to_string(d.join("ecc83-pp.kicad_pro")).unwrap();
    assert_eq!(pro(&dc), pro(&dm), "project files differ");
    assert!(pro(&dc).contains("Wide"));
    assert_eq!(c.info().unwrap().replace(dc.to_str().unwrap(), "<d>"), m.info().unwrap().replace(dm.to_str().unwrap(), "<d>"), "rules differ after netclass.set");
    same_board(&mut c, &dc, &mut m, &dm, "netclass");

    // `drc_at` appends the parity notice to the header line while `drc_reply` puts it in `Reply.warning`.
    let strip = |s: String| norm(&s.replace(" | info: schematic_parity: no netlist imported", ""));
    let want = strip(m.drc(None, 30).unwrap());
    let got = c.invoke("check.drc", Params::new());
    assert!(got.warning.as_deref().unwrap_or("").contains("info: schematic_parity: no netlist imported"));
    assert_eq!(strip(got.text), want);
    let region = ticad_model::Rect::from_points(ticad_model::Point::mm(90.0, 90.0), ticad_model::Point::mm(120.0, 120.0));
    let want = strip(m.drc(Some(region), 5).unwrap());
    let got = c.invoke("drc", Params::new().text("region", "90,90,120,120").text("limit", "5"));
    assert!(got.warning.as_deref().unwrap_or("").contains("info: schematic_parity: no netlist imported"));
    assert_eq!(strip(got.text), want);

    let want = m.fab_export(&dm.join("fab")).unwrap().replace(dm.to_str().unwrap(), "<d>");
    let got = c.invoke("fab_export", Params::new().text("path", dc.join("fab").to_str().unwrap()));
    assert!(!got.is_error, "{}", got.text);
    assert_eq!(norm(&got.text.replace(dc.to_str().unwrap(), "<d>")), norm(&want));
    let (tc, tm) = (tree(&dc.join("fab")), tree(&dm.join("fab")));
    assert!(!tc.is_empty());
    assert!(tc == tm, "exported files differ: {:?} vs {:?}", tc.iter().map(|t| &t.0).collect::<Vec<_>>(), tm.iter().map(|t| &t.0).collect::<Vec<_>>());
}

#[test]
fn commands_zone_check_drc_region_is_strict() {
    let (mut c, _dc) = open("strict");
    for bad in ["1,x,2,3,4", "1,2,3", "1,2,3,x", "1,2,3,4,5"] {
        let r = c.invoke("check.drc", Params::new().text("region", bad));
        assert!(r.is_error && r.text.contains("region"), "{bad}: {}", r.text);
    }
}

#[test]
fn commands_zone_check_specs_complete() {
    let r = registry();
    let problems = ticad_edit::lint::lint(&r);
    assert!(problems.is_empty(), "{problems:#?}");
    let ids = ["zone.add", "zone.keepout", "zone.set", "zone.list", "zone.fill_all", "netclass.set", "check.drc", "fab.export"];
    for id in ids {
        assert_eq!(r.get(id).unwrap_or_else(|| panic!("{id} missing")).id, id);
    }
    for a in ["zone", "keepout", "zoneset", "?z", "drc", "zones_fill", "fab_export", "netclass"] {
        assert!(r.get(a).is_some(), "alias {a}");
    }
    // MCP argument names of zone_add are kept
    let names: Vec<_> = r.get("zone.add").unwrap().params.iter().map(|p| p.name.as_str()).collect();
    for n in ["net", "layers", "rect", "points", "settings"] {
        assert!(names.contains(&n), "{n}");
    }
    assert!(!r.get("zone.add").unwrap().params.iter().find(|p| p.name == "net").unwrap().is_required());
    // zone settings stay bare k=v words in tl (tested end to end in ticad-dsl)
    for id in ["zone.add", "zone.keepout", "zone.set", "netclass.set"] {
        let p = r.get(id).unwrap().params.iter().find(|p| p.name == "settings").unwrap();
        assert!(p.ty == ticad_edit::ParamType::Text && p.rest, "{id}");
    }
    // long operations are marked for the job system, the rest are not
    for id in ids {
        assert_eq!(r.get(id).unwrap().long, matches!(id, "check.drc" | "fab.export"), "{id}");
    }
}
