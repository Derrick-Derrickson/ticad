//! Decoupling placement analysis (REQ_RUL_194, T3.112).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ticad_core::jobs::Jobs;
use ticad_core::Snapshot;
use ticad_geom::ItemRef;
use ticad_model::Board;
use ticad_signal::analysis::{spawn, Analyses, Analysis, AnalysisResult, Cell, ParamValue, Params};

/// The nets of every test board, by number.
const NETS: [&str; 6] = ["", "+3V3", "GND", "+1V8", "SIG", "+5V"];

/// A two-layer board (F.Cu, B.Cu) built from text.
#[derive(Default)]
struct Pcb(String);

/// One pad: number, offset from the footprint, net number and pin type.
type PadSpec<'a> = (&'a str, f64, f64, usize, &'a str);

impl Pcb {
    fn footprint(mut self, reference: &str, class: &str, x: f64, y: f64, pads: &[PadSpec]) -> Pcb {
        self.0 += &format!(
            "(footprint \"t:{reference}\" (layer \"F.Cu\") (at {x} {y}) (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.SilkS\"))\n"
        );
        if !class.is_empty() {
            self.0 += &format!("(component_classes (class \"{class}\"))\n");
        }
        for &(number, dx, dy, net, pin_type) in pads {
            let pin_type = if pin_type.is_empty() { String::new() } else { format!(" (pintype \"{pin_type}\")") };
            self.0 += &format!(
                "(pad \"{number}\" smd rect (at {dx} {dy}) (size 0.4 0.4) (layers \"F.Cu\") (net {net} \"{}\"){pin_type})\n",
                NETS[net]
            );
        }
        self.0 += ")\n";
        self
    }

    /// A capacitor with pad 1 on `net` at (x, y) and pad 2 on GND 1 mm below it.
    fn capacitor(self, reference: &str, x: f64, y: f64, net: usize) -> Pcb {
        self.footprint(reference, "", x, y, &[("1", 0.0, 0.0, net, "passive"), ("2", 0.0, 1.0, 2, "passive")])
    }

    fn track(mut self, a: (f64, f64), b: (f64, f64), width: f64, net: usize) -> Pcb {
        self.0 += &format!(
            "(segment (start {} {}) (end {} {}) (width {width}) (layer \"F.Cu\") (net {net}))\n",
            a.0, a.1, b.0, b.1
        );
        self
    }

    fn via(mut self, x: f64, y: f64, net: usize) -> Pcb {
        self.0 += &format!("(via (at {x} {y}) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net {net}))\n");
        self
    }

    /// A filled zone of `net` on `layer` over the whole board.
    fn plane(self, layer: &str, net: usize) -> Pcb {
        self.pour(layer, net, (0.0, 0.0), (60.0, 40.0))
    }

    /// A filled zone of `net` on `layer` over the rectangle from `a` to `b`.
    fn pour(mut self, layer: &str, net: usize, a: (f64, f64), b: (f64, f64)) -> Pcb {
        let (x0, y0, x1, y1) = (a.0, a.1, b.0, b.1);
        let pts = format!("(pts (xy {x0} {y0}) (xy {x1} {y0}) (xy {x1} {y1}) (xy {x0} {y1}))");
        self.0 += &format!(
            "(zone (net {net}) (net_name \"{}\") (layer \"{layer}\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (fill yes) (polygon {pts}) (filled_polygon (layer \"{layer}\") {pts}))\n",
            NETS[net]
        );
        self
    }

