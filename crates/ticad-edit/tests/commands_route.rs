//! The routing command family against the engine methods it wraps.
use std::path::PathBuf;
use std::sync::Arc;
use ticad_edit::{commands, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::units::to_mm;

fn board_path() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // The corpus is not tracked: a worktree finds it in the main checkout.
    [here.join("../..").join(rel), here.join("../../../../..").join(rel)].into_iter().find(|p| p.exists()).expect("corpus board not found")
}

fn engine() -> Engine {
    let mut reg = Registry::new();
    commands::register_all(&mut reg).unwrap();
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(reg));
    e.open(&board_path()).unwrap();
    e
}

/// What an agent sees of a reply.
fn seen(r: &Reply) -> (bool, String, Option<Vec<u8>>) {
    (r.is_error, r.text.clone(), r.png.clone())
}

type Step = (bool, String, Option<Vec<u8>>);

/// The original routing of one net as (layer, start, end, width) segments, in mm.
fn original(e: &Engine, net: &str) -> Vec<(String, (f64, f64), (f64, f64), f64)> {
    let b = e.board().unwrap();
    let id = b.net(net).unwrap();
    b.tracks
        .iter()
        .filter(|t| t.net == id)
        .map(|t| {
            let (a, z) = t.endpoints();
            (t.layer.name(), (to_mm(a.x), to_mm(a.y)), (to_mm(z.x), to_mm(z.y)), to_mm(t.width))
        })
        .collect()
}

const NET: &str = "/DATA-RB7";

#[test]
fn commands_route_replay_matches_engine_methods() {
    let mut a = engine();
    let mut b = engine();
    for e in [&mut a, &mut b] {
        e.route_image.terse = true;
    }
    let segs = original(&a, NET);
    assert!(!segs.is_empty());
    let mut via_methods: Vec<Step> = vec![];
    let mut via_commands: Vec<Step> = vec![];

    via_methods.push(seen(&Reply::text(a.rip_net(NET).unwrap())));
    via_commands.push(seen(&Reply::text(b.rip_net(NET).unwrap())));

    for (layer, s, z, w) in &segs {
        let from = format!("{},{}", s.0, s.1);
        let r = a.route_begin(&from, Some(layer), Some(*w), Some(NET)).unwrap();
        via_methods.push(seen(&r));
        let r = a.route_to(z.0, z.1).unwrap();
        via_methods.push(seen(&r));
        via_methods.push(seen(&Reply::text(a.route_commit().unwrap_or_else(|e| e.0))));

        let r = b.invoke("route.begin", Params::new().text("from", &from).text("layer", layer).text("width", &format!("{w}")).text("net", NET));
        via_commands.push(seen(&r));
        let r = b.invoke("route.to", Params::new().text("x", &format!("{}", z.0)).text("y", &format!("{}", z.1)));
        via_commands.push(seen(&r));
        let r = b.invoke("route.commit", Params::new());
        via_commands.push(seen(&r));
    }
    assert_eq!(via_methods, via_commands);
    assert!(via_methods.iter().any(|s| !s.0), "some step is accepted");
    assert_eq!(original(&a, NET), original(&b, NET));

    // Rejections keep their text, through the registry too.
    let from = format!("{},{}", segs[0].1 .0, segs[0].1 .1);
    let m = a.route_begin(&from, Some(&segs[0].0), None, Some(NET)).unwrap();
    let c = b.invoke("route_begin", Params::new().text("from", &from).text("layer", &segs[0].0).text("net", NET));
    assert_eq!(seen(&m), seen(&c));
    let m = a.route_to(186.69, 120.65).unwrap();
    let c = b.invoke(">", Params::new().text("x", "186.69").text("y", "120.65"));
    assert!(m.is_error && c.is_error);
    assert_eq!(m.text, c.text);
    assert!(c.text.contains("REJECT"), "{}", c.text);
    // Aborting is the same through both, and no route remains.
    assert_eq!(a.route_abort().unwrap(), b.invoke("x", Params::new()).text);
    assert!(a.route.is_none() && b.route.is_none());
}

#[test]
fn commands_route_terse_reply_unchanged() {
    let mut e = engine();
    e.rip_net("/DATA-RB7").unwrap();
    let r = e.invoke("route.options", Params::new().text("terse", "true"));
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.contains("terse on"), "{}", r.text);
    let r = e.invoke("route.begin", Params::new().text("from", "U1.5").text("layer", "F.Cu"));
    assert!(!r.is_error, "{}", r.text);
    // Accepted: a 28x28 image and no text.
    let r = e.invoke("route.to", Params::new().text("x", "188.73").text("y", "118"));
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.is_empty(), "{}", r.text);
    let png = r.png.expect("image");
    let be = |i: usize| u32::from_be_bytes([png[i], png[i + 1], png[i + 2], png[i + 3]]);
    assert_eq!((be(16), be(20)), (28, 28));
    // Rejected: full text, same as the method.
    let r = e.invoke("route.to", Params::new().text("x", "186.69").text("y", "120.65"));
    assert!(r.is_error && r.text.contains("REJECT") && r.text.contains("furthest legal point"), "{}", r.text);
    // Terse off: full ACCEPT text.
    e.invoke("route.options", Params::new().text("terse", "off"));
    let r = e.invoke("route.to", Params::new().text("x", "188.73").text("y", "121.9"));
    assert!(r.text.starts_with("ACCEPT"), "{}", r.text);
    // The route is engine state; nothing is committed until route.commit.
    assert!(e.route.is_some());
    let r = e.invoke("route.abort", Params::new());
    assert!(!r.is_error && e.route.is_none());
}

#[test]
fn commands_route_specs_complete() {
    let mut reg = Registry::new();
    commands::register_all(&mut reg).unwrap();
    let want = [
        ("route.begin", "@", "route_begin"),
        ("route.to", ">", "route_to"),
        ("route.shove", ">!", "route_shove"),
        ("route.via", "v", "route_via"),
        ("route.auto", ">>", "route_auto"),
        ("route.variants", "?alt", "route_variants"),
        ("route.pick", "pick", "route_pick"),
        ("route.undo", "u", "route_undo"),
        ("route.commit", ".", "route_commit"),
        ("route.abort", "x", "route_abort"),
        ("route.options", "", "route_options"),
        ("route.finish", "fin", "route_finish"),
        ("route.auto_layers", "autolayers", "route_auto_layers"),
    ];
    for (id, tl, mcp) in want {
        let s = reg.get(id).unwrap_or_else(|| panic!("{id} missing"));
        assert_eq!(s.id, id);
        assert_eq!(s.mcp_name.as_deref(), Some(mcp));
        assert_eq!(s.tl_short.as_deref(), Some(tl).filter(|t| !t.is_empty()));
        assert!(!s.description.is_empty());
        assert_eq!(reg.get(mcp).unwrap().id, id);
        if !tl.is_empty() {
            assert_eq!(reg.get(tl).unwrap().id, id);
        }
    }
}
