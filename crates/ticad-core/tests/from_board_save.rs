//! A session on an in-memory board (a foreign import) has nothing in a project or rule file
//! yet: its first save writes the rules and project settings, so they survive a reopen. A
//! board opened from its files and saved unchanged leaves the project files alone.
use std::path::PathBuf;
use std::sync::Arc;
use ticad_core::*;
use ticad_model::*;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_from_board_save_{}_{tag}", std::process::id()));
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

fn imported_board() -> Board {
    let mut b = Board::new();
    Arc::make_mut(&mut b.nets).push("CLK".into());
    b.custom_rules = "(version 1)\n(rule \"wide\" (condition \"A.NetName == 'CLK'\") (constraint track_width (min 0.4mm)))\n".into();
    let r = Arc::make_mut(&mut b.rules);
    r.clearance = 127_000;
    r.track_width = 254_000;
    r.min_hole_to_hole = 300_000;
    r.min_copper_edge_clearance = 400_000;
    r.min_mask_web = 92_075;
    r.netclasses_mut().push(NetClass {
        name: "FAST".into(),
        clearance: Some(150_000),
        track_width: Some(300_000),
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: Some(0),
        patterns: Vec::new(),
    });
    r.net_to_class_mut().insert("CLK".into(), vec![0]);
    b.sizes.track_widths = vec![200_000, 400_000];
    b
}

#[test]
fn first_save_of_an_imported_board_writes_its_rules_and_project() {
    let dir = TempDir::new("import");
    let path = dir.0.join("imported.kicad_pcb");
    let before = imported_board();
    let mut s = Session::from_board(before.clone());
    s.save(Some(&path)).unwrap();
    assert!(path.with_extension("kicad_pro").exists() && path.with_extension("kicad_dru").exists());

    let after = Session::open(&path).unwrap();
    let after = &after.board;
    assert_eq!(after.custom_rules, before.custom_rules);
    let class = after.rules.netclasses().iter().find(|c| c.name == "FAST").expect("FAST class");
    assert_eq!((class.clearance, class.track_width), (Some(150_000), Some(300_000)));
    let fast = after.rules.netclasses().iter().position(|c| c.name == "FAST");
    assert_eq!(after.rules.net_to_class().get("CLK").map(|v| v[0]), fast);
    let r = &after.rules;
    assert_eq!((r.clearance, r.track_width), (127_000, 254_000));
    assert_eq!((r.min_hole_to_hole, r.min_copper_edge_clearance, r.min_mask_web), (300_000, 400_000, 92_075));
    assert_eq!(after.sizes.track_widths, before.sizes.track_widths);
}

#[test]
fn unchanged_save_of_an_opened_board_leaves_project_files() {
    let dir = TempDir::new("native");
    let path = dir.0.join("imported.kicad_pcb");
    Session::from_board(imported_board()).save(Some(&path)).unwrap();
    let pro = path.with_extension("kicad_pro");
    let dru = path.with_extension("kicad_dru");
    std::fs::write(&pro, std::fs::read_to_string(&pro).unwrap() + " ").unwrap();
    std::fs::write(&dru, std::fs::read_to_string(&dru).unwrap() + " ").unwrap();
    let (pro_text, dru_text) = (std::fs::read_to_string(&pro).unwrap(), std::fs::read_to_string(&dru).unwrap());

    let mut s = Session::open(&path).unwrap();
    s.save(None).unwrap();
    assert_eq!(std::fs::read_to_string(&pro).unwrap(), pro_text);
    assert_eq!(std::fs::read_to_string(&dru).unwrap(), dru_text);
}

fn project(path: &std::path::Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(path.with_extension("kicad_pro")).unwrap()).unwrap()
}

