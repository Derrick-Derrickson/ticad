//! Board and rule templates (REQ_BRD_082, REQ_RUL_022, ARCH_IO_002, ARCH_RULE_003).

use std::path::{Path, PathBuf};
use ticad_project::{Project, apply_rule_template, fresh_uuids, new_from_template, save_template, strip_for_template, uuids_in};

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
const GROUP: &str = "(group \"\" (uuid \"aaaa0004-0000-4000-8000-000000000004\") (members \"aaaa0001-0000-4000-8000-000000000001\" \"aaaa0002-0000-4000-8000-000000000002\"))";

/// A template project: board with outline, layers, title block, a mounting hole, a group of the
/// outline and the hole, a segment on a net, plus `.kicad_pro` and `.kicad_dru` next to it.
fn make_template(dir: &Path) {
    let board = format!(
        "(kicad_pcb\n\t(version 20260206)\n\t(generator \"ticad\")\n\t{LAYERS}\n\t{TITLE}\n\t{OUTLINE}\n\t{HOLE}\n\t{GROUP}\n\t(net 0 \"\")\n\t(net 1 \"GND\")\n\t(segment (start 1 1) (end 2 2) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"aaaa0003-0000-4000-8000-000000000003\"))\n)\n"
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

/// Every UUID token that is referenced (not defined by a `(uuid ..)` form) in a board text.
fn references_outside_uuid_forms(text: &str) -> Vec<String> {
    let tree = ticad_sexpr::parse(text).unwrap();
    let defined = uuids_in(text);
    let mut out = Vec::new();
    fn walk(n: &ticad_sexpr::Sexpr, defined: &[String], out: &mut Vec<String>) {
        if let Some(items) = n.as_list() {
            if n.is("members") {
                for c in n.args() {
                    if let Some(s) = c.as_str() {
                        out.push(s.to_owned());
                    }
                }
            }
            for c in items {
                walk(c, defined, out);
            }
        }
    }
    walk(&tree, &defined, &mut out);
    out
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

// req: REQ_BRD_082
#[test]
fn group_members_follow_the_fresh_uuids() {
    let s = Scratch::new("group");
    let tpl = s.path().join("tpl");
    std::fs::create_dir_all(&tpl).unwrap();
    make_template(&tpl);
    let dest = s.path().join("g.kicad_pcb");
    new_from_template(&tpl, &dest).unwrap();

    let out = read(&dest);
    // The group names the outline and the hole by their new UUIDs, not the template's.
    assert!(!out.contains("aaaa0001-0000-4000-8000-000000000001"));
    assert!(!out.contains("aaaa0002-0000-4000-8000-000000000002"));
    assert!(!out.contains("aaaa0004-0000-4000-8000-000000000004"));
    // Every member reference resolves to a UUID the new board defines.
    let defined = uuids_in(&out);
    let refs = references_outside_uuid_forms(&out);
    assert_eq!(refs.len(), 2);
    assert!(refs.iter().all(|r| defined.contains(r)), "dangling group member in {out}");
}

#[test]
fn fresh_uuids_leaves_quoted_text_alone() {
    let text = "(kicad_pcb\n\t(gr_text \"(uuid aaaa0005-0000-4000-8000-000000000005) note\" (at 1 1) (uuid \"aaaa0006-0000-4000-8000-000000000006\"))\n\t(uuidfoo 1)\n)\n";
    let out = fresh_uuids(text).unwrap();
    assert!(out.contains("\"(uuid aaaa0005-0000-4000-8000-000000000005) note\""));
    assert!(out.contains("(uuidfoo 1)"));
    assert!(!out.contains("aaaa0006-0000-4000-8000-000000000006"));
    assert_eq!(uuids_in(&out).len(), 1);
}

// req: REQ_RUL_022
#[test]
fn req_rul_022_apply_rule_template_writes_the_board_rules() {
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
fn strip_keeps_keepouts_and_board_only_footprints() {
    let board = "(kicad_pcb\n\t(footprint \"Fiducial:Fiducial_1mm\" (layer \"F.Cu\") (attr smd board_only exclude_from_bom) (uuid \"bbbb0001-0000-4000-8000-000000000001\"))\n\t(footprint \"R_0603\" (layer \"F.Cu\") (attr smd) (uuid \"bbbb0002-0000-4000-8000-000000000002\"))\n\t(zone (net 1) (net_name \"GND\") (layer \"F.Cu\") (uuid \"bbbb0003-0000-4000-8000-000000000003\") (keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour not_allowed) (footprints allowed)))\n\t(zone (net 1) (net_name \"GND\") (layer \"F.Cu\") (uuid \"bbbb0004-0000-4000-8000-000000000004\"))\n\t(group \"\" (uuid \"bbbb0005-0000-4000-8000-000000000005\") (members \"bbbb0001-0000-4000-8000-000000000001\" \"bbbb0002-0000-4000-8000-000000000002\" \"bbbb0003-0000-4000-8000-000000000003\" \"bbbb0004-0000-4000-8000-000000000004\"))\n\t(group \"\" (uuid \"bbbb0006-0000-4000-8000-000000000006\") (members \"bbbb0004-0000-4000-8000-000000000004\"))\n)\n";
    let out = strip_for_template(board).unwrap();
    assert!(out.contains("Fiducial_1mm"));
    assert!(!out.contains("R_0603"));
    assert!(out.contains("(keepout"));
    assert!(!out.contains("(net_name"));
    assert!(out.contains("bbbb0001-0000-4000-8000-000000000001"));
    assert!(!out.contains("bbbb0002-0000-4000-8000-000000000002"));
    assert!(!out.contains("bbbb0004-0000-4000-8000-000000000004"));
    // The first group keeps the members that remain; the second has none left and goes.
    assert!(out.contains("bbbb0005-0000-4000-8000-000000000005"));
    assert!(!out.contains("bbbb0006-0000-4000-8000-000000000006"));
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

#[test]
fn new_from_template_never_overwrites_project_files_and_writes_nothing() {
    let s = Scratch::new("overwrite");
    let tpl = s.path().join("tpl");
    std::fs::create_dir_all(&tpl).unwrap();
    make_template(&tpl);
    let dir = s.path().join("proj");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("new.kicad_pro"), "{\"mine\": true}").unwrap();
    let dest = dir.join("new.kicad_pcb");
    assert!(new_from_template(&tpl, &dest).is_err());
    // The user's project file is intact and no board was written beside it.
    assert_eq!(read(&dir.join("new.kicad_pro")), "{\"mine\": true}");
    assert!(!dest.exists());
    assert!(!dir.join("new.kicad_dru").exists());
}

#[test]
fn new_from_template_picks_the_board_named_after_the_folder() {
    let s = Scratch::new("multi");
    let tpl = s.path().join("tpl");
    std::fs::create_dir_all(&tpl).unwrap();
    make_template(&tpl);
    std::fs::rename(tpl.join("tpl.kicad_pcb"), tpl.join("a.kicad_pcb")).unwrap();
    std::fs::write(tpl.join("b.kicad_pcb"), "(kicad_pcb\n\t(uuid \"cccc0001-0000-4000-8000-000000000001\")\n)\n").unwrap();
    let dest = s.path().join("n").join("n.kicad_pcb");
    // Two boards and neither named after the folder: refused, nothing written.
    assert!(new_from_template(&tpl, &dest).is_err());
    assert!(!dest.parent().unwrap().exists());
    // With a board named after the folder, that one is the template.
    std::fs::rename(tpl.join("a.kicad_pcb"), tpl.join("tpl.kicad_pcb")).unwrap();
    new_from_template(&tpl, &dest).unwrap();
    assert!(read(&dest).contains("Template title"));
    assert!(!read(&dest).contains("cccc0001"));
}
