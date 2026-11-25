//! Board and rule templates through the engine (REQ_BRD_082, REQ_RUL_022): `board.new
//! template=` and `board.new rules=` open the new board, keep its stackup, and refuse before
//! writing anything when a target exists.
use std::path::{Path, PathBuf};
use ticad_engine::Engine;
use ticad_model::integrity::{Kind, check_integrity};
use ticad_project::{Project, uuids_in};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-engine-templates-{tag}-{}", std::process::id()));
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

const RULES: &str = "(version 1)\n(rule \"wide\"\n  (constraint track_width (min 0.3mm)))\n";

/// A template board: outline, a 4-layer-style stackup, title block, a mounting hole and a group
/// that names the outline and the hole.
const TEMPLATE_BOARD: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "ticad")
	(general (thickness 1.6))
	(paper "A4")
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
		(5 "F.SilkS" user "F.Silkscreen")
		(1 "F.Mask" user)
	)
	(setup
		(pad_to_mask_clearance 0)
		(stackup
			(layer "F.Cu" (type "copper") (thickness 0.035))
			(layer "dielectric 1" (type "core") (thickness 1.51) (material "FR4") (epsilon_r 4.5) (loss_tangent 0.02))
			(layer "B.Cu" (type "copper") (thickness 0.035))
		)
	)
	(title_block (title "Template title") (rev "B"))
	(gr_rect (start 0 0) (end 60 45) (stroke (width 0.05) (type default)) (fill no) (layer "Edge.Cuts") (uuid "aaaa0001-0000-4000-8000-000000000001"))
	(footprint "MountingHole:MountingHole_3.2mm_M3" (layer "F.Cu") (uuid "aaaa0002-0000-4000-8000-000000000002") (at 5 5) (property "Reference" "H1"))
	(group "" (uuid "aaaa0004-0000-4000-8000-000000000004") (members "aaaa0001-0000-4000-8000-000000000001" "aaaa0002-0000-4000-8000-000000000002"))
	(net 0 "")
)
"#;

/// A template folder `dir/<name>/` holding the board, a `.kicad_pro` and a `.kicad_dru`.
fn make_template(dir: &Path, name: &str) -> PathBuf {
    let t = dir.join(name);
    std::fs::create_dir_all(&t).unwrap();
    std::fs::write(t.join(format!("{name}.kicad_pcb")), TEMPLATE_BOARD).unwrap();
    std::fs::write(t.join(format!("{name}.kicad_pro")), "{\n  \"meta\": {\n    \"version\": 1\n  }\n}\n").unwrap();
    std::fs::write(t.join(format!("{name}.kicad_dru")), RULES).unwrap();
    t
}

// req: REQ_BRD_082
#[test]
fn req_brd_082_board_new_template_opens_the_copy_with_stackup_and_group() {
    let s = Scratch::new("brd082");
    let tpl = make_template(s.path(), "tpl");
    let dest = s.path().join("job").join("job.kicad_pcb");
    let mut e = Engine::new();
    let out = e.new_board_from(&dest, Some(&tpl), None, 2, &[], None).unwrap();
    assert!(out.starts_with("created"), "{out}");

    // The copy opens as a board, with the template's stackup and no integrity findings.
    let text = std::fs::read_to_string(&dest).unwrap();
    assert!(text.contains("(stackup"));
    assert!(text.contains("dielectric 1"));
    assert!(text.contains("Template title"));
    assert!(check_integrity(e.board().unwrap()).iter().all(|f| f.kind != Kind::GroupMemberMissing));
    // Fresh UUIDs throughout, and the group follows them.
    let (src, out_uuids) = (uuids_in(TEMPLATE_BOARD), uuids_in(&text));
    assert!(src.iter().all(|u| !out_uuids.contains(u)));
    assert!(!text.contains("aaaa0004-0000-4000-8000-000000000004"));
    // The project files of the template are copied under the new name, and the rules load.
    let dir = dest.parent().unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("job.kicad_dru")).unwrap(), RULES);
    assert!(dir.join("job.kicad_pro").exists());
    assert_eq!(Project::open(&dest).unwrap().rules_text(), Some(RULES));
}