#[test]
fn first_save_of_an_imported_board_writes_rules_equal_to_the_defaults() {
    // An import whose values equal a new board's still has them written: KiCad's own defaults
    // for a project without them are not ticad's.
    let dir = TempDir::new("stock");
    let path = dir.0.join("stock.kicad_pcb");
    let b = Board::new();
    Session::from_board(b.clone()).save(Some(&path)).unwrap();
    let doc = project(&path);
    let classes = doc["net_settings"]["classes"].as_array().expect("classes");
    let d = classes.iter().find(|c| c["name"] == "Default").expect("Default class written");
    assert_eq!(d["clearance"].as_f64(), Some(to_mm(b.rules.clearance)));
    assert_eq!(d["track_width"].as_f64(), Some(to_mm(b.rules.track_width)));
    let rules = &doc["board"]["design_settings"]["rules"];
    assert_eq!(rules["min_clearance"].as_f64(), Some(to_mm(b.rules.min_clearance)));
    assert_eq!(rules["min_hole_to_hole"].as_f64(), Some(to_mm(b.rules.min_hole_to_hole)));
}

#[test]
fn class_edit_keeps_the_projects_default_class_entry() {
    // The board in memory has no Default class, the project file has one with KiCad keys
    // ticad does not model: rewriting the classes keeps it.
    let dir = TempDir::new("keep_default");
    let path = dir.0.join("keep.kicad_pcb");
    let mut s = Session::from_board(imported_board());
    s.save(Some(&path)).unwrap();
    let mut doc = project(&path);
    let classes = doc["net_settings"]["classes"].as_array_mut().unwrap();
    let d = classes.iter_mut().find(|c| c["name"] == "Default").expect("Default class written");
    d["wire_width"] = serde_json::json!(6);
    d["schematic_color"] = serde_json::json!("rgba(0, 0, 0, 0.000)");
    std::fs::write(path.with_extension("kicad_pro"), serde_json::to_string_pretty(&doc).unwrap()).unwrap();

    let mut classes = s.board.rules.netclasses().to_vec();
    assert!(!classes.iter().any(|c| c.name == "Default"));
    classes.push(NetClass { name: "SLOW".into(), clearance: Some(500_000), ..classes[0].clone() });
    let map = s.board.rules.net_to_class().clone();
    s.set_netclasses(classes.clone(), map.clone()).unwrap();
    s.save(Some(&path)).unwrap();
    let d = project(&path)["net_settings"]["classes"].as_array().unwrap().iter().find(|c| c["name"] == "Default").cloned().expect("Default kept");
    assert_eq!(d["wire_width"], serde_json::json!(6));
    assert_eq!(d["clearance"].as_f64(), Some(0.127));

    // The class writer alone keeps it too.
    let mut doc = project(&path);
    doc = netfile::with_netclasses(doc, &classes, &map).unwrap();
    let d = doc["net_settings"]["classes"].as_array().unwrap().iter().find(|c| c["name"] == "Default").cloned().expect("Default kept");
    assert_eq!(d["wire_width"], serde_json::json!(6));
}

#[test]
fn board_rule_edits_keep_the_default_class_and_undo_exactly() {
    let mut b = Board::new();
    let r = Arc::make_mut(&mut b.rules);
    let clearance = r.clearance;
    let template = NetClass { name: "Default".into(), clearance: None, track_width: Some(r.track_width), via_diameter: None, via_drill: None, diff_pair_gap: None, microvia_diameter: None, microvia_drill: None, diff_pair_width: None, diff_pair_via_gap: None, priority: Some(i32::MAX as i64), patterns: Vec::new() };
    r.netclasses_mut().push(template);
    let mut s = Session::from_board(b);
    let state = |s: &Session| {
        let d = s.board.rules.netclasses()[0].clone();
        (s.board.rules.clearance, d.clearance, s.board.rules.track_width, d.track_width)
    };
    let start = state(&s);

    // A board rule sets the class's value, one the class left unset included.
    s.apply(vec![Op::SetSetting { path: "rules.clearance".into(), value: Value::Length(311_000) }]).unwrap();
    assert_eq!((state(&s).0, state(&s).1), (311_000, Some(311_000)));
    assert!(s.undo());
    assert_eq!(state(&s), start);
    assert!(s.redo());
    assert_eq!((state(&s).0, state(&s).1), (311_000, Some(311_000)));
    assert!(s.undo());
    assert_eq!(state(&s), start);
    assert_eq!(start.0, clearance);

    // A Default class value sets the board rule.
    let mut classes = s.board.rules.netclasses().to_vec();
    classes[0].track_width = Some(333_000);
    let map = s.board.rules.net_to_class().clone();
    s.set_netclasses(classes, map).unwrap();
    assert_eq!((state(&s).2, state(&s).3), (333_000, Some(333_000)));
    assert!(s.undo());
    assert_eq!(state(&s), start);
    assert!(s.redo());
    assert_eq!((state(&s).2, state(&s).3), (333_000, Some(333_000)));
}

