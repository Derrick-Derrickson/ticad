use std::path::{Path, PathBuf};
use ticad_edit::commands::board;
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Outline};

fn registry() -> Registry {
    let mut r = Registry::new();
    board::register(&mut r).unwrap();
    r
}

/// A scratch directory, removed when the guard drops (also on panic).
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_cmd_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

/// The pic_programmer corpus board, copied into a scratch directory so the corpus is never written.
fn scratch(tag: &str) -> Scratch {
    let rel = "corpus/boards/pic_programmer";
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel);
    let d = Scratch::new(tag);
    for f in std::fs::read_dir(&src).unwrap().flatten() {
        let n = f.file_name();
        let n = n.to_string_lossy();
        if n.starts_with("pic_programmer.kicad_p") || n.ends_with(".kicad_dru") {
            std::fs::copy(f.path(), d.join(&*n)).unwrap();
        }
    }
    d
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

#[test]
fn commands_board_replies_match_engine_methods() {
    let reg = registry();
    let (dir_a, dir_b) = (scratch("board_a"), scratch("board_b"));
    let (b1, b2) = (dir_a.join("pic_programmer.kicad_pcb"), dir_b.join("pic_programmer.kicad_pcb"));
    let mut direct = Engine::new();
    let mut via = Engine::new();
    let want = direct.open(&b1).unwrap();
    let got = reg.invoke(&mut via, "board.open", Params::new().text("path", &s(&b2)));
    assert!(!got.is_error && got.text.replace(&s(&dir_b), &s(&dir_a)) == want, "{}", got.text);
    assert_eq!(reg.invoke(&mut via, "board.info", Params::new()).text.replace(&s(&dir_b), &s(&dir_a)), direct.info().unwrap());
    assert_eq!(reg.invoke(&mut via, "rules.reload", Params::new()).text, direct.reload_rules().unwrap());
    // outline: rectangle with radius, then polygon
    let want = direct.set_outline(Outline::Rect { x0: 0.0, y0: 0.0, x1: 50.0, y1: 40.0, r: 2.0 }).unwrap();
    let got = reg.invoke(&mut via, "board.outline", Params::new().text("rect", "0,0,50,40").text("radius", "2"));
    assert_eq!(got.text, want);
    let want = direct.set_outline(Outline::Poly(vec![(0.0, 0.0), (30.0, 0.0), (30.0, 20.0)])).unwrap();
    let got = reg.invoke(&mut via, "board.outline", Params::new().text("points", "0,0 30,0 30,20"));
    assert_eq!(got.text, want);
    assert!(reg.invoke(&mut via, "board.outline", Params::new()).is_error);
    // save to a new path
    let (p1, p2) = (b1.with_file_name("one.kicad_pcb"), b2.with_file_name("two.kicad_pcb"));
    let want = direct.save(Some(&p1)).unwrap();
    let got = reg.invoke(&mut via, "board.save", Params::new().text("path", &s(&p2)));
    assert_eq!(got.text.replace(&s(&dir_b), &s(&dir_a)).replace("two.", "one."), want);
    // omitted path overwrites the opened file
    assert!(reg.invoke(&mut via, "board.save", Params::new()).text.starts_with("saved "));
    // new board, including the refusal to overwrite
    let (n1, n2) = (b1.with_file_name("n1.kicad_pcb"), b2.with_file_name("n2.kicad_pcb"));
    let mut e1 = Engine::new();
    let want = e1.new_board(&n1, 4, &["In1.Cu".to_string()], Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 60.0, y1: 45.0, r: 2.0 })).unwrap();
    let got = reg.invoke(&mut via, "board.new", Params::new().text("path", &s(&n2)).text("layers", "4").text("planes", "In1.Cu").text("outline", "0,0,60,45,r2"));
    assert_eq!(got.text.replace(&s(&dir_b), &s(&dir_a)).replace("n2.", "n1."), want);
    assert!(reg.invoke(&mut via, "board.new", Params::new().text("path", &s(&n2))).is_error);
    // netlist import: same error as the direct call
    let (nl1, nl2) = (b1.with_file_name("missing.net"), b2.with_file_name("missing.net"));
    let want = direct.import_netlist_with(&nl1, &[]).unwrap_err().0;
    let got = reg.invoke(&mut via, "netlist.import", Params::new().text("path", &s(&nl2)));
    assert!(got.is_error && got.text.replace(&s(&dir_b), &s(&dir_a)) == want, "{} / {want}", got.text);
}

