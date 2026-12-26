//! Parametric padstack sizing through the commands (REQ_LIB_035): `object.set` and `edit.set`
//! recompute the dependent dimensions in the commit that changes the base size, and the
//! expressions stay with the board.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::ops_codec::{decode_op, encode_op};
use ticad_core::Op;
use ticad_edit::commands::registry;
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::board::{Pad, Via};
use ticad_model::layer::LayerId;
use ticad_model::padstack::Dependent;
use ticad_model::units::mm_f64;
use ticad_model::Item;
use ticad_testkit::{corpus, parity, saved_bytes};

const BOARD: &str = "interf_u";
const PAD: &str = "U3.7";

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("ticad_sizing_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).expect("temp dir");
        Tmp(dir)
    }

    fn board(&self) -> PathBuf {
        self.0.join(format!("{BOARD}.kicad_pcb"))
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn open(tmp: &Tmp) -> (Engine, Registry) {
    let mut e = Engine::new();
    e.open(&tmp.board()).expect("open board");
    (e, registry())
}

fn start() -> (Tmp, Engine, Registry) {
    let tmp = Tmp::new();
    std::fs::copy(corpus(BOARD), tmp.board()).expect("copy corpus board");
    let (e, r) = open(&tmp);
    (tmp, e, r)
}

/// Save the board over its temporary file and open it again.
fn reload(tmp: &Tmp, e: &mut Engine) -> (Engine, Registry) {
    let bytes = saved_bytes(e);
    std::fs::write(tmp.board(), bytes).expect("write board");
    open(tmp)
}

fn set(e: &mut Engine, r: &Registry, target: &str, props: &str) -> Reply {
    r.invoke(e, "object.set", Params::new().text("target", target).text("props", props))
}

fn ok(reply: Reply) {
    assert!(!reply.is_error, "{}", reply.text);
}

fn pad(e: &Engine) -> Pad {
    let f = e.board().unwrap().footprint("U3").expect("U3");
    f.pads.iter().find(|p| p.number == "7").expect("pad 7").clone()
}

fn first_via(e: &Engine) -> Via {
    e.board().unwrap().vias.iter().next().expect("a via").clone()
}

// req: REQ_LIB_035
#[test]
fn req_lib_035_object_set_size_recomputes_in_the_same_commit() {
    let (_tmp, mut e, r) = start();
    ok(set(&mut e, &r, PAD, "Size=1mm 1mm Mask_Margin=size*0.05 Anti_Pad=F.Cu:rect:size + 0.4"));
    let before = pad(&e);
    assert_eq!(before.mask_margin, Some(mm_f64(0.05)));
    assert_eq!(before.padstack.anti_pad_on(LayerId::F_CU).unwrap().size, (mm_f64(1.4), mm_f64(1.4)));

    ok(set(&mut e, &r, PAD, "Size=2mm 2mm"));
    let after = pad(&e);
    assert_eq!(after.mask_margin, Some(mm_f64(0.1)));
    assert_eq!(after.padstack.anti_pad_on(LayerId::F_CU).unwrap().size, (mm_f64(2.4), mm_f64(2.4)));
    // One undo takes back the size and everything that followed it.
    ok(r.invoke(&mut e, "edit.undo", Params::new()));
    assert_eq!(pad(&e), before);

    // A refused expression changes nothing.
    let reply = set(&mut e, &r, PAD, "Size=3mm 3mm Mask_Margin=paste Paste_Margin=mask");
    assert!(reply.is_error && reply.text.contains("cyclic"), "{}", reply.text);
    assert_eq!(pad(&e), before);
    let reply = set(&mut e, &r, PAD, "Thermal_Gap=size*size");
    assert!(reply.is_error && reply.text.contains("Thermal_Gap: cannot multiply"), "{}", reply.text);

    // The new size and the expression may come in either order; all front-ends agree.
    for props in ["Mask_Margin=size/10 Size=2mm 2mm", "Size=2mm 2mm Mask_Margin=size/10"] {
        parity(&corpus(BOARD), "object.set", Params::new().text("target", PAD).text("props", props));
        ok(set(&mut e, &r, PAD, props));
        assert_eq!(pad(&e).mask_margin, Some(mm_f64(0.2)), "{props}");
    }
}

// req: REQ_LIB_035
#[test]
fn req_lib_035_expressions_survive_save_and_load() {
    let (tmp, mut e, r) = start();
    let via = first_via(&e).uuid.clone();
    ok(set(&mut e, &r, PAD, "Size=1mm 1mm Thermal_Gap=drill/4 Anti_Pad=F.Cu:rect:size+0.4"));
    ok(set(&mut e, &r, &via, "Anti_Pad=F.Cu:circle:size+0.5"));

    // Over the wire and the journal.
    for item in [Item::Pad(pad(&e)), Item::Via(first_via(&e))] {
        let op = Op::Replace(item);
        assert_eq!(decode_op(&encode_op(&op).unwrap()).unwrap(), op);
    }

    // Through the file, then again after a change to a loaded board.
    let (mut e, r) = reload(&tmp, &mut e);
    assert_eq!(pad(&e).padstack.sizing[&Dependent::ThermalGap], "drill/4");
    assert_eq!(first_via(&e).padstack.sizing[&Dependent::AntiPad(LayerId::F_CU)], "size+0.5");
    ok(set(&mut e, &r, PAD, "Size=1.5mm 1.5mm"));
    ok(set(&mut e, &r, PAD, "Mask_Margin=size/100"));
    ok(set(&mut e, &r, &via, "Diameter=1mm"));
    let (e, _r) = reload(&tmp, &mut e);
    let p = pad(&e);
    assert_eq!(p.padstack.sizing[&Dependent::Mask], "size/100");
    assert_eq!(p.mask_margin, Some(mm_f64(0.015)));
    assert_eq!(p.padstack.anti_pad_on(LayerId::F_CU).unwrap().size, (mm_f64(1.9), mm_f64(1.9)));
    let v = first_via(&e);
    assert_eq!(v.padstack.anti_pad_on(LayerId::F_CU).unwrap().size, (mm_f64(1.5), mm_f64(1.5)));
}

// req: REQ_LIB_035
#[test]
fn req_lib_035_edit_set_and_flip_keep_expressions() {
    let (_tmp, mut e, r) = start();
    let uuid = pad(&e).uuid.clone();
    let edit = |e: &mut Engine, name: &str, value: &str| {
        ok(r.invoke(e, "edit.set", Params::new().text("name", name).text("value", value).text("items", &uuid)));
    };
    ok(set(&mut e, &r, PAD, "Size=1mm 1mm"));
    edit(&mut e, "Mask_Margin", "size*0.05");
    edit(&mut e, "Anti_Pad", "F.Cu:rect:size+0.4");
    edit(&mut e, "Size", "2mm 2mm");
    assert_eq!(pad(&e).mask_margin, Some(mm_f64(0.1)));

    // A plain number from `edit.set` is fixed too.
    edit(&mut e, "Mask_Margin", "0.07");
    edit(&mut e, "Size", "3mm 3mm");
    assert_eq!(pad(&e).mask_margin, Some(mm_f64(0.07)));

    // A flip takes the per-layer expression to the other side with its shape.
    ok(r.invoke(&mut e, "edit.flip", Params::new().text("items", "U3")));
    ok(set(&mut e, &r, PAD, "Size=1mm 1mm"));
    let p = pad(&e);
    assert_eq!(p.padstack.sizing.keys().copied().collect::<Vec<_>>(), [Dependent::AntiPad(LayerId::B_CU)]);
    assert_eq!(p.padstack.anti_pad_on(LayerId::B_CU).unwrap().size, (mm_f64(1.4), mm_f64(1.4)));
}

// req: REQ_LIB_035
#[test]
fn req_lib_035_padstack_commands_keep_and_recompute_expressions() {
    let (_tmp, mut e, r) = start();
    let run = |e: &mut Engine, id: &str, pairs: &[(&str, &str)]| {
        ok(r.invoke(e, id, pairs.iter().fold(Params::new(), |p, (k, v)| p.text(k, v))));
    };
    let via = first_via(&e).uuid.clone();
    ok(set(&mut e, &r, PAD, "Size=1mm 1mm Mask_Margin=size*0.05 Anti_Pad=F.Cu:rect:size+0.4"));
    ok(set(&mut e, &r, &via, "Anti_Pad=F.Cu:circle:size+0.5"));

    // A new size for the definition recomputes it; the pad that takes it follows.
    run(&mut e, "padstack.new", &[("name", "P"), ("from", PAD)]);
    run(&mut e, "padstack.save", &[("name", "P"), ("size", "2")]);
    ok(set(&mut e, &r, PAD, "Size=3mm 3mm Thermal_Gap=size/4"));
    run(&mut e, "padstack.apply", &[("name", "P"), ("items", PAD)]);
    let p = pad(&e);
    assert_eq!(p.size, (mm_f64(2.0), mm_f64(2.0)));
    assert_eq!(p.mask_margin, Some(mm_f64(0.1)));
    assert_eq!(p.padstack.anti_pad_on(LayerId::F_CU).unwrap().size, (mm_f64(2.4), mm_f64(2.4)));
    assert_eq!(p.padstack.sizing.keys().copied().collect::<Vec<_>>(), [Dependent::Mask, Dependent::AntiPad(LayerId::F_CU)]);

    // A number given to the definition is fixed.
    run(&mut e, "padstack.save", &[("name", "P"), ("mask_margin", "0.07")]);
    run(&mut e, "padstack.save", &[("name", "P"), ("size", "4")]);
    run(&mut e, "padstack.apply", &[("name", "P"), ("items", PAD)]);
    assert_eq!(pad(&e).mask_margin, Some(mm_f64(0.07)));
    assert_eq!(pad(&e).padstack.anti_pad_on(LayerId::F_CU).unwrap().size, (mm_f64(4.4), mm_f64(4.4)));

    // A pad on the back takes the expression to the back with its shape.
    run(&mut e, "edit.flip", &[("items", "U3")]);
    run(&mut e, "padstack.apply", &[("name", "P"), ("items", PAD)]);
    let p = pad(&e);
    assert_eq!(p.padstack.sizing.keys().copied().collect::<Vec<_>>(), [Dependent::AntiPad(LayerId::B_CU)]);
    assert_eq!(p.padstack.anti_pad_on(LayerId::B_CU).unwrap().size, (mm_f64(4.4), mm_f64(4.4)));

    // A via likewise.
    run(&mut e, "padstack.new", &[("name", "V"), ("from", &via)]);
    run(&mut e, "padstack.save", &[("name", "V"), ("size", "1.5")]);
    run(&mut e, "padstack.apply", &[("name", "V"), ("items", &via)]);
    let v = e.board().unwrap().vias.iter().find(|v| v.uuid == via).unwrap().clone();
    assert_eq!(v.size, mm_f64(1.5));
    assert_eq!(v.padstack.anti_pad_on(LayerId::F_CU).unwrap().size, (mm_f64(2.0), mm_f64(2.0)));
}
