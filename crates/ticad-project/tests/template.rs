//! Board and rule templates (REQ_BRD_082, REQ_RUL_022, ARCH_IO_002, ARCH_RULE_003).

use std::path::{Path, PathBuf};
use ticad_project::{Project, new_from_template, apply_rule_template, save_template, uuids_in};

/// A scratch directory removed when dropped, so no test leaves files in /tmp.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_template_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const OUTLINE: &str = "(gr_rect (start 0 0) (end 60 45) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"aaaa0001-0000-4000-8000-000000000001\"))";
const TITLE: &str = "(title_block (title \"Template title\") (rev \"B\") (company \"Acme\"))";
const LAYERS: &str = "(layers\n\t\t(0 \"F.Cu\" signal)\n\t\t(31 \"B.Cu\" signal)\n\t\t(25 \"Edge.Cuts\" user)\n\t)";
const HOLE: &str = "(footprint \"MountingHole:MountingHole_3.2mm_M3\" (layer \"F.Cu\") (uuid \"aaaa0002-0000-4000-8000-000000000002\") (at 5 5) (property \"Reference\" \"H1\"))";
const RULES: &str = "(version 1)\n(rule \"wide\"\n  (constraint track_width (min 0.3mm)))\n";

/// A template project: board with outline, layers, title block, a mounting hole, a segment on
/// a net, plus `.kicad_pro` and `.kicad_dru` next to it.
fn make_template(dir: &Path) {
    let board = format!(
        "(kicad_pcb\n\t(version 20260206)\n\t(generator \"ticad\")\n\t{LAYERS}\n\t{TITLE}\n\t{OUTLINE}\n\t{HOLE}\n\t(net 0 \"\")\n\t(net 1 \"GND\")\n\t(segment (start 1 1) (end 2 2) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"aaaa0003-0000-4000-8000-000000000003\"))\n)\n"
    );
    std::fs::write(dir.join("tpl.kicad_pcb"), board).unwrap();
    std::fs::write(dir.join("tpl.kicad_pro"), "{\n  \"meta\": {\n    \"version\": 1\n  }\n}\n").unwrap();
    std::fs::write(dir.join("tpl.kicad_dru"), RULES).unwrap();
}

/// Whitespace-insensitive form: the writer re-indents, the copy does not.
fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").replace(" )", ")")
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

// req: REQ_BRD_082
#[test]
fn req_brd_082_new_board_from_template() {
    let s = Scratch::new("brd082");
    let tpl = s.path().join("tpl");
    std::fs::create_dir_all(&tpl).unwrap();
    make_template(&tpl);
    let dest = s.path().join("new").join("new.kicad_pcb");
    new_from_template(&tpl, &dest).unwrap();

    let out = read(&dest);
    let src = read(&tpl.join("tpl.kicad_pcb"));
    // Outline, layer stack, title block and mounting hole carry over unchanged.
    // The outline item differs only in its UUID, checked below.
    let outline = squash(OUTLINE).replace(" (uuid \"aaaa0001-0000-4000-8000-000000000001\"))", "");
    assert!(squash(&out).contains(&outline));
    assert!(squash(&out).contains(&squash(LAYERS)));
    assert!(squash(&out).contains(&squash(TITLE)));
    assert!(out.contains("MountingHole:MountingHole_3.2mm_M3"));
    // Fresh UUIDs: none in common with the template, and every template UUID is replaced.
    let (a, b) = (uuids_in(&src), uuids_in(&out));
    assert!(!a.is_empty());
    assert_eq!(a.len(), b.len());
    assert!(a.iter().all(|u| !b.contains(u)));
    // Project files take the new name; the rules and settings are copied.
    let dir = dest.parent().unwrap();
    assert_eq!(read(&dir.join("new.kicad_dru")), RULES);
    assert!(dir.join("new.kicad_pro").exists());
    assert!(!dir.join("tpl.kicad_pcb").exists());
    let pr = Project::open(&dest).unwrap();
    assert_eq!(pr.rules_text(), Some(RULES));
}

// req: REQ_RUL_022
#[test]
fn req_rul_022_new_board_from_rule_template() {
    let s = Scratch::new("rul022");
    let rules = s.path().join("wide.kicad_dru");
    std::fs::write(&rules, RULES).unwrap();
    let dest = s.path().join("job").join("job.kicad_pcb");
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    std::fs::write(&dest, format!("(kicad_pcb\n\t{LAYERS}\n)\n")).unwrap();
    apply_rule_template(&rules, &dest).unwrap();

    let pr = Project::open(&dest).unwrap();
    assert_eq!(pr.rules_text(), Some(RULES));
    // An existing rule file of the new board is not replaced silently.
    std::fs::write(s.path().join("job").join("job.kicad_dru"), "(version 1)\n").unwrap();
    assert!(apply_rule_template(&rules, &dest).is_err());
}

#[test]
fn save_template_strips_components_nets_and_routing() {
    let s = Scratch::new("save");
    let tpl = s.path().join("tpl");
    std::fs::create_dir_all(&tpl).unwrap();
    make_template(&tpl);
    let text = read(&tpl.join("tpl.kicad_pcb"));
    let out = s.path().join("out");
    save_template(&text, &out, "mine").unwrap();
    let got = read(&out.join("mine.kicad_pcb"));
    assert!(squash(&got).contains(&squash(TITLE)));
    assert!(squash(&got).contains("(gr_rect (start 0 0) (end 60 45)"));
    assert!(got.contains("MountingHole:MountingHole_3.2mm_M3"));
    assert!(!got.contains("(segment"));
    assert!(!got.contains("(net 1"));
    assert!(!got.contains("\"GND\""));
}

#[test]
fn new_from_template_refuses_existing_board() {
    let s = Scratch::new("exists");
    let tpl = s.path().join("tpl");
    std::fs::create_dir_all(&tpl).unwrap();
    make_template(&tpl);
    let dest = s.path().join("x.kicad_pcb");
    std::fs::write(&dest, "keep").unwrap();
    assert!(new_from_template(&tpl, &dest).is_err());
    assert_eq!(read(&dest), "keep");
}