const BLANK: &str = "(kicad_pcb\n\t(version 20260206)\n\t(generator \"pcbnew\")\n\t(general (thickness 1.6))\n\t(layers\n\t\t(0 \"F.Cu\" signal)\n\t\t(2 \"B.Cu\" signal)\n\t\t(25 \"Edge.Cuts\" user)\n\t\t(31 \"F.CrtYd\" user \"F.Courtyard\")\n\t\t(35 \"F.Fab\" user)\n\t\t(5 \"F.SilkS\" user \"F.Silkscreen\")\n\t)\n\t(setup (pad_to_mask_clearance 0))\n\t(net 0 \"\")\n)\n";

const CUSTOM_FP: &str = "(footprint \"FP\"\n\t(layer \"F.Cu\")\n\t(pad \"1\" smd rect (at -0.8 0) (size 0.8 0.9) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\"))\n\t(pad \"2\" smd rect (at 0.8 0) (size 0.8 0.9) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\"))\n)\n";

const NETLIST: &str = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP"))
    (comp (ref "R2") (value "1k") (footprint "Custom:FP")))
  (nets
    (net (code "1") (name "MID") (node (ref "R1") (pin "2")) (node (ref "R2") (pin "1")))))
"#;

#[test]
fn netlist_import_success_matches_engine_with_libs() {
    let reg = registry();
    let mk = |tag: &str| {
        let d = Scratch::new(&format!("nl_{tag}"));
        std::fs::write(d.join("b.kicad_pcb"), BLANK).unwrap();
        std::fs::write(d.join("b.net"), NETLIST).unwrap();
        // The footprint exists only in the second `libs` entry, so the import succeeds only if
        // the handler splits the comma list and trims the entries.
        let lib = d.join("libB").join("Custom.pretty");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("FP.kicad_mod"), CUSTOM_FP).unwrap();
        d
    };
    let (d1, d2) = (mk("direct"), mk("via"));
    let mut direct = Engine::new();
    let mut via = Engine::new();
    direct.open(&d1.join("b.kicad_pcb")).unwrap();
    let opened = reg.invoke(&mut via, "board.open", Params::new().text("path", &s(&d2.join("b.kicad_pcb"))));
    assert!(!opened.is_error, "{}", opened.text);
    let libs = [PathBuf::from("/nonexistent/libA"), d1.join("libB")];
    let want = direct.import_netlist_with(&d1.join("b.net"), &libs).unwrap();
    assert!(want.contains("added 2 footprint(s)") && !want.contains("not found"), "{want}");
    let list = format!("/nonexistent/libA, {},", s(&d2.join("libB")));
    let got = reg.invoke(&mut via, "netlist.import", Params::new().text("path", &s(&d2.join("b.net"))).text("libs", &list));
    assert!(!got.is_error, "{}", got.text);
    assert_eq!(got.text.replace(&s(&d2), &s(&d1)), want);
}

#[test]
fn commands_board_specs_complete() {
    let reg = registry();
    let mut ids: Vec<&str> = reg.iter().map(|c| c.id.as_str()).collect();
    ids.sort();
    assert_eq!(ids, ["board.close", "board.info", "board.new", "board.open", "board.outline", "board.save", "board.save_template", "board.switch", "netlist.import", "rules.load_profile", "rules.reload"]);
    for (id, mcp, tl) in [
        ("board.open", Some("board_open"), None),
        ("board.save", Some("board_save"), Some("save")),
        ("board.info", Some("board_info"), Some("?i")),
        ("board.outline", Some("board_outline"), Some("outline")),
        ("netlist.import", Some("netlist_import"), Some("netlist")),
        ("board.new", None, None),
        ("rules.reload", None, None),
    ] {
        let c = reg.get(id).unwrap();
        assert!(!c.title.is_empty() && !c.description.is_empty(), "{id}");
        assert_eq!(c.mcp_name.as_deref(), mcp, "{id}");
        assert_eq!(c.tl_short.as_deref(), tl, "{id}");
    }
    let names = |id: &str| reg.get(id).unwrap().params.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
    assert_eq!(names("board.close"), ["board"]);
    assert_eq!(names("board.switch"), ["board"]);
    assert_eq!(names("board.open"), ["path"]);
    assert_eq!(names("board.save"), ["path"]);
    assert_eq!(names("board.new"), ["path", "layers", "planes", "outline", "template", "rules"]);
    assert_eq!(names("board.save_template"), ["path"]);
    assert_eq!(names("board.outline"), ["rect", "radius", "points"]);
    assert_eq!(names("netlist.import"), ["path", "libs"]);
    assert!(names("board.info").is_empty() && names("rules.reload").is_empty());
}
