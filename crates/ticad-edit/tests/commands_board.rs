//! The board and file command family: each command's reply equals the direct engine call.
use std::path::{Path, PathBuf};
use ticad_edit::commands;
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Outline};

fn registry() -> Registry {
    let mut r = Registry::new();
    commands::register_all(&mut r).unwrap();
    r
}

fn corpus_board() -> Option<PathBuf> {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    // The corpus is not tracked; a worktree finds it in the main checkout.
    here.ancestors().map(|a| a.join(rel)).find(|p| p.exists())
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ticad-cmdboard-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn p(path: &Path) -> String {
    path.to_str().unwrap().to_string()
}

#[test]
fn commands_board_replies_match_engine_methods() {
    let reg = registry();
    let d = scratch("replies");
    // new: the same board made by the command and by the method (different paths, same text shape).
    let (a, b) = (d.join("a.kicad_pcb"), d.join("b.kicad_pcb"));
    let (mut ea, mut eb) = (Engine::new(), Engine::new());
    let ra = reg.invoke(&mut ea, "board.new", Params::new().text("path", &p(&a)).text("layers", "4").text("planes", "In1.Cu,In2.Cu").text("outline", "0,0,40,30,r2"));
    let rb = eb
        .new_board(&b, 4, &["In1.Cu".to_string(), "In2.Cu".to_string()], Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 40.0, y1: 30.0, r: 2.0 }))
        .unwrap();
    assert!(!ra.is_error, "{}", ra.text);
    assert_eq!(ra.text.replace(&p(&a), "X"), rb.replace(&p(&b), "X"));
    assert!(reg.invoke(&mut ea, "board.new", Params::new().text("path", &p(&a))).is_error, "refuses to overwrite");

    // open, info, outline, save, rules.reload on a corpus board when present, else on the new one
    let board = corpus_board().unwrap_or(a.clone());
    let (mut ec, mut ed) = (Engine::new(), Engine::new());
    let r = reg.invoke(&mut ec, "board.open", Params::new().text("path", &p(&board)));
    assert_eq!(r.text, ed.open(&board).unwrap());
    assert_eq!(reg.invoke(&mut ec, "board.info", Params::new()).text, ed.info().unwrap());
    assert_eq!(reg.invoke(&mut ec, "rules.reload", Params::new()).text, ed.reload_rules().unwrap());
    let r = reg.invoke(&mut ec, "board.outline", Params::new().text("rect", "0,0,50,25").text("radius", "1.5"));
    assert_eq!(r.text, ed.set_outline(Outline::Rect { x0: 0.0, y0: 0.0, x1: 50.0, y1: 25.0, r: 1.5 }).unwrap());
    let r = reg.invoke(&mut ec, "board.outline", Params::new().text("points", "0,0;10,0;10,10"));
    assert_eq!(r.text, ed.set_outline(Outline::Poly(vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)])).unwrap());
    assert!(reg.invoke(&mut ec, "board.outline", Params::new()).is_error);
    let (s1, s2) = (d.join("s1.kicad_pcb"), d.join("s2.kicad_pcb"));
    let r = reg.invoke(&mut ec, "board.save", Params::new().text("path", &p(&s1)));
    assert_eq!(r.text.replace(&p(&s1), "X"), ed.save(Some(&s2)).unwrap().replace(&p(&s2), "X"));

    // netlist: a footprint that cannot be found gives the same reply (error or not) both ways
    let net = d.join("x.net");
    std::fs::write(&net, "(export (version \"E\") (components (comp (ref \"X1\") (value \"?\") (footprint \"NoSuchLib:NoSuchFootprint\"))) (nets))").unwrap();
    let r = reg.invoke(&mut ec, "netlist.import", Params::new().text("path", &p(&net)).text("libs", &p(&d)));
    match ed.import_netlist_with(&net, &[d.clone()]) {
        Ok(t) => assert_eq!((r.is_error, r.text), (false, t)),
        Err(e) => assert_eq!((r.is_error, r.text), (true, e.0)),
    }
}

#[test]
fn commands_board_specs_complete() {
    let reg = registry();
    let ids: Vec<&str> = reg.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["board.info", "board.new", "board.open", "board.outline", "board.save", "netlist.import", "rules.reload"]);
    for s in reg.iter() {
        assert!(!s.title.is_empty() && !s.description.is_empty() && s.example.is_some(), "{}", s.id);
    }
    let mcp = |id: &str| reg.get(id).unwrap().mcp_name.clone();
    assert_eq!(mcp("board.open").as_deref(), Some("board_open"));
    assert_eq!(mcp("board.save").as_deref(), Some("board_save"));
    assert_eq!(mcp("board.info").as_deref(), Some("board_info"));
    assert_eq!(mcp("board.outline").as_deref(), Some("board_outline"));
    assert_eq!(mcp("netlist.import").as_deref(), Some("netlist_import"));
    let tl = |id: &str| reg.get(id).unwrap().tl_short.clone();
    assert_eq!(tl("board.save").as_deref(), Some("save"));
    assert_eq!(tl("board.outline").as_deref(), Some("outline"));
    assert_eq!(tl("netlist.import").as_deref(), Some("netlist"));
    assert_eq!(tl("board.info").as_deref(), Some("?i"));
    let names = |id: &str| reg.get(id).unwrap().params.iter().map(|x| x.name.clone()).collect::<Vec<_>>();
    assert_eq!(names("board.open"), ["path"]);
    assert_eq!(names("board.save"), ["path"]);
    assert_eq!(names("netlist.import"), ["path", "libs"]);
    assert_eq!(names("board.new"), ["path", "layers", "planes", "outline"]);
    assert_eq!(names("board.outline"), ["rect", "radius", "points"]);
}
