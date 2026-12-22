//! Registry and TL tests for `place.test_point` and `place.flag_test_point` (T3.031).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_edit::{commands, tl, Registry};
use ticad_engine::{Engine, Reply};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_cmd_testpoints_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Two copper layers and one SMD pad on net GND (footprint J1, pad 1).
const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND")
  (footprint "Test:Pad" (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000001") (at 10 10)
    (property "Reference" "J1" (at 0 0) (layer "F.Fab"))
    (pad "1" smd rect (at 0 0) (size 2 2) (layers "F.Cu" "F.Mask") (net 1 "GND") (uuid "00000000-0000-0000-0000-000000000002"))))
"#;

fn run(reg: &Registry, e: &mut Engine, line: &str) -> Reply {
    let (id, params) = tl::parse_line(reg, line).unwrap_or_else(|err| panic!("parse {line}: {err}")).unwrap_or_else(|| panic!("empty line"));
    reg.invoke(e, &id, params)
}

fn run_ok(reg: &Registry, e: &mut Engine, line: &str) -> String {
    let r = run(reg, e, line);
    assert!(!r.is_error, "{line}: {}", r.text);
    r.text
}

#[test]
fn test_point_commands_place_flag_and_refuse() {
    let dir = TempDir::new();
    let reg = commands::registry();
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();

    run_ok(&reg, &mut e, "place.test_point GND pad 30,30 B.Cu 1.5mm");
    run_ok(&reg, &mut e, "place.test_point GND via 50,50");
    let via = e.board().unwrap().vias.iter().next().unwrap().uuid.clone();
    assert_eq!(run_ok(&reg, &mut e, &format!("object.get {via} Test_Point")).trim().rsplit(['=', ' ']).next(), Some("fabrication:F.Cu"));
    run_ok(&reg, &mut e, &format!("place.flag_test_point {via} on=false"));
    assert!(e.board().unwrap().vias.iter().next().unwrap().padstack.test_point.is_none());
    run_ok(&reg, &mut e, "place.flag_test_point TP1.1 on=false");
    assert!(e.board().unwrap().footprint("TP1").unwrap().pads[0].test_point().is_none());

    for (line, expect) in [
        ("place.test_point NOPE pad 30,30", "no net"),
        ("place.test_point GND hole 30,30", "kind must be"),
        ("place.test_point GND via 60,60 F.Cu 1mm", "size only for a pad"),
        ("place.test_point GND pad 60,60 In1.Cu", "In1.Cu"),
        ("place.flag_test_point J1", "not a footprint"),
        ("place.flag_test_point J9.1", "no object"),
    ] {
        let r = run(&reg, &mut e, line);
        assert!(r.is_error && r.text.contains(expect), "{line}: {}", r.text);
    }
}