    fn load(&self) -> Board {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let nets: String = NETS.iter().enumerate().map(|(i, n)| format!("  (net {i} \"{n}\")\n")).collect();
        let text = format!(
            "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (44 \"Edge.Cuts\" user))\n{nets}{})\n",
            self.0
        );
        let dir = std::env::temp_dir().join(format!(
            "ticad-an-decoupling-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("decoupling.kicad_pcb");
        std::fs::write(&path, text).unwrap();
        let loaded = ticad_model::load(&path);
        std::fs::remove_dir_all(&dir).ok();
        loaded.unwrap().0
    }
}

fn analysis() -> Arc<dyn Analysis> {
    Analyses::builtin().get("decoupling").expect("shipped")
}

fn run_with(board: Board, set: &[(&str, ParamValue)], threads: usize) -> AnalysisResult {
    let analysis = analysis();
    let mut params = Params::defaults(&analysis.params());
    for (name, value) in set {
        assert!(params.0.insert((*name).to_owned(), value.clone()).is_some(), "{name} is not in the schema");
    }
    let snapshot = Arc::new(Snapshot::new(1, Arc::new(board)));
    spawn(&Jobs::new(threads), analysis, snapshot, params)
        .recv()
        .expect("delivered")
        .expect("no panic")
        .expect("not cancelled")
}

fn run(pcb: &Pcb) -> AnalysisResult {
    run_with(pcb.load(), &[], 2)
}

fn column(r: &AnalysisResult, name: &str) -> usize {
    r.columns.iter().position(|c| c.name == name).unwrap_or_else(|| panic!("no column {name}: {:?}", r.columns))
}

/// The cell of column `name` in the row of pin `pin`.
fn cell<'a>(r: &'a AnalysisResult, pin: &str, name: &str) -> &'a Cell {
    let row = r
        .rows
        .iter()
        .find(|row| row.cells[column(r, "pin")] == Cell::Text(pin.into()))
        .unwrap_or_else(|| panic!("no row {pin}: {}", r.to_csv()));
    &row.cells[column(r, name)]
}

fn text(r: &AnalysisResult, pin: &str, name: &str) -> String {
    match cell(r, pin, name) {
        Cell::Text(t) => t.clone(),
        Cell::Empty => String::new(),
        other => panic!("{pin} {name}: {other:?}"),
    }
}

fn num(r: &AnalysisResult, pin: &str, name: &str) -> f64 {
    match cell(r, pin, name) {
        Cell::Num(v) => *v,
        other => panic!("{pin} {name}: {other:?}\n{}", r.to_csv()),
    }
}

fn pins(r: &AnalysisResult) -> Vec<String> {
    r.rows.iter().map(|row| match &row.cells[0] {
        Cell::Text(t) => t.clone(),
        other => panic!("{other:?}"),
    }).collect()
}

const LOOP: &str = "loop inductance estimate";

/// U1 with power pins 1 (+3V3) and 2 (+1V8), ground pin 3 and signal pin 4.
fn ic(pcb: Pcb) -> Pcb {
    pcb.footprint(
        "U1",
        "",
        10.0,
        10.0,
        &[
            ("1", 0.0, 0.0, 1, "power_in"),
            ("2", 0.0, 5.0, 3, "power_in"),
            ("3", -2.0, 0.0, 2, "power_in"),
            ("4", -2.0, 5.0, 4, "output"),
        ],
    )
}

/// Capacitor `reference` `length` mm right of the pin at (10, y), routed to it, with a ground via
/// `stub` mm beyond its ground pad.
fn routed_cap(pcb: Pcb, reference: &str, y: f64, net: usize, length: f64, stub: f64, width: f64) -> Pcb {
    let x = 10.0 + length;
    pcb.capacitor(reference, x, y, net)
        .track((10.0, y), (x, y), width, net)
        .track((x, y + 1.0), (x + stub, y + 1.0), width, 2)
        .via(x + stub, y + 1.0, 2)
}

// req: REQ_RUL_194
#[test]
fn req_rul_194_each_power_pin_gets_nearest_capacitor_and_distance() {
    let pcb = ic(Pcb::default()).plane("B.Cu", 2);
    let pcb = routed_cap(pcb, "C1", 10.0, 1, 3.0, 0.8, 0.25);
    let pcb = routed_cap(pcb, "C3", 15.0, 3, 2.0, 0.6, 0.25);
    // Farther on the same net, at the end of a longer track.
    let pcb = pcb.capacitor("C2", 19.0, 10.0, 1).track((13.0, 10.0), (19.0, 10.0), 0.25, 1);
    let r = run(&pcb);

    assert_eq!(pins(&r), ["U1.1", "U1.2"], "ground and signal pins are not power pins: {}", r.to_csv());
    for (pin, net, cap, distance, stub) in [("U1.1", "+3V3", "C1", 3.0, 0.8), ("U1.2", "+1V8", "C3", 2.0, 0.6)] {
        assert_eq!(text(&r, pin, "net"), net);
        assert_eq!(text(&r, pin, "status"), "ok");
        assert_eq!(text(&r, pin, "capacitor"), cap);
        assert_eq!(text(&r, pin, "connection"), "track");
        assert_eq!(num(&r, pin, "distance"), distance, "{pin}");
        assert_eq!(num(&r, pin, "ground via"), stub, "{pin}");
        assert!(num(&r, pin, LOOP) > 0.0, "{pin}");
    }
    let l = &r.columns[column(&r, LOOP)];
    assert_eq!(l.unit.as_deref(), Some("nH"));
    assert!(r.to_csv().contains("estimate (nH)"), "labelled as an estimate");

    let overlay = r.overlay.as_ref().expect("overlay");
    assert_eq!(overlay.unit, "nH");
    assert_eq!(overlay.values.len(), 2);
    assert_eq!(overlay.values[0], (ItemRef::Pad { fp: 0, pad: 0 }, num(&r, "U1.1", LOOP)));
    // A row selects the pin and both pads of its capacitor.
    assert_eq!(
        r.rows[0].items,
        [ItemRef::Pad { fp: 0, pad: 0 }, ItemRef::Pad { fp: 1, pad: 0 }, ItemRef::Pad { fp: 1, pad: 1 }]
    );
}

