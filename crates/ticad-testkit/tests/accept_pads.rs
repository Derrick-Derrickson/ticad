//! Acceptance tests for pads, padstacks and footprints (T1.141): each property of this stage is
//! set with `object.set` through the parity kit (registry, tl and MCP must save identical boards
//! with one undo step each), then read back from the saved board with `object.get`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::footprint::Footprint;
use ticad_model::pad::Pad;
use ticad_model::Reflect;
use ticad_testkit::{corpus, parity};

/// A copy of a corpus board in its own temporary directory, removed on drop. Tests change only
/// the copy, so a command that saved over its input could not touch the corpus.
struct TempBoard {
    dir: PathBuf,
    file: PathBuf,
}

impl TempBoard {
    fn copy_of(name: &str) -> TempBoard {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("ticad_accept_pads_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let file = dir.join(format!("{name}.kicad_pcb"));
        std::fs::copy(corpus(name), &file).expect("copy corpus board");
        TempBoard { dir, file }
    }
}

impl Drop for TempBoard {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn open(board: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(board).unwrap_or_else(|err| panic!("open {}: {}", board.display(), err.0));
    e.set_dispatch(Arc::new(registry()));
    e
}

/// `object.get target prop` on the saved board `board`.
fn get(board: &Path, target: &str, prop: &str) -> String {
    let reg = Arc::new(registry());
    let mut e = open(board);
    e.set_dispatch(reg.clone());
    let reply = reg.invoke(&mut e, "object.get", Params::new().text("target", target).text("prop", prop));
    assert!(!reply.is_error, "object.get {target} {prop}: {}", reply.text);
    reply.text
}

/// Sets `props` on `target` through all three front-ends (asserting they agree), saves the
/// result, and returns `prop` read back from the saved board.
fn set_then_read(tb: &TempBoard, target: &str, props: &str, prop: &str) -> String {
    let bytes = parity(&tb.file, "object.set", Params::new().text("target", target).text("props", props));
    let saved = tb.dir.join("saved.kicad_pcb");
    std::fs::write(&saved, &bytes).expect("write saved board");
    get(&saved, target, prop)
}

/// The UUID of the first via of the board.
fn first_via(tb: &TempBoard) -> String {
    let e = open(&tb.file);
    let b = e.board().unwrap_or_else(|err| panic!("{}", err.0));
    b.vias.iter().next().expect("board has a via").uuid.clone()
}

// req: REQ_LIB_005
#[test]
fn req_lib_005_set_padstack_mode_by_command() {
    let tb = TempBoard::copy_of("pic_programmer");
    assert_eq!(set_then_read(&tb, "U1.1", "Padstack_Mode=custom", "Padstack_Mode"), "custom");
    let via = first_via(&tb);
    assert_eq!(set_then_read(&tb, &via, "Padstack_Mode=front_inner_back", "Padstack_Mode"), "front_inner_back");
}

// req: REQ_LIB_009
#[test]
fn req_lib_009_set_pad_thermal_overrides_by_command() {
    let tb = TempBoard::copy_of("pic_programmer");
    let props = "Zone_Connection=thermal Thermal_Gap=0.3mm Thermal_Bridge_Width=0.25mm Thermal_Bridge_Angle=45";
    assert_eq!(set_then_read(&tb, "U1.1", props, "Zone_Connection"), "thermal");
    assert_eq!(set_then_read(&tb, "U1.1", props, "Thermal_Gap"), "0.3");
    assert_eq!(set_then_read(&tb, "U1.1", props, "Thermal_Bridge_Width"), "0.25");
    assert_eq!(set_then_read(&tb, "U1.1", props, "Thermal_Bridge_Angle"), "45");
}

// req: REQ_LIB_011
#[test]
fn req_lib_011_set_slot_and_offset_by_command() {
    let tb = TempBoard::copy_of("pic_programmer");
    // A slot is a hole whose two sides differ; the offset is from the copper centre. The offset is
    // given in mil to show that units are accepted (40 mil is exactly 1.016 mm).
    assert_eq!(set_then_read(&tb, "U1.1", "Drill_Size=1.2mm 0.8mm", "Drill_Size"), "1.2 0.8");
    assert_eq!(set_then_read(&tb, "U1.1", "Drill_Offset=40mil -0.2mm", "Drill_Offset"), "1.016 -0.2");
    assert_eq!(set_then_read(&tb, "U1.1", "Pad_Type=NPTH, mechanical", "Pad_Type"), "NPTH, mechanical");
}

// req: REQ_LIB_013
#[test]
fn req_lib_013_set_back_drill_by_command() {
    let tb = TempBoard::copy_of("pic_programmer");
    let via = first_via(&tb);
    assert_eq!(set_then_read(&tb, &via, "Backdrill_Top=stub:0.5mm,size:0.4mm", "Backdrill_Top"), "stub:0.5,size:0.4");
    assert_eq!(set_then_read(&tb, "U1.1", "Backdrill_Bottom=stub:0.8mm,size:0.5mm", "Backdrill_Bottom"), "stub:0.8,size:0.5");
}

// req: REQ_LIB_014
#[test]
fn req_lib_014_set_counterbore_by_command() {
    let tb = TempBoard::copy_of("pic_programmer");
    let via = first_via(&tb);
    assert_eq!(set_then_read(&tb, &via, "Post_Machining_Top=counterbore,size:1mm,depth:0.5mm,angle:0", "Post_Machining_Top"), "counterbore,size:1,depth:0.5,angle:0");
    assert_eq!(set_then_read(&tb, &via, "Post_Machining_Bottom=countersink,size:0.8mm,depth:0.3mm,angle:90", "Post_Machining_Bottom"), "countersink,size:0.8,depth:0.3,angle:90");
}

// req: REQ_LIB_016
#[test]
fn req_lib_016_set_pad_mask_and_paste_by_command() {
    let tb = TempBoard::copy_of("pic_programmer");
    let props = "Mask_Margin=0.05mm Paste_Margin=0.02mm Paste_Ratio=-0.1 Mask_Front=off Paste_Back=off";
    assert_eq!(set_then_read(&tb, "U1.1", props, "Mask_Margin"), "0.05");
    assert_eq!(set_then_read(&tb, "U1.1", props, "Paste_Margin"), "0.02");
    assert_eq!(set_then_read(&tb, "U1.1", props, "Mask_Front"), "off");
    assert_eq!(set_then_read(&tb, "U1.1", props, "Paste_Back"), "off");
}

// req: REQ_LIB_019
#[test]
fn req_lib_019_mark_test_point_by_command() {
    let tb = TempBoard::copy_of("pic_programmer");
    assert_eq!(set_then_read(&tb, "U1.1", "Test_Point=assembly:B.Cu", "Test_Point"), "assembly:B.Cu");
    assert_eq!(set_then_read(&tb, "U1.1", "Test_Point=assembly:B.Cu", "Fab_Property"), "test_point");
    let via = first_via(&tb);
    assert_eq!(set_then_read(&tb, &via, "Test_Point=fabrication:F.Cu", "Test_Point"), "fabrication:F.Cu");
}

// req: REQ_BRD_078
#[test]
fn req_brd_078_override_mask_per_footprint_and_pad_by_command() {
    let tb = TempBoard::copy_of("pic_programmer");
    assert_eq!(set_then_read(&tb, "U1", "Mask_Margin=0.05mm Paste_Ratio=-0.1 Mask_Back=off", "Mask_Margin"), "0.05");
    assert_eq!(set_then_read(&tb, "U1", "Mask_Back=off", "Mask_Back"), "off");
    assert_eq!(set_then_read(&tb, "U1.1", "Mask_Front=off Paste_Front=off", "Paste_Front"), "off");
}

// req: REQ_RTE_104
#[test]
fn req_rte_104_set_via_pad_size_per_layer_by_command() {
    let tb = TempBoard::copy_of("pic_programmer");
    let via = first_via(&tb);
    // The KiCad via form keeps one width per layer, so the sizes here are round.
    let props = "Padstack_Mode=custom Layer_Size=F.Cu:0.6mm,B.Cu:0.7mm";
    assert_eq!(set_then_read(&tb, &via, props, "Layer_Size"), "F.Cu:0.6,B.Cu:0.7");
    assert_eq!(set_then_read(&tb, &via, props, "Padstack_Mode"), "custom");
}

// The property names of every field of `Pad` and `Footprint`. Each field is either the property
// that holds it, or exempt with the reason no property does. The destructuring below names every
// field, so a new field stops this test compiling until it is listed here.
enum Cover {
    Prop(&'static str),
    Exempt(&'static str),
}

#[test]
fn reflect_covers_every_pad_and_footprint_field() {
    let tb = TempBoard::copy_of("pic_programmer");
    let e = open(&tb.file);
    let b = e.board().unwrap_or_else(|err| panic!("{}", err.0));
    let pad: Pad = b.footprints.iter().flat_map(|f| f.pads.iter()).next().expect("a pad").clone();
    let fp: Footprint = b.footprints.iter().next().expect("a footprint").clone();

    let Pad {
        number: _,
        kind: _,
        shape: _,
        pos: _,
        angle: _,
        size: _,
        drill: _,
        layers: _,
        net: _,
        clearance: _,
        mask_margin: _,
        mask_paste: _,
        unused: _,
        padstack: _,
        zone_connect: _,
        thermal_gap: _,
        thermal_bridge_width: _,
        thermal_bridge_angle: _,
        pin_function: _,
        pin_type: _,
        pad_to_die: _,
        fab_property: _,
        uuid: _,
    } = pad;
    let pad_fields: &[(&str, Cover)] = &[
        ("number", Cover::Prop("Number")),
        ("kind", Cover::Prop("Pad_Type")),
        ("shape", Cover::Exempt("the outline is geometry, not a scalar property")),
        ("pos", Cover::Prop("Position")),
        ("angle", Cover::Prop("Orientation")),
        ("size", Cover::Prop("Size")),
        ("drill", Cover::Prop("Drill_Size")),
        ("layers", Cover::Prop("Layers")),
        ("net", Cover::Prop("Net")),
        ("clearance", Cover::Prop("Clearance")),
        ("mask_margin", Cover::Prop("Mask_Margin")),
        ("mask_paste", Cover::Prop("Mask_Front")),
        ("unused", Cover::Exempt("remove-unused-layers is not in this stage's requirements")),
        ("padstack", Cover::Prop("Padstack_Mode")),
        ("zone_connect", Cover::Prop("Zone_Connection")),
        ("thermal_gap", Cover::Prop("Thermal_Gap")),
        ("thermal_bridge_width", Cover::Prop("Thermal_Bridge_Width")),
        ("thermal_bridge_angle", Cover::Prop("Thermal_Bridge_Angle")),
        ("pin_function", Cover::Exempt("read from the netlist, not set by the user")),
        ("pin_type", Cover::Exempt("read from the netlist, not set by the user")),
        ("pad_to_die", Cover::Exempt("its own extension property, not in this stage")),
        ("fab_property", Cover::Prop("Fab_Property")),
        ("uuid", Cover::Prop("UUID")),
    ];
    assert_eq!(pad_fields.len(), 23, "every Pad field is listed");
    for (field, cover) in pad_fields {
        match cover {
            Cover::Prop(p) => assert!(Pad::property(p).is_some(), "Pad field {field}: no property {p}"),
            Cover::Exempt(why) => assert!(!why.is_empty(), "Pad field {field} is exempt without a reason"),
        }
    }

    let Footprint {
        lib_id: _,
        reference: _,
        value: _,
        pos: _,
        angle: _,
        layer: _,
        locked: _,
        pads: _,
        graphics: _,
        barcodes: _,
        mask_paste: _,
        zones: _,
        private_layers: _,
        net_tie_groups: _,
        jumper_groups: _,
        attrs: _,
        description: _,
        keywords: _,
        datasheet: _,
        fields: _,
        component_class: _,
        heights: _,
        overrides: _,
        sheet_path: _,
        uuid: _,
    } = fp;
    let fp_fields: &[(&str, Cover)] = &[
        ("lib_id", Cover::Prop("Library_Id")),
        ("reference", Cover::Prop("Reference")),
        ("value", Cover::Prop("Value")),
        ("pos", Cover::Prop("Position")),
        ("angle", Cover::Prop("Orientation")),
        ("layer", Cover::Prop("Layer")),
        ("locked", Cover::Prop("Locked")),
        ("pads", Cover::Exempt("pads are objects of their own")),
        ("graphics", Cover::Exempt("graphics are objects of their own")),
        ("barcodes", Cover::Exempt("barcodes are objects of their own")),
        ("mask_paste", Cover::Prop("Mask_Front")),
        ("zones", Cover::Exempt("zones are objects of their own")),
        ("private_layers", Cover::Exempt("not in this stage's requirements")),
        ("net_tie_groups", Cover::Exempt("not in this stage's requirements")),
        ("jumper_groups", Cover::Exempt("read from the file's jumper extension")),
        ("attrs", Cover::Exempt("not in this stage's requirements")),
        ("description", Cover::Exempt("text field, not in this stage's requirements")),
        ("keywords", Cover::Exempt("text field, not in this stage's requirements")),
        ("datasheet", Cover::Exempt("text field, not in this stage's requirements")),
        ("fields", Cover::Exempt("field entries have their own table")),
        ("component_class", Cover::Exempt("rule scope data, not in this stage")),
        ("heights", Cover::Exempt("component heights are T1.099 parameters")),
        ("overrides", Cover::Prop("Mask_Margin")),
        ("sheet_path", Cover::Exempt("read from the file, not set by the user")),
        ("uuid", Cover::Prop("UUID")),
    ];
    assert_eq!(fp_fields.len(), 25, "every Footprint field is listed");
    for (field, cover) in fp_fields {
        match cover {
            Cover::Prop(p) => assert!(Footprint::property(p).is_some(), "Footprint field {field}: no property {p}"),
            Cover::Exempt(why) => assert!(!why.is_empty(), "Footprint field {field} is exempt without a reason"),
        }
    }
}
