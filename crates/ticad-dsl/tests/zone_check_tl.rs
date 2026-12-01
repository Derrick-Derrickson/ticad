//! tl lines for the zone, net class and check commands, run through the registry parser
//! (`generated::exec`) and compared with the direct engine calls: bare `k=v` settings and bare
//! rectangle words keep working.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_dsl::generated::{exec, parse_line};
use ticad_engine::structure::{NetclassSettings, ZoneSettings};
use ticad_engine::{Engine, Outline};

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

fn open(tag: &str) -> (Engine, Dir) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/ecc83");
    let dir = std::env::temp_dir().join(format!("ticad-zctl-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = Dir(dir);
    for f in ["ecc83-pp.kicad_pcb", "ecc83-pp.kicad_pro"] {
        std::fs::copy(src.join(f), dir.join(f)).unwrap();
    }
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(ticad_edit::commands::registry()));
    e.open(&dir.join("ecc83-pp.kicad_pcb")).unwrap();
    (e, dir)
}

fn board(e: &mut Engine, dir: &Path) -> String {
    let p = dir.join("snap.kicad_pcb");
    e.save(Some(&p)).unwrap();
    // drop uuids: tokens of 36 characters with four dashes
    std::fs::read_to_string(p).unwrap().split_inclusive(['"', ' ', '\n', ')']).map(|w| if w.trim_end_matches(['"', ' ', '\n', ')']).len() == 36 && w.matches('-').count() == 4 { "<uuid>" } else { w }).collect()
}

fn tl(e: &mut Engine, line: &str) -> String {
    let r = exec(e, line).unwrap_or_else(|| panic!("not a registry command: {line}"));
    assert!(!r.is_error, "{line}: {}", r.text);
    r.text
}

#[test]
fn tl_zone_and_netclass_lines_equal_direct_calls() {
    let (mut t, dt) = open("tl");
    let (mut m, dm) = open("direct");
    let net = t.board().unwrap().nets.iter().find(|n| !n.is_empty()).cloned().unwrap();
    let layers = vec!["F.Cu".to_string()];
    let rect = || Some(Outline::Rect { x0: 100.0, y0: 100.0, x1: 110.0, y1: 110.0, r: 0.0 });

    // bare k=v and a bare rectangle, long name and short form, settings before or after the shape
    let zs = ZoneSettings::parse(&["clearance=0.3", "priority=2"]).unwrap();
    let want = m.add_zone(Some(&net), &layers, rect(), &zs).unwrap();
    let got = tl(&mut t, &format!("zone.add {net} F.Cu 100,100 110,110 clearance=0.3 priority=2"));
    assert_eq!(got.split_whitespace().count(), want.split_whitespace().count());
    assert_eq!(board(&mut t, &dt), board(&mut m, &dm));

    let want = m.add_zone(Some(&net), &["B.Cu".to_string()], None, &ZoneSettings::parse(&["clearance=0.25"]).unwrap()).unwrap();
    let got = tl(&mut t, &format!("zone {net} B.Cu clearance=0.25"));
    assert_eq!(got.split_whitespace().count(), want.split_whitespace().count());
    assert_eq!(board(&mut t, &dt), board(&mut m, &dm));

    m.add_zone(None, &layers, rect(), &ZoneSettings::parse(&["tracks=no"]).unwrap()).unwrap();
    tl(&mut t, "keepout F.Cu tracks=no 100,100 110,110");
    assert_eq!(board(&mut t, &dt), board(&mut m, &dm));

    m.set_zone(&net, &ZoneSettings::parse(&["clearance=0.35"]).unwrap()).unwrap();
    tl(&mut t, &format!("zone.set {net} clearance=0.35"));
    assert_eq!(board(&mut t, &dt), board(&mut m, &dm));

    m.set_zone(&net, &ZoneSettings::parse(&["clearance=0.25", "min=0.2"]).unwrap()).unwrap();
    tl(&mut t, &format!("zoneset {net} clearance=0.25 min=0.2"));
    assert_eq!(tl(&mut t, "?z").lines().count(), m.zones_text().unwrap().lines().count());

    m.set_netclass("Power", &NetclassSettings::parse(&["width=0.5"]).unwrap()).unwrap();
    tl(&mut t, "netclass Power width=0.5");
    tl(&mut t, "netclass.set Power clearance=0.2");
    m.set_netclass("Power", &NetclassSettings::parse(&["clearance=0.2"]).unwrap()).unwrap();
    // The project file is written by the save.
    t.save(None).unwrap();
    m.save(None).unwrap();
    let pro = |d: &Path| std::fs::read_to_string(d.join("ecc83-pp.kicad_pro")).unwrap();
    assert_eq!(pro(&dt), pro(&dm));
    assert!(pro(&dt).contains("Power"));

    // errors are the engine's, not parser noise
    let r = exec(&mut t, "zone.set GND bogus=1").unwrap();
    assert!(r.is_error && !r.text.contains("unknown parameter"), "{}", r.text);
}

#[test]
fn tl_trailing_words_parse_into_settings() {
    let reg = ticad_edit::commands::registry();
    let (id, p) = parse_line(&reg, "zone GND F.Cu clearance=0.3 100,100 110,110").unwrap().unwrap();
    assert_eq!(id, "zone.add");
    assert_eq!(p.str("settings"), Some("clearance=0.3 100,100 110,110"));
    let (_, p) = parse_line(&reg, "zone GND F.Cu rect=1,2,3,4 clearance=0.3").unwrap().unwrap();
    assert_eq!((p.str("rect"), p.str("settings")), (Some("1,2,3,4"), Some("clearance=0.3")));
    let (_, p) = parse_line(&reg, "netclass Power \"width=0.5 via=0.6/0.3\"").unwrap().unwrap();
    assert_eq!(p.str("settings"), Some("width=0.5 via=0.6/0.3"));
    // a command without a trailing-words parameter still rejects unknown names
    assert!(parse_line(&reg, "board.open nope=1").unwrap_err().contains("unknown parameter"));
}