// req: REQ_RUL_194
#[test]
fn req_rul_194_pin_without_capacitor_listed() {
    // +3V3: a resistor, a connector and a capacitor to +5V, none of which decouples it.
    // +1V8: a capacitor 12 mm away.
    let pcb = ic(Pcb::default())
        .footprint("R1", "", 11.0, 10.0, &[("1", 0.0, 0.0, 1, "passive"), ("2", 0.0, 1.0, 2, "passive")])
        .footprint("CN1", "", 10.0, 8.0, &[("1", 0.0, 0.0, 1, "passive"), ("2", 1.0, 0.0, 2, "passive")])
        .footprint("C7", "", 12.0, 10.0, &[("1", 0.0, 0.0, 1, "passive"), ("2", 0.0, 1.0, 5, "passive")])
        .capacitor("C1", 22.0, 15.0, 3);
    let r = run(&pcb);

    assert_eq!(text(&r, "U1.1", "status"), "no capacitor");
    assert_eq!(text(&r, "U1.1", "capacitor"), "");
    for name in ["distance", "supply via", "ground via", LOOP] {
        assert_eq!(cell(&r, "U1.1", name), &Cell::Empty, "{name}");
    }
    assert_eq!(text(&r, "U1.2", "status"), "no capacitor within max_distance");
    assert_eq!(text(&r, "U1.2", "capacitor"), "C1", "the nearest one is still named");
    assert_eq!(num(&r, "U1.2", "distance"), 12.0);

    let far = run_with(pcb.load(), &[("max_distance", ParamValue::Length(15_000_000))], 2);
    assert_eq!(text(&far, "U1.2", "status"), "ok", "the limit is a parameter");
    assert_eq!(text(&far, "U1.1", "status"), "no capacitor");
}

// req: REQ_RUL_194
#[test]
fn req_rul_194_longer_connection_gives_higher_loop_estimate() {
    let estimate = |length: f64, stub: f64, width: f64| {
        let pcb = routed_cap(ic(Pcb::default()).plane("B.Cu", 2), "C1", 10.0, 1, length, stub, width);
        num(&run(&pcb), "U1.1", LOOP)
    };
    let base = estimate(2.0, 0.6, 0.25);
    assert!(estimate(4.0, 0.6, 0.25) > base, "longer supply track");
    assert!(estimate(2.0, 2.0, 0.25) > base, "longer way to the ground via");
    assert!(estimate(2.0, 0.6, 1.0) < base, "wider tracks");
}

// req: REQ_RUL_194
#[test]
fn req_rul_194_capacitor_to_plane_distance_through_vias_and_copper() {
    // Pin and capacitor reach the +3V3 plane on B.Cu by their own vias; no track joins them.
    let pcb = ic(Pcb::default())
        .plane("B.Cu", 1)
        .capacitor("C1", 14.0, 10.0, 1)
        .track((10.0, 10.0), (10.0, 11.0), 0.25, 1)
        .via(10.0, 11.0, 1)
        .track((14.0, 10.0), (14.6, 10.0), 0.25, 1)
        .via(14.6, 10.0, 1);
    let r = run(&pcb);
    assert_eq!(text(&r, "U1.1", "connection"), "plane");
    assert_eq!(num(&r, "U1.1", "distance"), 4.0, "straight line, the plane having no routed length");
    assert_eq!(num(&r, "U1.1", "supply via"), 0.6);
    assert_eq!(cell(&r, "U1.1", "ground via"), &Cell::Empty, "no via or plane on the ground side");
    assert!(num(&r, "U1.1", LOOP) > 0.0);

    // A ground pour on the capacitor's own layer is a plane connection of no length.
    let poured = run(&pcb_with_ground_pour());
    assert_eq!(num(&poured, "U1.1", "ground via"), 0.0);
}

