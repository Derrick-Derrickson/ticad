//! Acceptance tests for rule areas and assembly variants by command (T1.142). Every command runs
//! through the parity kit, so the registry, tl and MCP leave the same saved board, and each test
//! then reads the saved board back to check what the command did. Boards are copies in a scratch
//! directory that the test removes; the corpus is never written.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::area::{KeepIn, ObjectKind, RoomBinding, RuleArea};
use ticad_geom::prim::P;
use ticad_geom::{ItemRef, Prim};
use ticad_model::{Board, LayerId, NetId};
use ticad_rules::{Resolver, RuleKind, Subject};
use ticad_testkit::{corpus, parity};

const MM: f64 = 1_000_000.0;

/// A scratch directory holding copies of a corpus board; removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("ticad_t142_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch directory");
        Scratch(dir)
    }

    /// A copy of the corpus board `pic_programmer` (its board and project files) in the scratch directory.
    fn board(&self) -> PathBuf {
        let src = corpus("pic_programmer");
        for ext in ["kicad_pcb", "kicad_pro"] {
            let from = src.with_extension(ext);
            if from.exists() {
                std::fs::copy(&from, self.0.join(format!("pic_programmer.{ext}"))).expect("copy corpus file");
            }
        }
        self.0.join("pic_programmer.kicad_pcb")
    }

    /// The board after `steps` are run through the registry, saved in the scratch directory.
    fn prepared(&self, steps: Vec<(&str, Params)>) -> PathBuf {
        let mut e = open(&self.board());
        for (id, p) in steps {
            let r = e.invoke(id, p);
            assert!(!r.is_error, "{id} refused: {}", r.text);
        }
        let out = self.0.join("prepared.kicad_pcb");
        e.save(Some(out.as_path())).expect("save prepared board");
        out
    }

    /// An engine opened on the saved bytes of a command run.
    fn reload(&self, bytes: &[u8]) -> Engine {
        self.reload_with_rules(bytes, "")
    }

    /// As `reload`, with the board's rules file (`.kicad_dru`, which the parity kit does not save) as `rules`.
    fn reload_with_rules(&self, bytes: &[u8], rules: &str) -> Engine {
        let p = self.0.join("reloaded.kicad_pcb");
        std::fs::write(&p, bytes).expect("write saved board");
        if !rules.is_empty() {
            std::fs::write(self.0.join("reloaded.kicad_dru"), rules).expect("write rules file");
        }
        open(&p)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(p: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(p).unwrap_or_else(|err| panic!("open {}: {}", p.display(), err.0));
    e.set_dispatch(Arc::new(ticad_edit::commands::registry()));
    e
}

/// `area.add kind layers settings`.
fn area(kind: &str, layers: &str, settings: &str) -> Params {
    Params::new().text("kind", kind).text("layers", layers).text("settings", settings)
}

/// The rule area named `name` on the board.
fn rule_area(b: &Board, name: &str) -> RuleArea {
    b.areas().into_iter().find(|a| a.name == name).unwrap_or_else(|| panic!("no rule area named {name}"))
}

// req: REQ_BRD_140
#[test]
fn req_brd_140_define_room_by_command() {
    let s = Scratch::new("140");
    let board = s.board();
    let bytes = parity(&board, "area.add", area("room", "F.Cu", "2,2 8,8 name=Analog_room class=Analog"));
    let e = s.reload(&bytes);
    let b = e.board().unwrap();
    let room = rule_area(b, "Analog_room");
    assert_eq!(room.room, Some(RoomBinding::Class("Analog".into())));
}

// req: REQ_BRD_145
#[test]
fn req_brd_145_define_keepout_object_types_by_command() {
    let s = Scratch::new("145");
    let board = s.board();
    let bytes = parity(&board, "area.add", area("keepout", "F.Cu", "2,2 8,8 name=KO tracks=no vias=no pads=yes pour=no footprints=yes"));
    let e = s.reload(&bytes);
    let ko = rule_area(e.board().unwrap(), "KO");
    assert!(ko.forbids.forbids(ObjectKind::Track), "tracks=no forbids tracks");
    assert!(ko.forbids.forbids(ObjectKind::Via), "vias=no forbids vias");
    assert!(!ko.forbids.forbids(ObjectKind::Pad), "pads=yes does not forbid pads");
    assert!(!ko.forbids.forbids(ObjectKind::Footprint), "footprints=yes does not forbid footprints");
    assert_eq!(ko.keep_in, None, "a keep-out is not a keep-in");
}

// req: REQ_BRD_146
#[test]
fn req_brd_146_define_placement_keep_in_by_command() {
    let s = Scratch::new("146");
    let board = s.board();
    let bytes = parity(&board, "area.add", area("keep-in", "F.Cu", "2,2 8,8 name=Place keep=placement"));
    let e = s.reload(&bytes);
    assert_eq!(rule_area(e.board().unwrap(), "Place").keep_in, Some(KeepIn::Placement));
}

// req: REQ_BRD_147
#[test]
fn req_brd_147_define_routing_keep_in_by_command() {
    let s = Scratch::new("147");
    let board = s.board();
    let bytes = parity(&board, "area.add", area("keep-in", "F.Cu", "2,2 8,8 name=Route keep=routing"));
    let e = s.reload(&bytes);
    assert_eq!(rule_area(e.board().unwrap(), "Route").keep_in, Some(KeepIn::Routing));
}

// req: REQ_BRD_148
#[test]
fn req_brd_148_define_height_area_by_command() {
    let s = Scratch::new("148");
    let board = s.board();
    let bytes = parity(&board, "area.add", area("height", "F.Cu", "2,2 8,8 name=Low top=,12 bottom=1,8"));
    let e = s.reload(&bytes);
    let h = rule_area(e.board().unwrap(), "Low").height.expect("a height area");
    assert_eq!(h.top.min, None, "an empty end is no limit");
    assert_eq!(h.top.max, Some(ticad_model::mm_f64(12.0)));
    assert_eq!(h.bottom.min, Some(ticad_model::mm_f64(1.0)));
    assert_eq!(h.bottom.max, Some(ticad_model::mm_f64(8.0)));
}

// req: REQ_BRD_193
#[test]
fn req_brd_193_define_variant_by_command() {
    let s = Scratch::new("193");
    let board = s.board();
    let bytes = parity(&board, "variant.add", Params::new().text("name", "Production"));
    let e = s.reload(&bytes);
    let b = e.board().unwrap();
    assert!(b.variants.iter().any(|v| v.name == "Production" && !v.active), "the variant exists and is not selected");
}

// req: REQ_BRD_193
#[test]
fn req_brd_193_set_fitted_state_by_command() {
    let s = Scratch::new("193f");
    let prepared = s.prepared(vec![("variant.add", Params::new().text("name", "A")), ("variant.add", Params::new().text("name", "B"))]);
    let uuid = open(&prepared).board().unwrap().footprint("C1").expect("C1").uuid.clone();
    let fitted = |b: &Board, variant: &str| {
        let v = if variant.is_empty() { None } else { b.variants.iter().find(|v| v.name == variant).map(|v| v.uuid.as_str()) };
        b.resolved(&uuid, v).expect("C1 resolves").fitted
    };

    // Named variant: fitted=no changes A only.
    let bytes = parity(&prepared, "variant.set", Params::new().text("component", "C1").text("setting", "fitted=no").text("variant", "A"));
    let e = s.reload(&bytes);
    let b = e.board().unwrap();
    assert!(fitted(b, "") && fitted(b, "B"), "the base board and the other variant still fit C1");
    assert!(!fitted(b, "A"), "variant A does not fit C1");

    // Active variant: with B selected, dnp (no variant= given) changes B.
    let selected = s.prepared(vec![("variant.add", Params::new().text("name", "A")), ("variant.add", Params::new().text("name", "B")), ("variant.select", Params::new().text("name", "B"))]);
    let bytes = parity(&selected, "variant.set", Params::new().text("component", "C1").text("setting", "dnp"));
    let e = s.reload(&bytes);
    let b = e.board().unwrap();
    assert!(!fitted(b, "B"), "the active variant B does not fit C1");
    assert!(fitted(b, "") && fitted(b, "A"), "the base board and variant A still fit C1");

    // fitted=base drops the override, so A fits C1 again (the base state).
    let overridden = s.0.join("overridden.kicad_pcb");
    std::fs::write(&overridden, &bytes).expect("write saved board");
    let bytes = parity(&overridden, "variant.set", Params::new().text("component", "C1").text("setting", "fitted=base").text("variant", "B"));
    let e = s.reload(&bytes);
    let b = e.board().unwrap();
    assert!(fitted(b, "B"), "fitted=base drops the override for B");
    assert!(fitted(b, "") && fitted(b, "A"), "the other boards are unchanged");
}

// req: REQ_BRD_194
#[test]
fn req_brd_194_override_field_per_variant_by_command() {
    let s = Scratch::new("194");
    let board = s.prepared(vec![("variant.add", Params::new().text("name", "A")), ("variant.select", Params::new().text("name", "A"))]);
    let bytes = parity(&board, "variant.set", Params::new().text("component", "C1").text("setting", "Value=10k"));
    let e = s.reload(&bytes);
    let b = e.board().unwrap();
    let a = b.variants.iter().find(|v| v.name == "A").expect("variant A");
    let uuid = b.footprint("C1").expect("C1").uuid.clone();
    assert_eq!(b.resolved(&uuid, Some(a.uuid.as_str())).unwrap().fields.get("Value").map(String::as_str), Some("10k"));
    assert_ne!(b.resolved(&uuid, None).unwrap().fields.get("Value").map(String::as_str), Some("10k"), "the base board keeps its value");
}

// req: REQ_BRD_195
#[test]
fn req_brd_195_select_active_variant_by_command() {
    let s = Scratch::new("195");
    let board = s.prepared(vec![("variant.add", Params::new().text("name", "A")), ("variant.add", Params::new().text("name", "B"))]);
    let before = open(&board);
    let positions: Vec<_> = before.board().unwrap().footprints.iter().map(|f| (f.reference.clone(), f.pos)).collect();
    let bytes = parity(&board, "variant.select", Params::new().text("name", "A"));
    let e = s.reload(&bytes);
    let b = e.board().unwrap();
    assert_eq!(b.active_variant().map(|v| v.name.as_str()), Some("A"));
    let after: Vec<_> = b.footprints.iter().map(|f| (f.reference.clone(), f.pos)).collect();
    assert_eq!(positions, after, "selecting a variant moves no component");
}

// req: REQ_BRD_198
#[test]
fn req_brd_198_flag_exclude_from_bom_by_command() {
    let s = Scratch::new("198");
    let board = s.board();
    let bytes = parity(&board, "object.set", Params::new().text("target", "C1").text("props", "Exclude_From_BOM=true"));
    let e = s.reload(&bytes);
    let b = e.board().unwrap();
    let f = b.footprint("C1").expect("C1");
    assert!(f.attrs.exclude_from_bom, "C1 is excluded from the BOM");
    assert!(b.resolved(&f.uuid, None).unwrap().fitted, "the fitted state is unchanged");
}

// req: REQ_BRD_199
#[test]
fn req_brd_199_flag_exclude_from_placement_by_command() {
    let s = Scratch::new("199");
    let board = s.board();
    let bytes = parity(&board, "object.set", Params::new().text("target", "C1").text("props", "Exclude_From_Pos_Files=true"));
    let e = s.reload(&bytes);
    let b = e.board().unwrap();
    let f = b.footprint("C1").expect("C1");
    assert!(f.attrs.exclude_from_pos_files, "C1 is excluded from the placement file");
    assert!(!f.attrs.exclude_from_bom, "the BOM flag is independent");
}

// req: REQ_BRD_144
#[test]
fn req_brd_144_scope_rule_to_area_by_command() {
    let s = Scratch::new("144");
    let board = s.prepared(vec![("area.add", area("room", "F.Cu", "2,2 8,8 name=Analog_room class=Analog"))]);
    // Design rules for track width, clearance and via diameter that apply only inside the room, imported as a rules file.
    let rules = s.0.join("room.kicad_dru");
    std::fs::write(
        &rules,
        "(rule room_width (condition \"A.enclosedByArea('Analog_room')\") (constraint track_width (min 0.4mm) (opt 0.5mm)))\n\
         (rule room_clearance (condition \"A.enclosedByArea('Analog_room')\") (constraint clearance (min 0.25mm)))\n\
         (rule room_via (condition \"A.enclosedByArea('Analog_room')\") (constraint via_diameter (min 0.7mm)))\n",
    )
    .expect("write rules file");
    let bytes = parity(&board, "rules.import", Params::new().text("file", rules.to_str().expect("utf-8 path")));
    let e = s.reload_with_rules(&bytes, &std::fs::read_to_string(&rules).expect("rules file"));
    let b = e.board().unwrap();
    let res = Resolver::new(b);
    let track_min = |x0: f64, y0: f64, x1: f64, y1: f64| {
        let prims = [Prim::Cap { a: P::new(x0 * MM, y0 * MM), b: P::new(x1 * MM, y1 * MM), r: 0.1 * MM }];
        let subj = Subject { item: ItemRef::Track(0), net: NetId::NONE, prims: &prims };
        res.value(b, &RuleKind::TrackWidth, subj, Some(LayerId::F_CU)).min
    };
    let clearance_min = |x0: f64, y0: f64, x1: f64, y1: f64| {
        let prims = [Prim::Cap { a: P::new(x0 * MM, y0 * MM), b: P::new(x1 * MM, y1 * MM), r: 0.1 * MM }];
        let subj = Subject { item: ItemRef::Track(0), net: NetId::NONE, prims: &prims };
        res.value(b, &RuleKind::Clearance, subj, Some(LayerId::F_CU)).min
    };
    let via_min = |x: f64, y: f64| {
        let prims = [Prim::Cap { a: P::new(x * MM, y * MM), b: P::new(x * MM, y * MM), r: 0.3 * MM }];
        let subj = Subject { item: ItemRef::Via(0), net: NetId::NONE, prims: &prims };
        res.value(b, &RuleKind::ViaDiameter, subj, None).min
    };
    assert_eq!(track_min(2.5, 3.0, 3.5, 3.0), Some(400_000), "inside the room the scoped track width applies");
    assert_ne!(track_min(10.0, 10.0, 11.0, 10.0), Some(400_000), "outside the room the scoped track width does not apply");
    assert_eq!(clearance_min(2.5, 3.0, 3.5, 3.0), Some(250_000), "inside the room the scoped clearance applies");
    assert_ne!(clearance_min(10.0, 10.0, 11.0, 10.0), Some(250_000), "outside the room the scoped clearance does not apply");
    assert_eq!(via_min(3.0, 3.0), Some(700_000), "inside the room the scoped via diameter applies");
    assert_ne!(via_min(10.0, 10.0), Some(700_000), "outside the room the scoped via diameter does not apply");
}
