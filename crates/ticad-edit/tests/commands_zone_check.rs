use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::{commands, Registry};
use ticad_engine::command::Params;
use ticad_engine::structure::{NetclassSettings, ZoneSettings};
use ticad_engine::{Engine, Outline};

fn registry() -> Registry {
    let mut r = Registry::new();
    commands::register_all(&mut r).unwrap();
    r
}

/// A scratch copy of a corpus board (with its project file) and an engine that has it open.
fn open(tag: &str) -> (Engine, PathBuf) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/ecc83");
    let dir = std::env::temp_dir().join(format!("ticad-zc-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["ecc83-pp.kicad_pcb", "ecc83-pp.kicad_pro"] {
        std::fs::copy(src.join(f), dir.join(f)).unwrap();
    }
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&dir.join("ecc83-pp.kicad_pcb")).unwrap();
    (e, dir)
}

/// The zone listing without the random uuid column.
fn zones(e: &Engine) -> String {
    e.zones_text().unwrap().lines().map(|l| l.split_whitespace().enumerate().filter(|(i, _)| *i != 1).map(|(_, w)| w).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n")
}

/// Reply text with elapsed-time words ("21ms", "1.2s") blanked.
fn norm(s: &str) -> String {
    let timing = |w: &str| w.len() > 1 && (w.ends_with("ms") || w.ends_with('s')) && w.trim_end_matches("ms").trim_end_matches('s').parse::<f64>().is_ok();
    s.split_inclusive([' ', '\n']).map(|w| if timing(w.trim_end().trim_end_matches(['.', ',', ':'])) { "<t> " } else { w }).collect()
}

fn same_board(a: &Engine, b: &Engine) -> bool {
    zones(a) == zones(b)
}

#[test]
fn commands_zone_check_match_engine_methods() {
    let (mut c, dc) = open("cmd");
    let (mut m, dm) = open("direct");
    let layers = vec!["F.Cu".to_string()];
    let shape = || Some(Outline::Rect { x0: 100.0, y0: 100.0, x1: 110.0, y1: 110.0, r: 0.0 });
    let net = c.board().unwrap().nets.iter().find(|n| !n.is_empty()).cloned().unwrap();

    let zs = ZoneSettings::parse(&["clearance=0.3", "priority=2"]).unwrap();
    let want = m.add_zone(Some(&net), &layers, shape(), &zs).map_err(|e| e.0);
    let got = c.invoke("zone", Params::new().text("net", &net).text("layers", "F.Cu").text("shape", "100,100 110,110").text("settings", "clearance=0.3 priority=2"));
    assert_eq!(norm(&want.clone().unwrap_or_else(|e| e)), norm(&got.text));
    assert_eq!(want.is_err(), got.is_error);
    assert!(same_board(&c, &m));

    let ks = ZoneSettings::parse(&["tracks=no"]).unwrap();
    let want = m.add_zone(None, &layers, None, &ks).map_err(|e| e.0);
    let got = c.invoke("zone.keepout", Params::new().text("layers", "F.Cu").text("settings", "tracks=no"));
    assert_eq!(norm(&want.clone().unwrap_or_else(|e| e)), norm(&got.text));
    assert!(same_board(&c, &m));

    let zs = ZoneSettings::parse(&["clearance=0.4"]).unwrap();
    let want = m.set_zone(&net, &zs).map_err(|e| e.0);
    let got = c.invoke("zoneset", Params::new().text("select", &net).text("settings", "clearance=0.4"));
    assert_eq!(norm(&want.clone().unwrap_or_else(|e| e)), norm(&got.text));
    assert!(same_board(&c, &m));

    assert_eq!(c.invoke("?z", Params::new()).text.lines().count(), m.zones_text().unwrap().lines().count());
    assert_eq!(norm(&c.invoke("zones_fill", Params::new()).text), norm(&m.fill_zones().unwrap()));

    let ns = NetclassSettings::parse(&["clearance=0.2", "width=0.3"]).unwrap();
    let want = m.set_netclass("Wide", &ns).map_err(|e| e.0);
    let got = c.invoke("netclass.set", Params::new().text("name", "Wide").text("settings", "clearance=0.2 width=0.3"));
    assert_eq!(norm(&want.clone().unwrap_or_else(|e| e).replace(dm.to_str().unwrap(), "<d>")), norm(&got.text.replace(dc.to_str().unwrap(), "<d>")));
    assert_eq!(want.is_err(), got.is_error);

    let strip = |s: String| norm(&s);
    let want = strip(m.drc(None, 30).unwrap());
    assert_eq!(strip(c.invoke("check.drc", Params::new()).text), want);
    let region = ticad_model::Rect::from_points(ticad_model::Point::mm(90.0, 90.0), ticad_model::Point::mm(120.0, 120.0));
    let want = strip(m.drc(Some(region), 5).unwrap());
    assert_eq!(strip(c.invoke("drc", Params::new().text("region", "90,90,120,120").text("limit", "5")).text), want);

    let want = m.fab_export(&dm.join("fab")).unwrap().replace(dm.to_str().unwrap(), "<d>");
    let got = c.invoke("fab_export", Params::new().text("path", dc.join("fab").to_str().unwrap()));
    assert!(!got.is_error, "{}", got.text);
    assert_eq!(norm(&got.text.replace(dc.to_str().unwrap(), "<d>")), norm(&want));
    let _ = (std::fs::remove_dir_all(dc), std::fs::remove_dir_all(dm));
}

#[test]
fn commands_zone_check_specs_complete() {
    let r = registry();
    let ids = ["zone.add", "zone.keepout", "zone.set", "zone.list", "zone.fill_all", "netclass.set", "check.drc", "fab.export"];
    for id in ids {
        let s = r.get(id).unwrap_or_else(|| panic!("{id} missing"));
        assert_eq!(s.id, id);
        assert!(!s.title.is_empty() && !s.description.is_empty() && s.example.is_some(), "{id}");
    }
    for a in ["zone", "keepout", "zoneset", "?z", "drc", "zones_fill", "fab_export"] {
        assert!(r.get(a).is_some(), "alias {a}");
    }
    // zone settings stay k=v text in tl
    for id in ["zone.add", "zone.keepout", "zone.set"] {
        let p = r.get(id).unwrap().params.iter().find(|p| p.name == "settings").unwrap();
        assert_eq!(p.ty, ticad_edit::ParamType::Text);
    }
    // long operations are marked for the job system, the rest are not
    for id in ids {
        assert_eq!(r.get(id).unwrap().long, matches!(id, "check.drc" | "fab.export"), "{id}");
    }
}
