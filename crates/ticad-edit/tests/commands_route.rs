//! The routing command family against the engine methods it wraps.
use std::path::PathBuf;
use std::sync::Arc;
use ticad_edit::{commands, lint};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::units::{to_mm, Point};

fn board_path() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // The corpus is not tracked: a worktree finds it in the main checkout.
    [here.join("../..").join(rel), here.join("../../../../..").join(rel)].into_iter().find(|p| p.exists()).expect("corpus board not found")
}

fn engine() -> Engine {
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(commands::registry()));
    e.open(&board_path()).unwrap();
    e
}

type Step = (bool, String, Option<Vec<u8>>);

/// What an agent sees of a reply.
fn seen(r: &Reply) -> Step {
    (r.is_error, r.text.clone(), r.png.clone())
}

/// A text result as a reply, built the same way as the command handlers build theirs.
fn tx(r: Result<String, ticad_engine::EngineError>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(e) => Reply::error(e.0),
    }
}
fn rp(r: Result<Reply, ticad_engine::EngineError>) -> Reply {
    r.unwrap_or_else(|e| Reply::error(e.0))
}

/// Two engines, one driven through the engine methods and one through the commands. Every step
/// is run on both and the replies compared at once.
struct Pair {
    a: Engine,
    b: Engine,
    steps: usize,
    accepted: usize,
    rejected: usize,
}

impl Pair {
    fn new() -> Pair {
        let (mut a, mut b) = (engine(), engine());
        for e in [&mut a, &mut b] {
            e.route_image.terse = true;
        }
        Pair { a, b, steps: 0, accepted: 0, rejected: 0 }
    }
    fn step(&mut self, method: impl FnOnce(&mut Engine) -> Reply, id: &str, p: Params) -> Reply {
        let m = method(&mut self.a);
        let c = self.b.invoke(id, p);
        assert_eq!(seen(&m), seen(&c), "step {} ({id}) differs", self.steps);
        self.steps += 1;
        if m.is_error {
            self.rejected += 1;
        } else {
            self.accepted += 1;
        }
        c
    }
    fn begin(&mut self, from: &str, layer: &str, width: Option<f64>, net: Option<&str>) -> Reply {
        let mut p = Params::new().text("from", from).text("layer", layer);
        if let Some(w) = width {
            p = p.text("width", &format!("{w}"));
        }
        if let Some(n) = net {
            p = p.text("net", n);
        }
        let layer = layer.to_string();
        let net = net.map(String::from);
        let f = from.to_string();
        self.step(move |e| rp(e.route_begin(&f, Some(&layer), width, net.as_deref())), "route.begin", p)
    }
    fn to(&mut self, x: f64, y: f64) -> Reply {
        self.step(move |e| rp(e.route_to(x, y)), "route.to", Params::new().text("x", &format!("{x}")).text("y", &format!("{y}")))
    }
    fn commit(&mut self) -> Reply {
        self.step(|e| tx(e.route_commit()), "route.commit", Params::new())
    }
    fn same_board(&self) {
        assert_eq!(fingerprint(&self.a), fingerprint(&self.b));
    }
}

type Seg = (String, (f64, f64), (f64, f64), f64);

type TrackFingerprint = (String, Point, Point, i64, u32);

fn fingerprint(e: &Engine) -> (Vec<TrackFingerprint>, usize) {
    let b = e.board().unwrap();
    let mut t: Vec<_> = b
        .tracks
        .iter()
        .map(|t| {
            let (x, y) = t.endpoints();
            (t.layer.name(), x, y, t.width, t.net.0)
        })
        .collect();
    t.sort_by_key(|k| format!("{k:?}"));
    (t, b.vias.len())
}