fn pcb_with_ground_pour() -> Pcb {
    ic(Pcb::default()).plane("F.Cu", 2).capacitor("C1", 13.0, 10.0, 1).track((10.0, 10.0), (13.0, 10.0), 0.25, 1)
}

// req: REQ_RUL_194
#[test]
fn req_rul_194_unrouted_board_estimated_from_placement() {
    let at = |x: f64| run(&ic(Pcb::default()).capacitor("C1", x, 10.0, 1));
    let (near, far) = (at(12.0), at(14.0));
    assert_eq!(text(&near, "U1.1", "connection"), "unrouted");
    assert_eq!(num(&near, "U1.1", "distance"), 2.0);
    assert!(num(&far, "U1.1", LOOP) > num(&near, "U1.1", LOOP));
}

// req: REQ_RUL_194
#[test]
fn req_rul_194_capacitors_and_scope_chosen_by_parameters() {
    let pcb = ic(Pcb::default())
        .footprint("X1", "Decap", 12.0, 10.0, &[("1", 0.0, 0.0, 1, "passive"), ("2", 0.0, 1.0, 2, "passive")])
        .capacitor("C1", 14.0, 10.0, 1)
        // No pin types: power pins are the supply-named nets of parts with three or more pads.
        .footprint("IC2", "", 30.0, 10.0, &[("1", 0.0, 0.0, 1, ""), ("2", 0.0, 1.0, 2, ""), ("3", 0.0, 2.0, 4, "")])
        .footprint("R1", "", 40.0, 10.0, &[("1", 0.0, 0.0, 1, ""), ("2", 0.0, 1.0, 4, "")]);
    let text_param = |name: &'static str, v: &str| (name, ParamValue::Text(v.into()));

    let r = run(&pcb);
    assert_eq!(pins(&r), ["U1.1", "U1.2", "IC2.1"], "{}", r.to_csv());
    assert_eq!(text(&r, "U1.1", "capacitor"), "C1", "by reference prefix");

    let by_class = run_with(pcb.load(), &[text_param("capacitor_class", "decap")], 2);
    assert_eq!(text(&by_class, "U1.1", "capacitor"), "X1", "by component class");

    let other_prefix = run_with(pcb.load(), &[text_param("capacitor_prefix", "X")], 2);
    assert_eq!(text(&other_prefix, "U1.1", "capacitor"), "X1");

    let scoped = run_with(pcb.load(), &[text_param("components", "IC*")], 2);
    assert_eq!(pins(&scoped), ["IC2.1"]);

    // With GND not named a ground net, no capacitor is between a supply and ground.
    let no_ground = run_with(pcb.load(), &[text_param("ground_nets", "EARTH")], 2);
    assert_eq!(text(&no_ground, "U1.1", "status"), "no capacitor");

    let schema = analysis().params();
    assert!(schema.iter().all(|p| !p.doc.is_empty()), "every parameter is documented");
    assert_eq!(
        schema.iter().map(|p| p.name).collect::<Vec<_>>(),
        ["components", "capacitor_prefix", "capacitor_class", "ground_nets", "max_distance"]
    );
}

#[test]
fn decoupling_identical_at_1_and_8_threads() {
    let pcb = ic(Pcb::default()).plane("B.Cu", 2);
    let pcb = routed_cap(pcb, "C1", 10.0, 1, 3.0, 0.8, 0.25);
    let pcb = routed_cap(pcb, "C3", 15.0, 3, 2.0, 0.6, 0.25);
    let one = run_with(pcb.load(), &[], 1);
    let eight = run_with(pcb.load(), &[], 8);
    assert_eq!(one.to_csv(), eight.to_csv());
    assert_eq!(one.rows, eight.rows);
    assert_eq!(one.overlay, eight.overlay);
}

