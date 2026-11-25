//! T1.099: typed component parameters and alternate manufacturer parts.
//!
//! Saves go through the real path (`Session::save`) and a fresh load, as in T1.041. Every
//! temporary directory is removed when the test ends.

use std::path::{Path, PathBuf};
use ticad_core::session::Session;
use ticad_model::component::{self, AltPart, ParamError, ParamType, ParamValue};
use ticad_model::reflect::{Reflect, Value, ValueError};
use ticad_model::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (35 "F.Fab" user) (36 "B.Fab" user))
  (net 0 "")
  (footprint "Lib:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 20)
    (property "Reference" "R1" (at 0 -1.5) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112"))
    (property "Value" "1k" (at 0 1.5) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113"))
    (property "Maker" "ACME" (at 0 0) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111115"))
    (pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
  )
  (footprint "Lib:R" (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222221") (at 14 20)
    (property "Reference" "R2" (at 0 -1.5) (layer "F.SilkS") (uuid "22222222-2222-2222-2222-222222222222"))
    (property "Value" "2k" (at 0 1.5) (layer "F.Fab") (uuid "22222222-2222-2222-2222-222222222223"))
    (pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
  )
)
"#;

/// A temporary directory removed on drop.
struct Tmp(PathBuf);

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(name: &str) -> (Session, Tmp) {
    let d = std::env::temp_dir().join(format!("ticad-component-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let t = Tmp(d);
    std::fs::write(t.0.join("b.kicad_pcb"), BOARD).unwrap();
    (Session::open(&t.0.join("b.kicad_pcb")).unwrap(), t)
}

fn reload(s: &mut Session, t: &Tmp) -> Board {
    let p: &Path = &t.0.join("b.kicad_pcb");
    s.save(Some(p)).unwrap();
    Session::open(p).unwrap().board
}

// req: REQ_LIB_100
#[test]
fn req_lib_100_typed_component_parameters() {
    let (mut s, t) = open("100");
    let id = s.board.footprints.id_at(0).unwrap();
    let mut f = s.board.footprints[0].clone();
    component::set_param(&mut f, "Tolerance", ParamValue::Number(5.0)).unwrap();
    // A tolerance is a number with a unit: text is rejected and the stored value is unchanged.
    assert!(matches!(
        component::set_param(&mut f, "Tolerance", ParamValue::Text("5 %".into())),
        Err(ParamError::Type { .. })
    ));
    assert_eq!(component::get_param(&f, "Tolerance").unwrap(), Some(ParamValue::Number(5.0)));
    // A user-defined typed parameter: a number with the unit h.
    component::define_param(&mut f, "Lifetime", ParamType::Number { unit: "h".into() }).unwrap();
    component::set_param(&mut f, "Lifetime", ParamValue::Number(2000.5)).unwrap();
    component::set_param(&mut f, "Manufacturer", ParamValue::Text("Acme Parts".into())).unwrap();
    component::set_param(&mut f, "Manufacturer Part Number", ParamValue::Text("RC-0710".into())).unwrap();
    component::set_param(&mut f, "Rating", ParamValue::Text("0.1 W".into())).unwrap();
    component::set_param(&mut f, "Value", ParamValue::Text("10k".into())).unwrap();
    s.board.footprints.replace(id, f);
    let b = reload(&mut s, &t);
    let g = &b.footprints[0];
    // Round trip through the file keeps values and types.
    assert_eq!(component::get_param(g, "Tolerance").unwrap(), Some(ParamValue::Number(5.0)));
    assert_eq!(component::get_param(g, "Lifetime").unwrap(), Some(ParamValue::Number(2000.5)));
    assert_eq!(component::param_type(g, "Lifetime"), Some(ParamType::Number { unit: "h".into() }));
    assert_eq!(component::get_param(g, "Value").unwrap(), Some(ParamValue::Text("10k".into())));
    // The netlist-carried field appears as a text parameter.
    let maker = component::parameters(g).into_iter().find(|p| p.name == "Maker").unwrap();
    assert_eq!(maker.ty, ParamType::Text);
    assert_eq!(maker.value, Some(ParamValue::Text("ACME".into())));
    // Parameters and fields are one store: one field per parameter, not a copy.
    assert_eq!(g.fields.iter().filter(|f| f.name == "Manufacturer").count(), 1);
    // Visible to Reflect, through the same store.
    assert!(Footprint::property("Tolerance").is_some());
    assert_eq!(g.get("Tolerance").unwrap(), Value::OptFloat(Some(5.0)));
    assert_eq!(g.get("Manufacturer").unwrap(), Value::Str("Acme Parts".into()));
    let mut h = g.clone();
    assert!(matches!(h.set("Tolerance", Value::Str("5 %".into())), Err(ValueError::Type { .. })));
    h.set("Tolerance", Value::OptFloat(Some(4.7))).unwrap();
    h.set("Manufacturer", Value::Str("Other".into())).unwrap();
    assert_eq!(component::get_param(&h, "Tolerance").unwrap(), Some(ParamValue::Number(4.7)));
    assert_eq!(component::get_param(&h, "Manufacturer").unwrap(), Some(ParamValue::Text("Other".into())));
    assert_eq!(h.fields.iter().filter(|f| f.name == "Manufacturer").count(), 1);
}

// req: REQ_LIB_105
#[test]
fn req_lib_105_alternate_parts_share_footprint() {
    let (mut s, t) = open("105");
    let id = s.board.footprints.id_at(0).unwrap();
    let mut f = s.board.footprints[0].clone();
    let (pads, lib) = (f.pads.len(), f.lib_id.clone());
    assert!(component::alternates(&f).is_empty());
    component::add_alternate(&mut f, AltPart { manufacturer: "Acme".into(), manufacturer_part_number: "A-1".into() });
    component::add_alternate(&mut f, AltPart { manufacturer: "Other".into(), manufacturer_part_number: "O-2".into() });
    s.board.footprints.replace(id, f);
    let b = reload(&mut s, &t);
    let g = &b.footprints[0];
    let alts = component::alternates(g);
    assert_eq!(alts.len(), 2);
    assert_eq!(alts[1].manufacturer_part_number, "O-2");
    // The alternates add no geometry: they all use the component's footprint.
    assert_eq!(g.pads.len(), pads);
    assert_eq!(g.lib_id, lib);
    // The other component has no alternates of its own.
    assert!(component::alternates(&b.footprints[1]).is_empty());
    // Removing one renumbers the rest.
    let mut h = g.clone();
    assert!(component::remove_alternate(&mut h, 0));
    assert!(!component::remove_alternate(&mut h, 5));
    let left = component::alternates(&h);
    assert_eq!(left, vec![AltPart { manufacturer: "Other".into(), manufacturer_part_number: "O-2".into() }]);
    // Alternates are not parameters of their own and do not appear in the parameter list.
    assert!(component::parameters(&h).iter().all(|p| !p.name.starts_with("Alternate Part")));
}