fn segs_of(e: &Engine, net: &str) -> Vec<Seg> {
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

/// (position, from layer, to layer) of the net's vias.
fn vias_of(e: &Engine, net: &str) -> Vec<((f64, f64), String, String)> {
    let b = e.board().unwrap();
    let id = b.net(net).unwrap();
    b.vias.iter().filter(|v| v.net == id).map(|v| ((to_mm(v.pos.x), to_mm(v.pos.y)), v.layers.0.name(), v.layers.1.name())).collect()
}

fn pt(p: (f64, f64)) -> String {
    format!("{},{}", p.0, p.1)
}

/// Rip a net on both sides and replay its original routing: every segment as begin/to/commit and
/// every via as begin/via/to/commit.
fn replay_net(pr: &mut Pair, net: &str) {
    let segs = segs_of(&pr.a, net);
    let vias = vias_of(&pr.a, net);
    let m = Reply::text(pr.a.rip_net(net).unwrap());
    let c = pr.b.invoke("edit.rip_net", Params::new().text("net", net));
    assert_eq!(seen(&m), seen(&c));
    for (layer, s, z, w) in &segs {
        pr.begin(&pt(*s), layer, Some(*w), Some(net));
        pr.to(z.0, z.1);
        pr.commit();
    }
    for (at, l0, l1) in &vias {
        pr.begin(&pt(*at), l0, None, Some(net));
        let l1c = l1.clone();
        pr.step(move |e| rp(e.route_via(Some(&l1c))), "route.via", Params::new().text("layer", l1));
        if let Some((_, s, z, _)) = segs.iter().find(|(l, s, z, _)| l == l1 && (*s == *at || *z == *at)) {
            let far = if *s == *at { *z } else { *s };
            pr.to(far.0, far.1);
        }
        pr.commit();
    }
}

#[test]
fn commands_route_replay_matches_engine() {
    let mut pr = Pair::new();
    let b = pr.a.board().unwrap();
    let mut nets: Vec<String> =
        (0..b.nets.len()).filter_map(|i| b.nets.get(i).cloned()).filter(|n| !n.is_empty() && b.net(n).is_some()).collect();
    nets.retain(|n| !segs_of(&pr.a, n).is_empty() || !vias_of(&pr.a, n).is_empty());
    // Every net with vias, and the smallest of the rest, keeps the run short.
    nets.sort_by_key(|n| (vias_of(&pr.a, n).is_empty(), segs_of(&pr.a, n).len()));
    let keep = nets.iter().filter(|n| !vias_of(&pr.a, n).is_empty()).count() + 12;
    nets.truncate(keep);
    assert!(nets.len() > 10, "{} routed nets", nets.len());
    let with_vias = nets.iter().filter(|n| !vias_of(&pr.a, n).is_empty()).count();
    assert!(with_vias > 0, "the board has vias");
    for (i, n) in nets.iter().enumerate() {
        replay_net(&mut pr, n);
        pr.same_board();
        // A rejection: from this net's first segment to another net's segment end.
        let other = &nets[(i + 1) % nets.len()];
        if let (Some(mine), Some(theirs)) = (segs_of(&pr.a, n).first().cloned(), segs_of(&pr.a, other).first().cloned()) {
            pr.begin(&pt(mine.1), &mine.0, Some(mine.3), Some(n));
            pr.to(theirs.2 .0, theirs.2 .1);
            pr.step(|e| tx(e.route_abort()), "route.abort", Params::new());
        }
    }
    assert!(pr.accepted > 50 && pr.rejected > 0, "{} accepted, {} rejected of {} steps", pr.accepted, pr.rejected, pr.steps);
}

#[test]
fn commands_route_each_command_matches_method() {
    const NET: &str = "/DATA-RB7";
    let mut pr = Pair::new();
    let segs = segs_of(&pr.a, NET);
    let (layer, s, z) = (segs[0].0.clone(), segs[0].1, segs[segs.len() - 1].2);
    let m = Reply::text(pr.a.rip_net(NET).unwrap());
    let c = pr.b.invoke("edit.rip_net", Params::new().text("net", NET));
    assert_eq!(seen(&m), seen(&c));

    // options and auto_layers, then bad values.
    pr.a.route_image.terse_px = 28;
    pr.a.route_image.terse = true;
    let c = pr.b.invoke("route.options", Params::new().text("terse", "on").text("terse_px", "28"));
    assert!(!c.is_error && c.text.contains("terse on (28 px"), "{}", c.text);
    assert_eq!(format!("{:?}", pr.a.route_image), format!("{:?}", pr.b.route_image));
    let _ = pr.a.set_auto_layers(Some("F.Cu,B.Cu"));
    let c = pr.b.invoke("route.auto_layers", Params::new().text("layers", "F.Cu,B.Cu"));
    assert_eq!(c.text, pr.a.set_auto_layers(Some("F.Cu,B.Cu")).unwrap());
    let c = pr.b.invoke("route.auto_layers", Params::new());
    assert_eq!(c.text, pr.a.set_auto_layers(None).map(|_| c.text.clone()).unwrap());
    let before = pr.b.route_image;
    let c = pr.b.invoke("route.options", Params::new().text("terse_px", "-3"));
    assert!(c.is_error && c.text.contains("negative"), "{}", c.text);
    let c = pr.b.invoke("route.options", Params::new().text("terse_px", "50").text("auto_layers", "Nope.Cu"));
    assert!(c.is_error);
    assert_eq!(format!("{before:?}"), format!("{:?}", pr.b.route_image), "a bad auto_layers changes nothing");
    pr.b.set_auto_layers(Some("F.Cu,B.Cu")).unwrap();
    pr.a.set_auto_layers(Some("F.Cu,B.Cu")).unwrap();
    let full = pr.b.invoke("route.options", Params::new().text("images", "on").text("image_tokens", "300").text("image_size", "10"));
    assert!(!full.is_error, "{}", full.text);
    assert!(full.text.contains("300 tokens, 10 mm"), "{}", full.text);
    pr.b.route_image = pr.a.route_image;
    for n in ["route.undo", "route.pick"] {
        let k = if n == "route.undo" { "steps" } else { "index" };
        let c = pr.b.invoke(n, Params::new().text(k, "-1"));
        assert!(c.is_error && c.text.contains("negative"), "{n}: {}", c.text);
    }
    let c = pr.b.invoke("route.variants", Params::new().text("from", "U1.5").text("to", "U1.6").text("count", "-2"));
    assert!(c.is_error && c.text.contains("negative"), "{}", c.text);

    // begin, to, via, undo, to-offset, abort.
    pr.begin(&pt(s), &layer, None, Some(NET));
    pr.to(s.0 + 0.5, s.1);
    pr.step(|e| rp(e.route_via(Some("B.Cu"))), "route.via", Params::new().text("layer", "B.Cu"));
    pr.step(|e| rp(e.route_undo(1)), "route.undo", Params::new());
    pr.step(|e| rp(e.route_undo(1)), "route.undo", Params::new().text("steps", "1"));
    pr.step(
        |e| {
            let h = e.route.as_ref().unwrap().head;
            rp(e.route_to_pt(Point::new(h.x + 500_000, h.y)))
        },
        "route.to",
        Params::new().text("dx", "0.5").text("dy", "0"),
    );
    pr.step(|e| rp(e.route_to_pad("U1.5")), "route.to", Params::new().text("pad", "U1.5"));
    pr.step(|e| tx(e.route_abort()), "route.abort", Params::new());

    // shove.
    pr.begin(&pt(s), &layer, None, Some(NET));
    pr.step(move |e| rp(e.route_to_shove(s.0 + 0.5, s.1)), "route.shove", Params::new().text("x", &format!("{}", s.0 + 0.5)).text("y", &format!("{}", s.1)));
    pr.step(|e| tx(e.route_abort()), "route.abort", Params::new());

    // auto.
    pr.begin(&pt(s), &layer, None, Some(NET));
    let target = pt(z);
    let t2 = target.clone();
    pr.step(move |e| rp(e.route_auto(&t2)), "route.auto", Params::new().text("target", &target));
    pr.commit();
    pr.same_board();

    // variants and pick, then commit.
    let m = Reply::text(pr.a.rip_net(NET).unwrap());
    let c = pr.b.invoke("edit.rip_net", Params::new().text("net", NET));
    assert_eq!(seen(&m), seen(&c));
    let (f, t) = (pt(s), pt(z));
    let (f2, t2) = (f.clone(), t.clone());
    pr.step(move |e| rp(e.route_variants(&f2, &t2, 3)), "route.variants", Params::new().text("from", &f).text("to", &t).text("count", "3"));
    pr.step(|e| rp(e.route_pick(0)), "route.pick", Params::new().text("index", "0"));
    pr.commit();
    pr.same_board();

    // finish, with a layer restriction that is restored afterwards.
    let m = Reply::text(pr.a.rip_net(NET).unwrap());
    let c = pr.b.invoke("edit.rip_net", Params::new().text("net", NET));
    assert_eq!(seen(&m), seen(&c));
    let was = pr.b.auto_layers.clone();
    let m = {
        let e = &mut pr.a;
        let saved = e.auto_layers.clone();
        e.set_auto_layers(Some("F.Cu")).unwrap();
        let r = e.finish(20.0, false);
        e.auto_layers = saved;
        tx(r)
    };
    let c = pr.b.invoke("route.finish", Params::new().text("seconds", "20").text("rip", "false").text("on", "F.Cu"));
    // The elapsed time is the one thing that differs between runs.
    let strip = |t: &str| t.replacen(t.split(": unrouted").next().unwrap_or(""), "FINISH", 1);
    assert!(!m.is_error && !c.is_error, "{} / {}", m.text, c.text);
    assert_eq!(strip(&m.text), strip(&c.text));
    pr.same_board();
    pr.steps += 1;
    assert_eq!(pr.b.auto_layers, was);
    assert!(pr.steps > 15, "{} steps", pr.steps);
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
    assert!(e.route.is_some());
    let r = e.invoke("route.abort", Params::new());
    assert!(!r.is_error && e.route.is_none());
}

#[test]
fn commands_route_commit_is_the_only_commit() {
    let mut e = engine();
    e.rip_net("/DATA-RB7").unwrap();
    let f0 = fingerprint(&e);
    let ok = |e: &mut Engine, id: &str, p: Params| {
        let r = e.invoke(id, p);
        assert!(!r.is_error, "{id}: {}", r.text);
    };
    ok(&mut e, "route.begin", Params::new().text("from", "U1.5").text("layer", "F.Cu"));
    ok(&mut e, "route.to", Params::new().text("x", "188.73").text("y", "118"));
    assert_eq!(fingerprint(&e), f0, "begin/to do not touch the board");
    // A via may be rejected here; either way the board is untouched.
    e.invoke("route.via", Params::new().text("layer", "B.Cu"));
    e.invoke("route.undo", Params::new());
    assert_eq!(fingerprint(&e), f0, "via/undo do not touch the board");
    ok(&mut e, "route.abort", Params::new());
    assert_eq!(fingerprint(&e), f0, "abort does not touch the board");

    ok(&mut e, "route.begin", Params::new().text("from", "U1.5").text("layer", "F.Cu"));
    ok(&mut e, "route.to", Params::new().text("x", "188.73").text("y", "118"));
    ok(&mut e, "route.commit", Params::new());
    let f1 = fingerprint(&e);
    assert_eq!(f1.0.len(), f0.0.len() + 1, "commit adds the segment");
    // One undo step takes the whole commit back.
    e.undo().unwrap();
    assert_eq!(fingerprint(&e), f0);
}

#[test]
fn commands_route_specs_complete() {
    let reg = commands::registry();
    let want = [
        ("route.begin", "@", "route_begin"),
        ("route.to", ">", "route_to"),
        ("route.shove", ">!", "route_shove"),
        ("route.follow", "follow", "route_follow"),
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
        assert_eq!(reg.get(mcp).unwrap().id, id);
        if !tl.is_empty() {
            assert_eq!(reg.get(tl).unwrap().id, id);
        }
        for p in &s.params {
            assert!(p.default.as_ref().is_none_or(|d| !matches!(d, ticad_engine::command::Value::Length(i64::MIN))), "{id}.{}: sentinel default", p.name);
        }
    }
    let problems: Vec<String> = lint::lint(&reg).into_iter().filter(|l| l.starts_with("route.")).collect();
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn route_options_reads_and_writes_route_settings() {
    let mut e = engine();
    // Bare call reads current settings.
    let bare = e.invoke("route.options", Params::new());
    assert!(!bare.is_error, "{}", bare.text);
    assert!(bare.text.contains("settings: mode=reject"), "{}", bare.text);
    assert!(bare.text.contains("width=rule"), "{}", bare.text);
    assert!(bare.text.contains("via=rule"), "{}", bare.text);
    assert!(bare.text.contains("arc_radius=auto"), "{}", bare.text);

    // Changing only image/terse options does not append the settings line (MCP compat).
    let img = e.invoke("route.options", Params::new().text("terse_px", "20"));
    assert!(!img.is_error, "{}", img.text);
    assert!(!img.text.contains("\nsettings:"), "{}", img.text);

    let r = e.invoke(
        "route.options",
        Params::new()
            .text("mode", "walkaround")
            .text("corner", "90")
            .text("posture", "straight_first")
            .text("width", "0.25")
            .text("via", "0.6/0.3")
            .text("arc_radius", "1.0")
            .text("shove_vias", "off")
            .text("loop_removal", "false")
            .text("neck_down", "false")
            .text("optimiser", "high"),
    );
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.contains("mode=walkaround"), "{}", r.text);
    assert!(r.text.contains("corner=90"), "{}", r.text);
    assert!(r.text.contains("width=0.25mm"), "{}", r.text);
    assert!(r.text.contains("via=0.6/0.3mm"), "{}", r.text);
    assert!(r.text.contains("arc_radius=1mm"), "{}", r.text);
    assert_eq!(e.route_settings.conflict_mode, ticad_engine::ConflictMode::Walkaround);
    assert_eq!(e.route_settings.corner_style, ticad_engine::CornerStyle::Ortho90);
    assert_eq!(e.route_settings.posture, ticad_engine::Posture::StraightFirst);
    assert_eq!(e.route_settings.width_choice, ticad_engine::WidthChoice::Fixed(ticad_model::mm_f64(0.25)));
    assert_eq!(
        e.route_settings.via_choice,
        ticad_engine::ViaChoice::Fixed { size: ticad_model::mm_f64(0.6), drill: ticad_model::mm_f64(0.3) }
    );
    assert_eq!(e.route_settings.arc_radius, Some(ticad_model::mm_f64(1.0)));
    assert!(!e.route_settings.shove_vias);
    assert!(!e.route_settings.loop_removal);
    assert!(!e.route_settings.neck_down);
    assert_eq!(e.route_settings.optimiser_effort, ticad_engine::OptimiserEffort::High);

    // Resetting width, via, and arc_radius back to rule/auto.
    let reset = e.invoke(
        "route.options",
        Params::new().text("width", "rule").text("via", "rule").text("arc_radius", "auto"),
    );
    assert!(!reset.is_error, "{}", reset.text);
    assert_eq!(e.route_settings.width_choice, ticad_engine::WidthChoice::Rule);
    assert_eq!(e.route_settings.via_choice, ticad_engine::ViaChoice::Rule);
    assert_eq!(e.route_settings.arc_radius, None);

    // An invalid value leaves route_settings unchanged.
    let before = e.route_settings.clone();
    let bad = e.invoke("route.options", Params::new().text("mode", "bogus").text("corner", "any"));
    assert!(bad.is_error);
    assert_eq!(e.route_settings, before);
    let bad_via = e.invoke("route.options", Params::new().text("via", "0.3/0.6"));
    assert!(bad_via.is_error);
    assert_eq!(e.route_settings, before);
}

#[test]
fn route_arc_radius_command_sets_steps_and_updates_active_route() {
    let mut e = engine();
    let bare = e.invoke("route.arc_radius", Params::new());
    assert!(!bare.is_error, "{}", bare.text);
    assert_eq!(bare.text, "arc_radius=auto");

    let plus = e.invoke("route.arc_radius", Params::new().text("value", "+"));
    assert!(!plus.is_error, "{}", plus.text);
    assert_eq!(plus.text, "arc_radius=1.25mm");
    assert_eq!(e.route_settings.arc_radius, Some(ticad_model::mm_f64(1.25)));

    let minus = e.invoke("route.arc_radius", Params::new().text("value", "-"));
    assert!(!minus.is_error, "{}", minus.text);
    assert_eq!(minus.text, "arc_radius=1mm");

    let exact = e.invoke("route.arc_radius", Params::new().text("value", "0.5"));
    assert!(!exact.is_error, "{}", exact.text);
    assert_eq!(exact.text, "arc_radius=0.5mm");
    assert_eq!(e.route_settings.arc_radius, Some(ticad_model::mm_f64(0.5)));

    let bad = e.invoke("route.arc_radius", Params::new().text("value", "-1"));
    assert!(bad.is_error);
    assert_eq!(e.route_settings.arc_radius, Some(ticad_model::mm_f64(0.5)));

    let auto = e.invoke("route.arc_radius", Params::new().text("value", "auto"));
    assert!(!auto.is_error, "{}", auto.text);
    assert_eq!(auto.text, "arc_radius=auto");
    assert_eq!(e.route_settings.arc_radius, None);
}

#[test]
fn route_optimise_runs_as_one_commit_and_matches_fresh_ratsnest() {
    let rel = "corpus/boards/kit-dev-coldfire-xilinx_5213/kit-dev-coldfire-xilinx_5213.kicad_pcb";
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src = [here.join("../..").join(rel), here.join("../../../../..").join(rel)]
        .into_iter()
        .find(|p| p.exists())
        .expect("corpus board not found");
    let dir = std::env::temp_dir().join(format!("ticad_opt_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(src.parent().unwrap()).unwrap() {
        let p = entry.unwrap().path();
        if p.is_file() {
            std::fs::copy(&p, dir.join(p.file_name().unwrap())).unwrap();
        }
    }
    let copy = dir.join(src.file_name().unwrap());
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(commands::registry()));
    e.open(&copy).unwrap();

    let history_before = e.s().unwrap().history().len();
    let unrouted_before = e.unrouted(usize::MAX).unwrap();

    let r = e.invoke("route.optimise", Params::new().text("effort", "medium"));
    assert!(!r.is_error, "{}", r.text);

    assert_eq!(
        e.s().unwrap().history().len(),
        history_before + 1,
        "route.optimise must record exactly one undoable commit"
    );

    let live_unrouted = e.unrouted(usize::MAX).unwrap();
    assert_eq!(live_unrouted, unrouted_before, "connectivity must not change");

    std::fs::write(&copy, e.s().unwrap().to_kicad_string()).unwrap();
    let mut f = Engine::new();
    f.open(&copy).unwrap();
    let fresh_unrouted = f.unrouted(usize::MAX).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(live_unrouted, fresh_unrouted);
}

#[test]
fn route_optimise_preserves_generated_tuning_patterns_on_openair_max() {
    let rel = "corpus/boards/openair-max/One-Air-Max.kicad_pcb";
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src = [here.join("../..").join(rel), here.join("../../../../..").join(rel)]
        .into_iter()
        .find(|p| p.exists())
        .expect("openair-max corpus board not found");
    let dir = std::env::temp_dir().join(format!("ticad_opt_openair_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(src.parent().unwrap()).unwrap() {
        let p = entry.unwrap().path();
        if p.is_file() {
            std::fs::copy(&p, dir.join(p.file_name().unwrap())).unwrap();
        }
    }
    let copy = dir.join(src.file_name().unwrap());
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(commands::registry()));
    e.open(&copy).unwrap();

    let gen_members = e.s().unwrap().generated_member_uuids();
    assert!(!gen_members.is_empty(), "openair-max must contain (generated ...) members");

    let tracks_before: Vec<_> = e
        .s()
        .unwrap()
        .board
        .tracks
        .iter()
        .filter(|t| gen_members.contains(&t.uuid))
        .cloned()
        .collect();
    assert!(!tracks_before.is_empty(), "openair-max must have generated member tracks");

    let r = e.invoke("route.optimise", Params::new().text("effort", "medium"));
    assert!(!r.is_error, "{}", r.text);

    let tracks_after: Vec<_> = e
        .s()
        .unwrap()
        .board
        .tracks
        .iter()
        .filter(|t| gen_members.contains(&t.uuid))
        .cloned()
        .collect();
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(tracks_after, tracks_before, "every Generated member track must remain unchanged");
}

#[test]
fn route_drag_runs_as_one_commit_and_supports_free_angle() {
    let dir = std::env::temp_dir().join(format!("ticad_cmd_drag_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    let copy = dir.join("pic_programmer.kicad_pcb");
    std::fs::copy(&src, &copy).unwrap();

    let mut e = Engine::new();
    e.set_dispatch(Arc::new(commands::registry()));
    e.open(&copy).unwrap();

    let t0 = e
        .board()
        .unwrap()
        .tracks
        .iter()
        .find(|t| !t.locked && matches!(t.geom, ticad_model::TrackGeom::Segment { .. }))
        .unwrap()
        .uuid
        .clone();
    let before_rev = e.s().unwrap().rev();
    let r = e.invoke(
        "route.drag",
        Params::new()
            .text("item", &t0)
            .text("delta", "0.05,0.05")
            .with("free", ticad_engine::command::Value::Bool(true))
            .text("mode", "ignore"),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        e.s().unwrap().rev(),
        before_rev + 1,
        "route.drag must record exactly one undoable commit"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn route_width_and_via_size_commands_validate_and_step() {
    let mut e = engine();
    // Add predefined widths and via sizes so next/previous have items to step through.
    assert!(!e.invoke("setup.sizes", Params::new().text("action", "add").text("kind", "track").text("value", "0.25mm")).is_error);
    assert!(!e.invoke("setup.sizes", Params::new().text("action", "add").text("kind", "track").text("value", "0.50mm")).is_error);
    assert!(!e.invoke("setup.sizes", Params::new().text("action", "add").text("kind", "via").text("value", "1.0/0.5mm")).is_error);
    assert!(!e.invoke("setup.sizes", Params::new().text("action", "add").text("kind", "via").text("value", "1.2/0.6mm")).is_error);

    let w_rep = e.invoke("route.width", Params::new());
    assert!(!w_rep.is_error, "{}", w_rep.text);
    assert!(w_rep.text.contains("width="), "{}", w_rep.text);

    let w_set = e.invoke("route.width", Params::new().text("value", "0.5"));
    assert!(!w_set.is_error, "{}", w_set.text);
    assert_eq!(w_set.text, "width=0.5mm (override)");

    let w_prev = e.invoke("route.width", Params::new().text("value", "previous"));
    assert!(!w_prev.is_error, "{}", w_prev.text);
    assert_eq!(w_prev.text, "width=0.4mm (override)");

    let w_bad = e.invoke("route.width", Params::new().text("value", "0.01"));
    assert!(w_bad.is_error);
    assert!(w_bad.text.contains("minimum") || w_bad.text.contains("limits"), "{}", w_bad.text);

    let w_rule = e.invoke("route.width", Params::new().text("value", "rule"));
    assert!(!w_rule.is_error, "{}", w_rule.text);
    assert!(w_rule.text.ends_with("(rule)"), "{}", w_rule.text);

    let v_rep = e.invoke("route.via_size", Params::new());
    assert!(!v_rep.is_error, "{}", v_rep.text);
    assert!(v_rep.text.contains("offered: "), "{}", v_rep.text);

    let v_set = e.invoke("route.via_size", Params::new().text("value", "1.0/0.5"));
    assert!(!v_set.is_error, "{}", v_set.text);
    assert_eq!(v_set.text, "via_size=1/0.5mm (override)");

    let v_next = e.invoke("route.via_size", Params::new().text("value", "next"));
    assert!(!v_next.is_error, "{}", v_next.text);
    assert_eq!(v_next.text, "via_size=1.2/0.6mm (override)");

    let v_bad = e.invoke("route.via_size", Params::new().text("value", "0.8/0.4"));
    assert!(v_bad.is_error);

    let v_rule = e.invoke("route.via_size", Params::new().text("value", "rule"));
    assert!(!v_rule.is_error, "{}", v_rule.text);
    assert!(v_rule.text.ends_with("(rule)"), "{}", v_rule.text);
}

// req: REQ_RTE_021
#[test]
fn req_rte_021_layer_pair_commands_toggle_via_and_survive_save_reload() {
    let dir = std::env::temp_dir().join(format!("ticad_rte_021_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());
    let copy_path = dir.join("board.kicad_pcb");
    std::fs::copy(board_path(), &copy_path).unwrap();

    let mut e = Engine::new();
    e.set_dispatch(Arc::new(commands::registry()));
    e.open(&copy_path).unwrap();

    // Without an active pair, route.via with no layer must error.
    assert!(!e.invoke("route.begin", Params::new().text("from", "U1.5").text("layer", "F.Cu")).is_error);
    assert!(!e.invoke("route.to", Params::new().text("x", "182.69").text("y", "116.84")).is_error);
    let no_pair = e.invoke("route.via", Params::new());
    assert!(no_pair.is_error, "expected error when no layer and no active pair: {}", no_pair.text);
    assert!(!e.invoke("route.abort", Params::new()).is_error);

    // Define and activate a layer pair through the commands.
    let def_r = e.invoke("route.layer_pair", Params::new().text("name", "sig").text("a", "F.Cu").text("b", "B.Cu"));
    assert!(!def_r.is_error, "{}", def_r.text);
    let use_r = e.invoke("route.use_pair", Params::new().text("name", "sig"));
    assert!(!use_r.is_error, "{}", use_r.text);

    // Toggle F.Cu -> B.Cu -> F.Cu using route.via with no layer parameter.
    assert!(!e.invoke("route.begin", Params::new().text("from", "U1.5").text("layer", "F.Cu")).is_error);
    assert!(!e.invoke("route.to", Params::new().text("x", "182.69").text("y", "116.84")).is_error);
    let v1 = e.invoke("route.via", Params::new());
    assert!(!v1.is_error, "first toggle failed: {}", v1.text);
    assert_eq!(e.route.as_ref().unwrap().layer, ticad_model::LayerId::B_CU);

    assert!(!e.invoke("route.to", Params::new().text("x", "183.69").text("y", "116.84")).is_error);
    let v2 = e.invoke("route.via", Params::new());
    assert!(!v2.is_error, "second toggle failed: {}", v2.text);
    assert_eq!(e.route.as_ref().unwrap().layer, ticad_model::LayerId::F_CU);
    assert!(!e.invoke("route.abort", Params::new()).is_error);

    // Save and reload; active pair and toggling must survive the round trip.
    e.save(Some(&copy_path)).unwrap();
    let mut e2 = Engine::new();
    e2.set_dispatch(Arc::new(commands::registry()));
    e2.open(&copy_path).unwrap();
    let pairs = &e2.board().unwrap().route_layer_pairs;
    assert_eq!(pairs.active.as_deref(), Some("sig"));
    let active = pairs.active_pair().expect("active pair after reload");
    assert_eq!((active.a, active.b), (ticad_model::LayerId::F_CU, ticad_model::LayerId::B_CU));

    assert!(!e2.invoke("route.begin", Params::new().text("from", "U1.5").text("layer", "F.Cu")).is_error);
    assert!(!e2.invoke("route.to", Params::new().text("x", "182.69").text("y", "116.84")).is_error);
    let v3 = e2.invoke("route.via", Params::new());
    assert!(!v3.is_error, "toggle after reload failed: {}", v3.text);
    assert_eq!(e2.route.as_ref().unwrap().layer, ticad_model::LayerId::B_CU);
    assert!(!e2.invoke("route.abort", Params::new()).is_error);
}

// req: REQ_RTE_027
#[test]
fn req_rte_027_command_route_selected_uses_engine_selection_in_order() {
    use ticad_model::Nm;
    const MM: Nm = 1_000_000;

    let dir = std::env::temp_dir().join(format!("ticad_rte_027_cmd_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());

    let src = r#"(kicad_pcb (version 20240108) (generator "ticad")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (footprint "Test:P" (layer "F.Cu") (at 16 15) (uuid "fp-A1")
    (property "Reference" "A1" (at 0 0 0) (layer "F.SilkS") (uuid "ref-A1"))
    (pad "1" smd rect (at 0 0) (size 0.6 0.6) (layers "F.Cu") (net 1 "N1") (uuid "pad-a1"))
  )
  (footprint "Test:P" (layer "F.Cu") (at 24 15) (uuid "fp-A2")
    (property "Reference" "A2" (at 0 0 0) (layer "F.SilkS") (uuid "ref-A2"))
    (pad "1" smd rect (at 0 0) (size 0.6 0.6) (layers "F.Cu") (net 1 "N1") (uuid "pad-a2"))
  )
  (footprint "Test:P" (layer "F.Cu") (at 20 12) (uuid "fp-B1")
    (property "Reference" "B1" (at 0 0 0) (layer "F.SilkS") (uuid "ref-B1"))
    (pad "1" smd rect (at 0 0) (size 0.6 0.6) (layers "F.Cu") (net 2 "N2") (uuid "pad-b1"))
  )
  (footprint "Test:P" (layer "F.Cu") (at 20 18) (uuid "fp-B2")
    (property "Reference" "B2" (at 0 0 0) (layer "F.SilkS") (uuid "ref-B2"))
    (pad "1" smd rect (at 0 0) (size 0.6 0.6) (layers "F.Cu") (net 2 "N2") (uuid "pad-b2"))
  )
)
"#;
    let pcb_path = dir.join("sel.kicad_pcb");
    std::fs::write(&pcb_path, src).unwrap();

    let reg = Arc::new(commands::registry());
    let mut e = Engine::new();
    e.set_dispatch(Arc::clone(&reg) as Arc<dyn ticad_engine::command::Dispatch>);
    e.open(&pcb_path).unwrap();

    // Select N1's pad first, then N2's pad; route.selected (no items arg) must route in that order.
    reg.selection().replace(["pad-a1".to_owned(), "pad-b1".to_owned()]);
    let r1 = e.invoke("route.selected", Params::new().text("on", "F.Cu"));
    assert!(!r1.is_error, "route.selected failed: {}", r1.text);
    assert!(r1.text.contains("2 routed, 0 failed, 0 ripped"), "unexpected reply: {}", r1.text);
    let b1 = e.board().unwrap();
    let n1_id = b1.net("N1").unwrap();
    let n2_id = b1.net("N2").unwrap();
    let n1_straight = b1.tracks.iter().any(|t| {
        t.net == n1_id && {
            let (p, q) = t.endpoints();
            p.y == 15 * MM && q.y == 15 * MM
        }
    });
    assert!(n1_straight, "first-selected N1 should route straight along y=15mm");
    assert!(b1.tracks.iter().filter(|t| t.net == n2_id).count() > 1, "second-selected N2 should detour");

    // Undo and reverse the selection order: now N2 must get the straight x=20mm path and N1 detours.
    assert_eq!(e.undo().unwrap(), "undone");
    reg.selection().replace(["pad-b1".to_owned(), "pad-a1".to_owned()]);
    let r2 = e.invoke("route.selected", Params::new().text("on", "F.Cu"));
    assert!(!r2.is_error, "route.selected (reversed) failed: {}", r2.text);
    let b2 = e.board().unwrap();
    let n2_straight = b2.tracks.iter().any(|t| {
        t.net == n2_id && {
            let (p, q) = t.endpoints();
            p.x == 20 * MM && q.x == 20 * MM
        }
    });
    assert!(n2_straight, "first-selected N2 should route straight along x=20mm");
    assert!(b2.tracks.iter().filter(|t| t.net == n1_id).count() > 1, "second-selected N1 should detour");
}

#[test]
fn command_route_finish_scope_parses_scopes_and_rejects_unknown_names() {
    let dir = std::env::temp_dir().join(format!("ticad_rte_153_cmd_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());

    let src = r#"(kicad_pcb (version 20240108) (generator "ticad")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (footprint "Test:P" (layer "F.Cu") (at 10 10) (uuid "fp-A1")
    (property "Reference" "A1" (at 0 0 0) (layer "F.SilkS") (uuid "ref-A1"))
    (pad "1" smd rect (at 0 0) (size 0.6 0.6) (layers "F.Cu") (net 1 "N1") (uuid "pad-a1"))
  )
  (footprint "Test:P" (layer "F.Cu") (at 18 10) (uuid "fp-A2")
    (property "Reference" "A2" (at 0 0 0) (layer "F.SilkS") (uuid "ref-A2"))
    (pad "1" smd rect (at 0 0) (size 0.6 0.6) (layers "F.Cu") (net 1 "N1") (uuid "pad-a2"))
  )
  (footprint "Test:P" (layer "F.Cu") (at 10 20) (uuid "fp-B1")
    (property "Reference" "B1" (at 0 0 0) (layer "F.SilkS") (uuid "ref-B1"))
    (pad "1" smd rect (at 0 0) (size 0.6 0.6) (layers "F.Cu") (net 2 "N2") (uuid "pad-b1"))
  )
  (footprint "Test:P" (layer "F.Cu") (at 18 20) (uuid "fp-B2")
    (property "Reference" "B2" (at 0 0 0) (layer "F.SilkS") (uuid "ref-B2"))
    (pad "1" smd rect (at 0 0) (size 0.6 0.6) (layers "F.Cu") (net 2 "N2") (uuid "pad-b2"))
  )
)
"#;
    let pcb_path = dir.join("scope.kicad_pcb");
    std::fs::write(&pcb_path, src).unwrap();

    let reg = Arc::new(commands::registry());
    let mut e = Engine::new();
    e.set_dispatch(Arc::clone(&reg) as Arc<dyn ticad_engine::command::Dispatch>);
    e.open(&pcb_path).unwrap();

    // Unknown net, net class, or component must return an error rather than "0 routed, 0 failed".
    for bad in ["net:NO_SUCH_NET", "netclass:NO_SUCH_CLASS", "component:NO_SUCH_COMP"] {
        let err = e.invoke("route.finish", Params::new().text("scope", bad));
        assert!(err.is_error, "expected error for scope={bad}, got: {}", err.text);
    }

    // Scope by net routes only N1 and leaves N2 unrouted.
    let r_net = e.invoke("route.finish", Params::new().text("on", "F.Cu").text("scope", "net:N1"));
    assert!(!r_net.is_error, "route.finish scope=net:N1 failed: {}", r_net.text);
    assert!(r_net.text.contains("1 routed, 0 failed"), "unexpected reply: {}", r_net.text);
    let b = e.board().unwrap();
    let n1 = b.net("N1").unwrap();
    let n2 = b.net("N2").unwrap();
    assert!(!b.tracks.iter().all(|t| t.net != n1), "N1 should be routed");
    assert!(b.tracks.iter().all(|t| t.net != n2), "N2 should remain unrouted");

    // Undo and scope by component:B1 routes only N2.
    assert_eq!(e.undo().unwrap(), "undone");
    let r_comp = e.invoke("route.finish", Params::new().text("on", "F.Cu").text("scope", "component:B1"));
    assert!(!r_comp.is_error, "route.finish scope=component:B1 failed: {}", r_comp.text);
    assert!(r_comp.text.contains("1 routed, 0 failed"), "unexpected reply: {}", r_comp.text);
    let b2 = e.board().unwrap();
    assert!(b2.tracks.iter().all(|t| t.net != n1), "N1 should remain unrouted");
    assert!(b2.tracks.iter().any(|t| t.net == n2), "N2 should be routed");

    // Undo and scope by area covering only y=10mm routes only N1.
    assert_eq!(e.undo().unwrap(), "undone");
    let r_area = e.invoke("route.finish", Params::new().text("on", "F.Cu").text("scope", "area:5,5,25,15"));
    assert!(!r_area.is_error, "route.finish scope=area:... failed: {}", r_area.text);
    assert!(r_area.text.contains("1 routed, 0 failed"), "unexpected reply: {}", r_area.text);

    // Undo and scope by selection using the engine selection.
    assert_eq!(e.undo().unwrap(), "undone");
    reg.selection().replace(["B1.1->B2.1".to_owned()]);
    let r_sel = e.invoke("route.finish", Params::new().text("on", "F.Cu").text("scope", "selection"));
    assert!(!r_sel.is_error, "route.finish scope=selection failed: {}", r_sel.text);
    assert!(r_sel.text.contains("1 routed, 0 failed"), "unexpected reply: {}", r_sel.text);
}