// req: REQ_RUL_194
#[test]
fn req_rul_194_pads_in_one_surface_pour_estimate_grows_with_distance() {
    // +3V3 pour on F.Cu over the pin and the capacitor's supply pad; no track between them.
    let supply = |x: f64| ic(Pcb::default()).capacitor("C1", x, 10.0, 1).pour("F.Cu", 1, (9.5, 9.5), (x + 0.5, 10.5));
    // Ground joined by pour on F.Cu under both ground pads, or by a via to a plane on B.Cu.
    let by_pour = |x: f64| run(&supply(x).pour("F.Cu", 2, (7.5, 10.6), (x + 0.5, 11.5)));
    let by_via = |x: f64| {
        run(&supply(x).plane("B.Cu", 2).track((x, 11.0), (x + 0.6, 11.0), 0.25, 2).via(x + 0.6, 11.0, 2))
    };
    for (what, board) in [("pour", &by_pour as &dyn Fn(f64) -> AnalysisResult), ("via", &by_via)] {
        let (near, far) = (board(12.0), board(18.0));
        for r in [&near, &far] {
            assert_eq!(text(r, "U1.1", "connection"), "plane", "{what}");
            assert_eq!(num(r, "U1.1", "supply via"), 0.0, "{what}: the pour touches the pad");
        }
        let (l_near, l_far) = (num(&near, "U1.1", LOOP), num(&far, "U1.1", LOOP));
        assert!(l_near > 0.0 && l_far > l_near, "ground by {what}: {l_near} nH at 2 mm, {l_far} nH at 8 mm");
        let overlay = far.overlay.as_ref().expect("overlay");
        assert_eq!(overlay.values[0], (ItemRef::Pad { fp: 0, pad: 0 }, l_far));
    }
}

// req: REQ_RUL_194
#[test]
fn req_rul_194_far_pour_does_not_hide_the_near_via() {
    // +3V3 pour on B.Cu from x = `from` only. The capacitor has a via 0.6 mm above its supply pad,
    // and a track from the pad to a second via at x = `far`.
    let board = |from: f64, far: f64| {
        ic(Pcb::default())
            .plane("F.Cu", 2)
            .pour("B.Cu", 1, (from, 0.0), (60.0, 40.0))
            .capacitor("C1", 13.0, 10.0, 1)
            .track((10.0, 10.0), (13.0, 10.0), 0.25, 1)
            .track((13.0, 10.0), (13.0, 9.4), 0.25, 1)
            .via(13.0, 9.4, 1)
            .track((13.0, 10.0), (far, 10.0), 0.25, 1)
            .via(far, 10.0, 1)
    };
    let far = run(&board(40.0, 45.0));
    assert_eq!(num(&far, "U1.1", "supply via"), 0.6, "the pour is 32 mm away");
    let near = run(&board(14.0, 14.5));
    assert_eq!(num(&near, "U1.1", "supply via"), 1.5, "a pour within 2 mm of the nearest via is preferred");

    // Without a track from pin to capacitor the pour is the only way, so the estimate follows it.
    let by_plane = |far: f64| {
        let pcb = ic(Pcb::default())
            .pour("B.Cu", 1, (far - 0.5, 0.0), (60.0, 40.0))
            .pour("B.Cu", 1, (9.0, 8.0), (11.0, 12.0))
            .via(10.0, 10.0, 1)
            .capacitor("C1", 13.0, 10.0, 1)
            .track((13.0, 10.0), (13.0, 9.4), 0.25, 1)
            .via(13.0, 9.4, 1)
            .track((13.0, 10.0), (far, 10.0), 0.25, 1)
            .via(far, 10.0, 1);
        run(&pcb)
    };
    let (short, long) = (by_plane(16.0), by_plane(45.0));
    assert_eq!(text(&long, "U1.1", "connection"), "plane");
    assert_eq!(num(&long, "U1.1", "supply via"), 0.6);
    assert!(num(&long, "U1.1", LOOP) > num(&short, "U1.1", LOOP));
}

// req: REQ_RUL_194
#[test]
fn req_rul_194_unspecified_pin_types_fall_back_to_supply_nets() {
    let part = |pcb: Pcb, reference: &str, x: f64, supply: &str, other: &str| {
        pcb.footprint(
            reference,
            "",
            x,
            10.0,
            &[("1", 0.0, 0.0, 1, supply), ("2", 0.0, 1.0, 2, supply), ("3", 0.0, 2.0, 4, other), ("4", 0.0, 3.0, 5, "unspecified+no_connect")],
        )
    };
    let pcb = part(Pcb::default(), "U1", 10.0, "unspecified", "unspecified");
    // A part with a type that says something is read by its types: no power pin here.
    let pcb = part(pcb, "U2", 20.0, "unspecified", "passive").capacitor("C1", 12.0, 10.0, 1);
    let r = run(&pcb);
    assert_eq!(pins(&r), ["U1.1"], "{}", r.to_csv());
    assert_eq!(text(&r, "U1.1", "capacitor"), "C1");
}
