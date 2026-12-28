//! T1.045: assembly variants as sparse overlays on the base components.
//!
//! Saves go through the real path (`Session::save`) and a fresh load, as in T1.038.

use std::path::{Path, PathBuf};
use ticad_core::ops::{ItemRef, Op};
use ticad_core::session::Session;
use ticad_fab::outputs::{render_output, Kind, OutputSpec, Quote};
use ticad_model::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(footprint "Lib:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 20)
		(property "Reference" "R1" (at 0 -1.5) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112"))
		(property "Value" "10k" (at 0 1.5) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113"))
		(property "MPN" "RC0603" (at 0 0) (layer "F.Fab") (hide yes) (uuid "11111111-1111-1111-1111-111111111114"))
		(attr smd)
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	)
	(footprint "Lib:R" (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222221") (at 14 20)
		(property "Reference" "R2" (at 0 -1.5) (layer "F.SilkS") (uuid "22222222-2222-2222-2222-222222222222"))
		(property "Value" "1k" (at 0 1.5) (layer "F.Fab") (uuid "22222222-2222-2222-2222-222222222223"))
		(attr smd dnp)
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	)
)
"#;

const R1: &str = "11111111-1111-1111-1111-111111111111";
const R2: &str = "22222222-2222-2222-2222-222222222221";

/// A directory for one test's board, removed when the guard drops (also on panic).
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("ticad-variant-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
    fn board(&self) -> PathBuf {
        self.0.join("b.kicad_pcb")
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(name: &str) -> (Session, PathBuf, Tmp) {
    let dir = Tmp::new(name);
    let p = dir.board();
    std::fs::write(&p, BOARD).unwrap();
    (Session::open(&p).unwrap(), p, dir)
}

fn reload(s: &mut Session, p: &Path) -> Board {
    s.save(Some(p)).unwrap();
    Session::open(p).unwrap().board
}

// req: REQ_BRD_193
#[test]
fn req_brd_193_named_variants_set_fitted_state() {
    let (mut s, p, _dir) = open("193");
    let lite = s.board.add_variant("Lite");
    let full = s.board.add_variant("Full");
    s.board.variant_mut(&lite).unwrap().set_fitted(R1, Some(false));
    s.board.variant_mut(&full).unwrap().set_fitted(R2, Some(true));
    let b = reload(&mut s, &p);
    let names: Vec<_> = b.variants.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["Lite", "Full"]);
    // Base fitted state: R1 is fitted, R2 carries the dnp attribute.
    assert!(b.resolved(R1, None).unwrap().fitted);
    assert!(!b.resolved(R2, None).unwrap().fitted);
    // Lite removes R1 and leaves R2 at its base state; Full fits R2 and leaves R1 alone.
    assert!(!b.resolved(R1, Some(lite.as_str())).unwrap().fitted);
    assert!(!b.resolved(R2, Some(lite.as_str())).unwrap().fitted);
    assert!(b.resolved(R1, Some(full.as_str())).unwrap().fitted);
    assert!(b.resolved(R2, Some(full.as_str())).unwrap().fitted);
}

// req: REQ_BRD_194
#[test]
fn req_brd_194_variant_field_overrides() {
    let (mut s, p, _dir) = open("194");
    let v = s.board.add_variant("Lite");
    s.board.variant_mut(&v).unwrap().set_field(R1, "Value", Some("10k 1%"));
    s.board.variant_mut(&v).unwrap().set_field(R1, "MPN", Some("RC0603FR-0710KL"));
    let b = reload(&mut s, &p);
    let r = b.resolved(R1, Some(v.as_str())).unwrap();
    assert_eq!(r.fields["Value"], "10k 1%");
    assert_eq!(r.fields["MPN"], "RC0603FR-0710KL");
    // Fields that are not overridden keep the base value.
    assert_eq!(r.fields["Reference"], "R1");
    // The base board is untouched.
    assert_eq!(b.resolved(R1, None).unwrap().fields["Value"], "10k");
    assert_eq!(b.resolved(R1, None).unwrap().fields["MPN"], "RC0603");
    // Clearing an override restores the base value.
    let mut b = b;
    b.variant_mut(&v).unwrap().set_field(R1, "MPN", None);
    assert_eq!(b.resolved(R1, Some(v.as_str())).unwrap().fields["MPN"], "RC0603");
}

fn active_id(b: &Board) -> Option<String> {
    b.active_variant().map(|v| v.uuid.clone())
}

/// The BOM of `b` as its active variant reads it: one row per value, R1 then R2.
fn bom(b: &Board, skip: &[&str]) -> String {
    let spec = OutputSpec {
        file: "bom.csv".into(),
        kind: Kind::Bom,
        columns: vec![
            ("Qty".into(), "{qty}".into()),
            ("Refs".into(), "{refs}".into()),
            ("Value".into(), "{value}".into()),
            ("MPN".into(), "{field:MPN|-}".into()),
        ],
        group_by: vec!["{value}".into()],
        skip: skip.iter().map(|s| s.to_string()).collect(),
        only: vec![],
        sort: None,
        separator: ",".into(),
        quote: Quote::Needed,
        refs_separator: " ".into(),
        name: None,
        origin: None,
    };
    render_output(b, "board", &spec).unwrap().1
}

// req: REQ_BRD_195
#[test]
fn req_brd_195_active_variant_selection() {
    let (mut s, p, _dir) = open("195");
    let lite = s.board.add_variant("Lite");
    s.board.variant_mut(&lite).unwrap().set_fitted(R1, Some(false));
    s.board.variant_mut(&lite).unwrap().set_field(R1, "Value", Some("10k 1%"));
    assert!(s.board.set_active_variant(Some(lite.as_str())));
    let b = reload(&mut s, &p);
    assert_eq!(active_id(&b).as_deref(), Some(lite.as_str()));
    // Under the active variant R1 is removed and its value overridden; R2 keeps its base state.
    let r = b.resolved(R1, active_id(&b).as_deref()).unwrap();
    assert!(!r.fitted);
    assert_eq!(r.fields["Value"], "10k 1%");
    // With no variant active the same board reads as the base board.
    let mut base = b.clone();
    assert!(base.set_active_variant(None));
    assert!(base.resolved(R1, active_id(&base).as_deref()).unwrap().fitted);
    assert_eq!(base.resolved(R1, None).unwrap().fields["Value"], "10k");
    // The BOM rows differ: R1 drops out of the quantity and takes the variant's value.
    let base_bom = bom(&base, &[]);
    let lite_bom = bom(&b, &[]);
    assert_eq!(base_bom, "Qty,Refs,Value,MPN\n1,R1,10k,RC0603\n0,R2,1k,-\n");
    assert_eq!(lite_bom, "Qty,Refs,Value,MPN\n0,R1,10k 1%,RC0603\n0,R2,1k,-\n");
    assert_ne!(base_bom, lite_bom);
    // Skipping dnp follows the variant's fitted state, not the base attribute.
    assert_eq!(bom(&b, &["dnp"]), "Qty,Refs,Value,MPN\n");
    assert_eq!(bom(&base, &["dnp"]), "Qty,Refs,Value,MPN\n1,R1,10k,RC0603\n");
    // Switching the active variant changes the output and moves no geometry.
    let mut b = b;
    let before = b.footprints.clone();
    assert!(b.set_active_variant(None));
    assert!(b.active_variant().is_none());
    assert_eq!(bom(&b, &[]), base_bom);
    assert_eq!(b.footprints, before);
    assert_eq!(base.footprints, before);
    assert!(!b.set_active_variant(Some("no-such-variant")));
}

#[test]
fn variant_overlay_is_sparse_and_removed_with_its_component() {
    let (mut s, p, _dir) = open("sparse");
    let v = s.board.add_variant("Lite");
    s.board.variant_mut(&v).unwrap().set_fitted(R1, Some(false));
    s.board.variant_mut(&v).unwrap().set_fitted(R1, None);
    // Setting a value back to the base state leaves no overlay entry behind.
    assert!(s.board.variant(&v).unwrap().overlay.is_empty());
    s.board.variant_mut(&v).unwrap().set_fitted(R1, Some(false));
    let b = reload(&mut s, &p);
    assert_eq!(b.variant(&v).unwrap().overlay.len(), 1);
    // The variant holds no copy of component data.
    assert!(b.variant(&v).unwrap().overlay[R1].fields.is_empty());
}

#[test]
fn deleting_a_footprint_removes_its_overlays_and_undo_restores_them() {
    let (mut s, p, _dir) = open("delete");
    let lite = s.board.add_variant("Lite");
    let full = s.board.add_variant("Full");
    s.board.variant_mut(&lite).unwrap().set_fitted(R1, Some(false));
    s.board.variant_mut(&full).unwrap().set_field(R1, "Value", Some("1k"));
    s.board.variant_mut(&full).unwrap().set_fitted(R2, Some(true));
    let fps = s.board.footprints.clone();
    let vars = s.board.variants.clone();

    // The real deletion path: a generic Remove through the session.
    s.apply(vec![Op::Remove(ItemRef::new(ItemKind::Footprint, R1))]).unwrap();
    assert!(s.board.footprints.iter().all(|f| f.uuid != R1));
    assert!(s.board.variant(&lite).unwrap().overlay.is_empty());
    assert!(!s.board.variant(&full).unwrap().overlay.contains_key(R1));
    assert_eq!(s.board.variant(&full).unwrap().overlay.len(), 1, "R2 keeps its entry");
    // Saved: no orphan entry is written to ticad:variants.
    let b = reload(&mut s, &p);
    assert!(b.variant(&full).unwrap().overlay.keys().all(|k| k != R1));
    assert!(b.variant(&lite).unwrap().overlay.is_empty());

    // One undo puts the footprint back in its place with both of its overlay entries.
    assert!(s.undo());
    assert_eq!(s.board.footprints, fps);
    assert_eq!(s.board.variants, vars);
    assert_eq!(s.board.variant(&lite).unwrap().overlay[R1].fitted, Some(false));
    assert_eq!(s.board.variant(&full).unwrap().overlay[R1].fields["Value"], "1k");
    // And redo removes it again.
    assert!(s.redo());
    assert!(s.board.footprints.iter().all(|f| f.uuid != R1));
}