// req: REQ_BRD_082
#[test]
fn board_new_template_refuses_before_writing_when_a_project_file_exists() {
    let s = Scratch::new("refuse");
    let tpl = make_template(s.path(), "tpl");
    let dir = s.path().join("shared");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("job.kicad_pro"), "{\"mine\": true}").unwrap();
    let dest = dir.join("job.kicad_pcb");
    let mut e = Engine::new();
    assert!(e.new_board_from(&dest, Some(&tpl), None, 2, &[], None).is_err());
    assert_eq!(std::fs::read_to_string(dir.join("job.kicad_pro")).unwrap(), "{\"mine\": true}");
    assert!(!dest.exists());
    assert!(!dir.join("job.kicad_dru").exists());
}

// req: REQ_RUL_022
#[test]
fn req_rul_022_board_new_rules_applies_the_rule_file_to_the_default_board() {
    let s = Scratch::new("rul022");
    let rules = s.path().join("wide.kicad_dru");
    std::fs::write(&rules, RULES).unwrap();
    let dest = s.path().join("job").join("job.kicad_pcb");
    let mut e = Engine::new();
    let out = e.new_board_from(&dest, None, Some(&rules), 2, &[], None).unwrap();
    assert!(out.contains("created"), "{out}");
    assert!(out.contains("project rules re-read"), "{out}");
    assert_eq!(std::fs::read_to_string(dest.with_extension("kicad_dru")).unwrap(), RULES);
    assert!(e.board().is_ok());
    assert_eq!(Project::open(&dest).unwrap().rules_text(), Some(RULES));
}

// req: REQ_RUL_022
#[test]
fn board_new_rules_refuses_an_existing_rules_file_without_creating_the_board() {
    let s = Scratch::new("rulexists");
    let rules = s.path().join("wide.kicad_dru");
    std::fs::write(&rules, RULES).unwrap();
    let dest = s.path().join("job").join("job.kicad_pcb");
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    std::fs::write(dest.with_extension("kicad_dru"), "(version 1)\n").unwrap();
    let mut e = Engine::new();
    assert!(e.new_board_from(&dest, None, Some(&rules), 2, &[], None).is_err());
    assert!(!dest.exists());
    assert_eq!(std::fs::read_to_string(dest.with_extension("kicad_dru")).unwrap(), "(version 1)\n");
}

#[test]
fn board_new_rejects_template_and_rules_together() {
    let s = Scratch::new("both");
    let tpl = make_template(s.path(), "tpl");
    let rules = s.path().join("wide.kicad_dru");
    std::fs::write(&rules, RULES).unwrap();
    let dest = s.path().join("job").join("job.kicad_pcb");
    let mut e = Engine::new();
    let err = e.new_board_from(&dest, Some(&tpl), Some(&rules), 2, &[], None).unwrap_err();
    assert!(err.0.contains("not both"), "{}", err.0);
    assert!(!dest.exists());
    assert!(!dest.with_extension("kicad_dru").exists());
}

#[test]
fn board_new_rules_with_a_bad_layer_count_leaves_no_rules_file() {
    let s = Scratch::new("badlayers");
    let rules = s.path().join("wide.kicad_dru");
    std::fs::write(&rules, RULES).unwrap();
    let dest = s.path().join("job.kicad_pcb");
    let mut e = Engine::new();
    assert!(e.new_board_from(&dest, None, Some(&rules), 3, &[], None).is_err());
    assert!(!dest.exists());
    assert!(!dest.with_extension("kicad_dru").exists());
}

#[test]
fn board_save_template_copies_project_settings_beside_the_template() {
    let s = Scratch::new("save");
    let tpl = make_template(s.path(), "tpl");
    let dest = s.path().join("job").join("job.kicad_pcb");
    let mut e = Engine::new();
    e.new_board_from(&dest, Some(&tpl), None, 2, &[], None).unwrap();
    let out = s.path().join("saved");
    e.save_template(&out, "mine").unwrap();
    assert!(out.join("mine.kicad_pcb").exists());
    assert_eq!(std::fs::read_to_string(out.join("mine.kicad_dru")).unwrap(), RULES);
    assert!(out.join("mine.kicad_pro").exists());
    let saved = std::fs::read_to_string(out.join("mine.kicad_pcb")).unwrap();
    assert!(saved.contains("(stackup"));
    assert!(!saved.contains("(net 1"));
}
