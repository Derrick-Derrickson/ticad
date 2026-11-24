use std::path::Path;
use ticad_edit::commands::register_all;
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::{LayerId, Point};

fn setup() -> (Engine, Registry) {
    let mut e = Engine::new();
    e.open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb")).unwrap();
    let mut r = Registry::new();
    register_all(&mut r).unwrap();
    (e, r)
}

fn rev(e: &mut Engine) -> u64 {
    e.s_mut().unwrap().rev()
}

#[test]
fn commands_query_replies_match_engine_methods() {
    let (mut e, r) = setup();
    let want = e.footprints(Some("U"), 200).unwrap();
    assert_eq!(r.invoke(&mut e, "query.footprints", Params::new().text("filter", "U")).text, want);
    let want = e.footprints(None, 3).unwrap();
    assert_eq!(r.invoke(&mut e, "footprints", Params::new().text("limit", "3")).text, want);
    let want = e.footprint("U3").unwrap();
    assert_eq!(r.invoke(&mut e, "query.footprint", Params::new().text("ref", "U3")).text, want);
    let net = e.board().unwrap().nets[1].clone();
    let want = e.net(&net).unwrap();
    assert_eq!(r.invoke(&mut e, "query.net", Params::new().text("name", &net)).text, want);
    let want = e.unrouted(50).unwrap();
    assert_eq!(r.invoke(&mut e, "query.unrouted", Params::new()).text, want);
    let want = e.placement_score(10).unwrap();
    assert_eq!(r.invoke(&mut e, "query.placement_score", Params::new()).text, want);
    let want = e.layer_report(None).unwrap();
    assert_eq!(r.invoke(&mut e, "query.layers", Params::new()).text, want);
    let want = e.layer_report(Some(LayerId::F_CU)).unwrap();
    assert_eq!(r.invoke(&mut e, "layers", Params::new().text("layer", "F.Cu")).text, want);
    let want = e.probe(Point::mm(50.0, 50.0), Some(LayerId::F_CU), 0).unwrap();
    let got = r.invoke(&mut e, "query.probe", Params::new().text("x", "50").text("y", "50").text("layer", "F.Cu"));
    assert_eq!(got.text, want);
    // errors come through as errors
    assert!(r.invoke(&mut e, "query.footprint", Params::new().text("ref", "NOPE")).is_error);
    // view.render returns the image through Reply, the same as the direct call
    let direct = e.view_simple(Some((50.0, 50.0)), Some((20.0, 20.0)), Some(64), ticad_render::LayerFilter::Default, None).unwrap();
    let got = r.invoke(&mut e, "view.render", Params::new().text("x", "50").text("y", "50").text("width", "20").text("tokens", "64"));
    assert!(!got.is_error, "{}", got.text);
    assert!(got.png.is_some());
    assert_eq!(got.png, direct.png);
    assert_eq!(got.text, direct.text);
}

#[test]
fn commands_query_make_no_commit() {
    let (mut e, r) = setup();
    let net = e.board().unwrap().nets[1].clone();
    let calls: Vec<(&str, Params)> = vec![
        ("query.footprints", Params::new()),
        ("query.footprint", Params::new().text("ref", "U3")),
        ("query.net", Params::new().text("name", &net)),
        ("query.unrouted", Params::new()),
        ("query.probe", Params::new().text("x", "50").text("y", "50")),
        ("query.placement_score", Params::new()),
        ("query.layers", Params::new()),
        ("view.render", Params::new().text("tokens", "32")),
    ];
    assert_eq!(calls.len(), r.iter().count());
    for (id, p) in calls {
        assert!(r.get(id).unwrap().read_only, "{id} must be declared read-only");
        let before = rev(&mut e);
        let hist = e.s_mut().unwrap().history().len();
        let reply = r.invoke(&mut e, id, p);
        assert!(!reply.is_error, "{id}: {}", reply.text);
        assert_eq!(rev(&mut e), before, "{id} changed the revision");
        assert_eq!(e.s_mut().unwrap().history().len(), hist, "{id} added history");
    }
}
