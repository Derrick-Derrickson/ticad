//! T3.060: `place.alternate` makes one component an alternate of another (REQ_BRD_200).

use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::variant::resolve_footprint;

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user) (46 "B.CrtYd" user) (47 "F.CrtYd" user))
  (net 0 "")
  (footprint "R" (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000001") (at 10 10 90)
    (property "Reference" "R1" (at 0 0 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000002"))
    (pad "1" smd rect (at -1 0 90) (size 0.8 0.8) (layers "F.Cu") (uuid "00000000-0000-0000-0000-000000000003"))
    (fp_rect (start -2 -1) (end 2 1) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd") (uuid "00000000-0000-0000-0000-000000000004")))
  (footprint "R" (layer "B.Cu") (uuid "00000000-0000-0000-0000-000000000011") (at 20 20)
    (property "Reference" "R2" (at 0 0 0) (layer "B.Fab") (uuid "00000000-0000-0000-0000-000000000012"))
    (pad "1" smd rect (at -1 0) (size 0.8 0.8) (layers "B.Cu") (uuid "00000000-0000-0000-0000-000000000013"))
    (fp_rect (start -2 -1) (end 2 1) (stroke (width 0.05) (type solid)) (fill no) (layer "B.CrtYd") (uuid "00000000-0000-0000-0000-000000000014")))
)
"#;

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Whether R1 and R2 are fitted, on the base board and then in each variant.
fn fitted(e: &Engine) -> Vec<(bool, bool)> {
    let b = e.board().unwrap();
    let (r1, r2) = (b.footprint("R1").unwrap(), b.footprint("R2").unwrap());
    std::iter::once(None)
        .chain(b.variants.iter().map(Some))
        .map(|v| {
            let get = |f: &ticad_model::Footprint| resolve_footprint(f, v.and_then(|v| v.overlay.get(&f.uuid))).fitted;
            (get(r1), get(r2))
        })
        .collect()
}

fn run(reg: &Registry, e: &mut Engine, id: &str, params: &[(&str, &str)]) {
    let p = params.iter().fold(Params::new(), |p, (k, v)| p.text(k, v));
    let r = reg.invoke(e, id, p);
    assert!(!r.is_error, "{id}: {}", r.text);
}

fn open(name: &str) -> (Dir, Engine) {
    let dir = Dir(std::env::temp_dir().join(format!("ticad_t3_060_{name}_{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("a.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    (dir, e)
}

// req: REQ_BRD_200
#[test]
fn req_brd_200_place_alternate_moves_it_and_fits_exactly_one() {
    let reg = ticad_edit::commands::registry();
    let (_dir, mut e) = open("variants");

    run(&reg, &mut e, "variant.add", &[("name", "a_plain")]);
    run(&reg, &mut e, "variant.add", &[("name", "b_chosen")]);
    run(&reg, &mut e, "variant.add", &[("name", "c_without")]);
    run(&reg, &mut e, "variant.set", &[("component", "R2"), ("setting", "fitted"), ("variant", "b_chosen")]);
    run(&reg, &mut e, "variant.set", &[("component", "R1"), ("setting", "fitted=no"), ("variant", "c_without")]);
    let before = fitted(&e);
    run(&reg, &mut e, "place.alternate", &[("ref", "R2"), ("of", "R1")]);

    // Base, plain, chosen, without: exactly one of the two in each.
    let exactly_one = [(true, false), (true, false), (false, true), (false, true)];
    assert_eq!(fitted(&e), exactly_one);
    let b = e.board().unwrap();
    let (r1, r2) = (b.footprint("R1").unwrap(), b.footprint("R2").unwrap());
    assert_eq!((r2.pos, r2.angle, r2.layer), (r1.pos, r1.angle, r1.layer));
    assert_eq!(r2.pads[0].pos, r1.pads[0].pos);
    assert!(ticad_engine::courtyard_overlaps(b).is_empty(), "alternates share a courtyard");

    // One undo step puts the position and every fitted state back.
    run(&reg, &mut e, "edit.undo", &[]);
    assert_eq!(e.board().unwrap().footprint("R2").unwrap().pos, ticad_model::Point::new(20_000_000, 20_000_000));
    assert_eq!(fitted(&e), before);

    // Running it twice changes no fitted state the second time.
    run(&reg, &mut e, "place.alternate", &[("ref", "R2"), ("of", "R1")]);
    run(&reg, &mut e, "place.alternate", &[("ref", "R2"), ("of", "R1")]);
    assert_eq!(fitted(&e), exactly_one);

    let r = reg.invoke(&mut e, "place.alternate", Params::new().text("ref", "R1").text("of", "R1"));
    assert!(r.is_error, "{}", r.text);
}

// req: REQ_BRD_200
#[test]
fn req_brd_200_place_alternate_without_variants_adds_one_for_the_alternate() {
    let reg = ticad_edit::commands::registry();
    let (_dir, mut e) = open("base");
    run(&reg, &mut e, "place.alternate", &[("ref", "R2"), ("of", "R1")]);
    let names = |e: &Engine| e.board().unwrap().variants.iter().map(|v| v.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&e), ["Alternate_R2"]);
    assert_eq!(fitted(&e), [(true, false), (false, true)]);
    // The variant serves as the alternate's use from now on: no second one is added.
    run(&reg, &mut e, "place.alternate", &[("ref", "R2"), ("of", "R1")]);
    assert_eq!(names(&e), ["Alternate_R2"]);
    assert_eq!(fitted(&e), [(true, false), (false, true)]);
}

// req: REQ_BRD_200
#[test]
fn req_brd_200_place_alternate_does_not_move_a_locked_component() {
    let reg = ticad_edit::commands::registry();
    let (dir, mut e) = open("locked");
    let path = dir.0.join("a.kicad_pcb");
    std::fs::write(&path, BOARD.replace("(footprint \"R\" (layer \"B.Cu\")", "(footprint \"R\" (locked yes) (layer \"B.Cu\")")).unwrap();
    e.open(&path).unwrap();
    assert!(e.board().unwrap().footprint("R2").unwrap().locked);
    let r = reg.invoke(&mut e, "place.alternate", Params::new().text("ref", "R2").text("of", "R1"));
    assert!(r.is_error && r.text.contains("locked"), "{}", r.text);
    assert!(e.board().unwrap().variants.is_empty());
    assert_eq!(fitted(&e), [(true, true)]);
}