fn default_class_board() -> Board {
    let mut b = Board::new();
    let r = Arc::make_mut(&mut b.rules);
    let (clearance, track, via, drill) = (r.clearance, r.track_width, r.via_size, r.via_drill);
    r.netclasses_mut().push(NetClass { name: "Default".into(), clearance: Some(clearance), track_width: Some(track), via_diameter: Some(via), via_drill: Some(drill), diff_pair_gap: None, microvia_diameter: None, microvia_drill: None, diff_pair_width: None, diff_pair_via_gap: None, priority: Some(i32::MAX as i64), patterns: Vec::new() });
    b
}

#[test]
fn per_user_undo_sees_a_default_class_edit_as_a_clash_with_a_board_rule_edit() {
    // A board rule and the Default class hold the same value: user 2 changing it through the
    // class has changed what user 1's rule edit set.
    let mut s = Session::from_board(default_class_board());
    s.set_user(1);
    s.apply(vec![Op::SetSetting { path: "rules.clearance".into(), value: Value::Length(311_000) }]).unwrap();
    s.set_user(2);
    let mut classes = s.board.rules.netclasses().to_vec();
    classes[0].clearance = Some(277_000);
    let map = s.board.rules.net_to_class().clone();
    s.set_netclasses(classes, map).unwrap();
    let err = s.undo_for(1).expect_err("user 2 changed the clearance since");
    assert!(err.0.contains("rules.clearance"), "{}", err.0);
    assert_eq!(s.board.rules.clearance, 277_000);

    // And the other way round.
    let mut s = Session::from_board(default_class_board());
    s.set_user(1);
    let mut classes = s.board.rules.netclasses().to_vec();
    classes[0].clearance = Some(277_000);
    let map = s.board.rules.net_to_class().clone();
    s.set_netclasses(classes, map).unwrap();
    s.set_user(2);
    s.apply(vec![Op::SetSetting { path: "rules.clearance".into(), value: Value::Length(311_000) }]).unwrap();
    assert!(s.undo_for(1).is_err());
    assert_eq!(s.board.rules.clearance, 311_000);
}

#[test]
fn per_user_undo_of_a_rule_edit_that_set_the_class_clashes_with_a_class_added_since() {
    // The Default class had no clearance: user 1's rule edit gave it one, and its undo puts
    // the class list back as it was, which would drop a class user 2 added since.
    let mut b = default_class_board();
    Arc::make_mut(&mut b.rules).netclasses_mut()[0].clearance = None;
    let mut s = Session::from_board(b);
    s.set_user(1);
    s.apply(vec![Op::SetSetting { path: "rules.clearance".into(), value: Value::Length(311_000) }]).unwrap();
    s.set_user(2);
    let mut classes = s.board.rules.netclasses().to_vec();
    classes.push(NetClass { name: "X".into(), clearance: Some(400_000), priority: None, ..classes[0].clone() });
    let map = s.board.rules.net_to_class().clone();
    s.set_netclasses(classes, map).unwrap();
    let err = s.undo_for(1).expect_err("user 2 changed the classes since");
    assert!(err.0.contains("netclasses"), "{}", err.0);
    assert!(s.board.rules.netclasses().iter().any(|c| c.name == "X"));
}
