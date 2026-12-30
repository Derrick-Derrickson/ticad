//! Acceptance tests for pads, padstacks and footprints (T1.141): each property of this stage is
//! set with `object.set` through the parity kit (registry, tl and MCP must save identical boards
//! with one undo step each), then read back from the saved board with `object.get`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::board::Via;
use ticad_model::footprint::Footprint;
use ticad_model::padstack::Padstack;
use ticad_model::pad::Pad;
use ticad_model::Reflect;
use ticad_testkit::{corpus, parity};

/// The corpus board the tests change. It has the pad `U3.7` the stage names, a footprint `U3`
/// and vias.
const BOARD: &str = "interf_u";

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

/// `object.set target props` on the board, which must be refused. Returns the error text.
fn set_refused(tb: &TempBoard, target: &str, props: &str) -> String {
    let reg = Arc::new(registry());
    let mut e = open(&tb.file);
    e.set_dispatch(reg.clone());
    let reply = reg.invoke(&mut e, "object.set", Params::new().text("target", target).text("props", props));
    assert!(reply.is_error, "object.set {target} {props} should be refused, but gave: {}", reply.text);
    reply.text
}

/// The UUID of the first via of the board.
fn first_via(tb: &TempBoard) -> String {
    let e = open(&tb.file);
    let b = e.board().unwrap_or_else(|err| panic!("{}", err.0));
    b.vias.iter().next().expect("board has a via").uuid.clone()
}

fn set_undo_redo_and_reload(tb: &TempBoard, target: &str, prop: &str, value: &str, expected: &str) {
    let reg = Arc::new(registry());
    let mut e = open(&tb.file);
    e.set_dispatch(reg.clone());
    let before = get(&tb.file, target, prop);
    let reply = reg.invoke(&mut e, "object.set", Params::new().text("target", target).text("props", &format!("{prop}={value}")));
    assert!(!reply.is_error, "object.set {target} {prop}={value}: {}", reply.text);
    assert_eq!(reg.invoke(&mut e, "object.get", Params::new().text("target", target).text("prop", prop)).text, expected);
    e.undo().expect("undo");
    assert_eq!(reg.invoke(&mut e, "object.get", Params::new().text("target", target).text("prop", prop)).text, before);
    e.redo().expect("redo");
    assert_eq!(reg.invoke(&mut e, "object.get", Params::new().text("target", target).text("prop", prop)).text, expected);
    let saved = tb.dir.join("reloaded.kicad_pcb");
    e.save(Some(&saved)).expect("save");
    assert_eq!(get(&saved, target, prop), expected);
}

// req: REQ_LIB_006
#[test]
fn req_lib_006_set_anti_pad_by_command() {
    let tb = TempBoard::copy_of(BOARD);
    let via = first_via(&tb);
    assert_eq!(set_then_read(&tb, "U3.7", "Anti_Pad=F.Cu:circle:1.4mm,B.Cu:rect:1.6x1.2mm", "Anti_Pad"), "F.Cu:circle:1.4,B.Cu:rect:1.6x1.2");
    assert_eq!(set_then_read(&tb, &via, "Anti_Pad=F.Cu:roundrect:1.5x1.5:0.25", "Anti_Pad"), "F.Cu:roundrect:1.5:0.25");
    assert_eq!(set_then_read(&tb, "U3.7", "Anti_Pad=F.Cu:circle:1.4mm Anti_Pad=", "Anti_Pad"), "");
    assert!(set_refused(&tb, "U3.7", "Anti_Pad=F.Mask:circle:1.4mm").contains("Anti_Pad"));
    assert!(set_refused(&tb, "U3.7", "Anti_Pad=F.Cu:star:1.4mm").contains("Anti_Pad"));
    set_undo_redo_and_reload(&tb, "U3.7", "Anti_Pad", "F.Cu:circle:1.4mm", "F.Cu:circle:1.4");
}

// req: REQ_LIB_007
#[test]
fn req_lib_007_set_thermal_shape_by_command() {
    let tb = TempBoard::copy_of(BOARD);
    let via = first_via(&tb);
    assert_eq!(set_then_read(&tb, "U3.7", "Thermal_Shape=F.Cu:rect:1.6x1.6mm", "Thermal_Shape"), "F.Cu:rect:1.6");
    assert_eq!(set_then_read(&tb, &via, "Thermal_Shape=B.Cu:oval:1.8x1.2mm", "Thermal_Shape"), "B.Cu:oval:1.8x1.2");
    assert_eq!(set_then_read(&tb, "U3.7", "Thermal_Shape=F.Cu:rect:1.6mm Thermal_Shape=", "Thermal_Shape"), "");
    assert!(set_refused(&tb, "U3.7", "Thermal_Shape=F.SilkS:rect:1.6mm").contains("Thermal_Shape"));
    set_undo_redo_and_reload(&tb, &via, "Thermal_Shape", "B.Cu:oval:1.8x1.2mm", "B.Cu:oval:1.8x1.2");
}

// req: REQ_LIB_008
#[test]
fn req_lib_008_set_keepout_shape_by_command() {
    let tb = TempBoard::copy_of(BOARD);
    let via = first_via(&tb);
    assert_eq!(
        set_then_read(&tb, "U3.7", "Keepout_Shape=F.Cu:chamfered_rect:2x1.5mm:0.25:0.1:15", "Keepout_Shape"),
        "F.Cu:chamfered_rect:2x1.5:0.25:0.1:15"
    );
    assert_eq!(set_then_read(&tb, &via, "Keepout_Shape=F.Cu:circle:2.0mm", "Keepout_Shape"), "F.Cu:circle:2");
    // Setting one extra shape leaves the others on the same layer intact.
    assert_eq!(set_then_read(&tb, "U3.7", "Anti_Pad=F.Cu:circle:1.4mm Keepout_Shape=F.Cu:rect:2mm", "Anti_Pad"), "F.Cu:circle:1.4");
    assert!(set_refused(&tb, "U3.7", "Keepout_Shape=Edge.Cuts:circle:2mm").contains("Keepout_Shape"));
    set_undo_redo_and_reload(&tb, "U3.7", "Keepout_Shape", "F.Cu:circle:2.0mm", "F.Cu:circle:2");
}

// req: REQ_LIB_043
#[test]
fn req_lib_043_set_footprint_heights_by_command() {
    let tb = TempBoard::copy_of(BOARD);
    assert_eq!(set_then_read(&tb, "U3", "Height_Min=0.1mm Height_Max=1.5mm", "Height_Min"), "0.1");
    assert_eq!(set_then_read(&tb, "U3", "Height_Min=0.1mm Height_Max=1.5mm", "Height_Max"), "1.5");
    assert_eq!(set_then_read(&tb, "U3", "Height_Min=0.1mm Height_Max=1.5mm Height_Min=- Height_Max=-", "Height_Min"), "-");
    assert_eq!(set_then_read(&tb, "U3", "Height_Min=0.1mm Height_Max=1.5mm Height_Min=- Height_Max=-", "Height_Max"), "-");
    assert_eq!(set_then_read(&tb, "U3", "Region_Heights=body:0.1mm:1.2mm,leads:0:0.5mm", "Region_Heights"), "body:0.1:1.2,leads:0:0.5");
    assert_eq!(set_then_read(&tb, "U3", "Region_Heights=body:0.1mm:1.2mm Region_Heights=", "Region_Heights"), "");
    assert!(set_refused(&tb, "U3", "Height_Min=-1mm").contains("Height_Min"));
    assert!(set_refused(&tb, "U3", "Height_Max=-1mm").contains("Height_Max"));
    assert!(set_refused(&tb, "U3", "Region_Heights=body:1mm").contains("Region_Heights"));
    assert!(set_refused(&tb, "U3", "Region_Heights=:0:1mm").contains("Region_Heights"));
    assert!(set_refused(&tb, "U3", "Region_Heights=body:2mm:1mm").contains("Region_Heights"));
    assert!(set_refused(&tb, "U3", "Region_Heights=body:-1mm:1mm").contains("Region_Heights"));
    set_undo_redo_and_reload(&tb, "U3", "Height_Min", "0.25mm", "0.25");
    set_undo_redo_and_reload(&tb, "U3", "Height_Max", "1.8mm", "1.8");
    set_undo_redo_and_reload(&tb, "U3", "Region_Heights", "body:0.1mm:1.2mm", "body:0.1:1.2");
}

// req: REQ_LIB_005
#[test]
fn req_lib_005_set_padstack_mode_by_command() {
    let tb = TempBoard::copy_of(BOARD);
    assert_eq!(set_then_read(&tb, "U3.7", "Padstack_Mode=custom", "Padstack_Mode"), "custom");
    let via = first_via(&tb);
    assert_eq!(set_then_read(&tb, &via, "Padstack_Mode=front_inner_back", "Padstack_Mode"), "front_inner_back");
}

// req: REQ_LIB_009
#[test]
fn req_lib_009_set_pad_thermal_overrides_by_command() {
    let tb = TempBoard::copy_of(BOARD);
    let props = "Zone_Connection=thermal Thermal_Gap=0.3mm Thermal_Bridge_Width=0.25mm Thermal_Bridge_Angle=45";
    assert_eq!(set_then_read(&tb, "U3.7", props, "Zone_Connection"), "thermal");
    assert_eq!(set_then_read(&tb, "U3.7", props, "Thermal_Gap"), "0.3");
    assert_eq!(set_then_read(&tb, "U3.7", props, "Thermal_Bridge_Width"), "0.25");
    assert_eq!(set_then_read(&tb, "U3.7", props, "Thermal_Bridge_Angle"), "45");
}

// req: REQ_LIB_011
#[test]
fn req_lib_011_set_slot_and_offset_by_command() {
    let tb = TempBoard::copy_of(BOARD);
    // A slot is a hole whose two sides differ; the offset is from the copper centre. The offset is
    // given in mil to show that units are accepted (40 mil is exactly 1.016 mm).
    assert_eq!(set_then_read(&tb, "U3.7", "Drill_Size=1.2mm 0.8mm", "Drill_Size"), "1.2 0.8");
    assert_eq!(set_then_read(&tb, "U3.7", "Drill_Offset=40mil -0.2mm", "Drill_Offset"), "1.016 -0.2");
    assert_eq!(set_then_read(&tb, "U3.7", "Pad_Type=NPTH, mechanical", "Pad_Type"), "NPTH, mechanical");
}

// req: REQ_LIB_013
#[test]
fn req_lib_013_set_back_drill_by_command() {
    let tb = TempBoard::copy_of(BOARD);
    let via = first_via(&tb);
    assert_eq!(set_then_read(&tb, &via, "Backdrill_Top=stub:0.5mm,size:0.4mm", "Backdrill_Top"), "stub:0.5,size:0.4");
    assert_eq!(set_then_read(&tb, "U3.7", "Backdrill_Bottom=stub:0.8mm,size:0.5mm", "Backdrill_Bottom"), "stub:0.8,size:0.5");
    // A stop at a copper layer is named by the layer, which the command resolves to the layer's
    // identity; it reads back under the same name. The board is two-layer: a top cut stops at B.Cu
    // and a bottom cut at F.Cu, since each needs a copper layer beyond its stop to name.
    assert_eq!(set_then_read(&tb, "U3.7", "Backdrill_Top=layer:B.Cu,size:0.4mm", "Backdrill_Top"), "layer:B.Cu,size:0.4");
    assert_eq!(set_then_read(&tb, &via, "Backdrill_Bottom=layer:F.Cu,size:0.3mm", "Backdrill_Bottom"), "layer:F.Cu,size:0.3");
    // A name that is not a copper layer of the board is refused, as is a stop with no size.
    assert!(set_refused(&tb, "U3.7", "Backdrill_Top=layer:Mystery.Cu,size:0.4mm").contains("Backdrill_Top"));
    assert!(set_refused(&tb, "U3.7", "Backdrill_Top=layer:F.Mask,size:0.4mm").contains("Backdrill_Top"));
    assert!(set_refused(&tb, "U3.7", "Backdrill_Top=layer:B.Cu").contains("Backdrill_Top"));
}

// req: REQ_LIB_014
#[test]
fn req_lib_014_set_counterbore_by_command() {
    let tb = TempBoard::copy_of(BOARD);
    let via = first_via(&tb);
    assert_eq!(set_then_read(&tb, &via, "Post_Machining_Top=counterbore,size:1mm,depth:0.5mm,angle:0", "Post_Machining_Top"), "counterbore,size:1,depth:0.5,angle:0");
    assert_eq!(set_then_read(&tb, &via, "Post_Machining_Bottom=countersink,size:0.8mm,depth:0.3mm,angle:90", "Post_Machining_Bottom"), "countersink,size:0.8,depth:0.3,angle:90");
}

// req: REQ_LIB_016
#[test]
fn req_lib_016_set_pad_mask_and_paste_by_command() {
    let tb = TempBoard::copy_of(BOARD);
    let props = "Mask_Margin=0.05mm Paste_Margin=0.02mm Paste_Ratio=-0.1 Mask_Front=off Paste_Back=off";
    assert_eq!(set_then_read(&tb, "U3.7", props, "Mask_Margin"), "0.05");
    assert_eq!(set_then_read(&tb, "U3.7", props, "Paste_Margin"), "0.02");
    assert_eq!(set_then_read(&tb, "U3.7", props, "Paste_Ratio"), "-0.1");
    assert_eq!(set_then_read(&tb, "U3.7", props, "Mask_Front"), "off");
    assert_eq!(set_then_read(&tb, "U3.7", props, "Paste_Back"), "off");
}

// req: REQ_LIB_019
#[test]
fn req_lib_019_mark_test_point_by_command() {
    let tb = TempBoard::copy_of(BOARD);
    assert_eq!(set_then_read(&tb, "U3.7", "Test_Point=assembly:B.Cu", "Test_Point"), "assembly:B.Cu");
    assert_eq!(set_then_read(&tb, "U3.7", "Test_Point=assembly:B.Cu", "Fab_Property"), "test_point");
    let via = first_via(&tb);
    assert_eq!(set_then_read(&tb, &via, "Test_Point=fabrication:F.Cu", "Test_Point"), "fabrication:F.Cu");
}

// req: REQ_BRD_078
#[test]
fn req_brd_078_override_mask_per_footprint_and_pad_by_command() {
    let tb = TempBoard::copy_of(BOARD);
    let fp = "Mask_Margin=0.05mm Paste_Ratio=-0.1 Mask_Back=off";
    assert_eq!(set_then_read(&tb, "U3", fp, "Mask_Margin"), "0.05");
    assert_eq!(set_then_read(&tb, "U3", fp, "Paste_Ratio"), "-0.1");
    assert_eq!(set_then_read(&tb, "U3", "Mask_Back=off", "Mask_Back"), "off");
    assert_eq!(set_then_read(&tb, "U3.7", "Mask_Front=off Paste_Front=off", "Paste_Front"), "off");
}

// req: REQ_RTE_104
#[test]
fn req_rte_104_set_via_pad_size_per_layer_by_command() {
    let tb = TempBoard::copy_of(BOARD);
    let via = first_via(&tb);
    // The KiCad via form keeps one width per layer, so the sizes here are round.
    let props = "Padstack_Mode=custom Layer_Size=F.Cu:0.6mm,B.Cu:0.7mm";
    assert_eq!(set_then_read(&tb, &via, props, "Layer_Size"), "F.Cu:0.6,B.Cu:0.7");
    assert_eq!(set_then_read(&tb, &via, props, "Padstack_Mode"), "custom");
    // A via is round, so a size with two sides is refused rather than saved as its larger side.
    assert!(set_refused(&tb, &via, "Padstack_Mode=custom Layer_Size=F.Cu:0.6x0.4mm").contains("Layer_Size"));
    // In front_inner_back mode only F.Cu, In1.Cu and B.Cu hold a size, so In3.Cu is refused.
    assert!(set_refused(&tb, "U3.7", "Padstack_Mode=front_inner_back Layer_Size=In3.Cu:0.5mm").contains("Layer_Size"));
    assert_eq!(set_then_read(&tb, "U3.7", "Padstack_Mode=front_inner_back Layer_Size=In1.Cu:0.5mm", "Layer_Size"), "In1.Cu:0.5");
}

// The property names of every field of `Pad`, `Via`, `Padstack` and `Footprint`. Each field is
// either the property that holds it, or exempt with the reason no property does. The
// destructuring below names every field, so a new field stops this test compiling until it is
// listed here.
enum Cover {
    Prop(&'static str),
    Exempt(&'static str),
}

/// Each field of a padstack, checked against the table of its owner `T` (a pad or a via). The
/// padstack fields are shared by both, so each one has the same property name on either.
fn check_padstack<T: Reflect>(ps: &Padstack) {
    let Padstack { uuid: _, mode: _, layers: _, extra: _, back_drill: _, post_machining: _, protection: _, test_point: _, library: _, applied: _, slot: _, sizing: _ } = ps;
    let fields: &[(&str, Cover)] = &[
        ("mode", Cover::Prop("Padstack_Mode")),
        ("layers", Cover::Prop("Layer_Size")),
        ("extra", Cover::Prop("Anti_Pad")),
        ("back_drill.top", Cover::Prop("Backdrill_Top")),
        ("back_drill.bottom", Cover::Prop("Backdrill_Bottom")),
        ("library", Cover::Exempt("the name of the library padstack it came from, set by padstack.apply")),
        ("applied", Cover::Exempt("what the library definition gave, recorded by padstack.apply and padstack.update")),
        ("slot", Cover::Exempt("a via's slotted hole, set from a padstack definition by padstack.apply")),
        ("post_machining.top", Cover::Prop("Post_Machining_Top")),
        ("post_machining.bottom", Cover::Prop("Post_Machining_Bottom")),
        ("protection", Cover::Exempt("via protection is REQ_LIB_015, stage 4")),
        ("test_point", Cover::Prop("Test_Point")),
        ("sizing", Cover::Exempt("set as an expression through the dimension's own property (REQ_LIB_035)")),
        ("uuid", Cover::Exempt("the padstack's identity belongs to its owner, not set by the user")),
    ];
    assert_eq!(fields.len(), 14, "every Padstack field is listed");
    for (field, cover) in fields {
        match cover {
            Cover::Prop(p) => assert!(T::property(p).is_some(), "padstack field {field}: {} has no property {p}", std::any::type_name::<T>()),
            Cover::Exempt(why) => assert!(!why.is_empty(), "padstack field {field} is exempt without a reason"),
        }
    }
    for p in ["Thermal_Shape", "Keepout_Shape"] {
        assert!(T::property(p).is_some(), "padstack field extra: {} has no property {p}", std::any::type_name::<T>());
    }
}

#[test]
fn reflect_covers_every_pad_and_footprint_field() {
    let tb = TempBoard::copy_of(BOARD);
    let e = open(&tb.file);
    let b = e.board().unwrap_or_else(|err| panic!("{}", err.0));
    let pad: Pad = b.footprints.iter().flat_map(|f| f.pads.iter()).next().expect("a pad").clone();
    let fp: Footprint = b.footprints.iter().next().expect("a footprint").clone();
    let via: Via = b.vias.iter().next().expect("a via").clone();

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
        padstack,
        zone_connect: _,
        thermal_gap: _,
        thermal_bridge_width: _,
        thermal_bridge_angle: _,
        pin_function: _,
        pin_type: _,
        pad_to_die: _,
        pad_to_die_delay: _,
        fab_property: _,
        uuid: _,
    } = &pad;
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
        ("padstack", Cover::Exempt("its fields are checked by check_padstack")),
        ("zone_connect", Cover::Prop("Zone_Connection")),
        ("thermal_gap", Cover::Prop("Thermal_Gap")),
        ("thermal_bridge_width", Cover::Prop("Thermal_Bridge_Width")),
        ("thermal_bridge_angle", Cover::Prop("Thermal_Bridge_Angle")),
        ("pin_function", Cover::Exempt("read from the netlist, not set by the user")),
        ("pin_type", Cover::Exempt("read from the netlist, not set by the user")),
        ("pad_to_die", Cover::Exempt("its own extension property, not in this stage")),
        ("pad_to_die_delay", Cover::Exempt("a KiCad die_delay node, not in this stage")),
        ("fab_property", Cover::Prop("Fab_Property")),
        ("uuid", Cover::Prop("UUID")),
    ];
    assert_eq!(pad_fields.len(), 24, "every Pad field is listed");
    for (field, cover) in pad_fields {
        match cover {
            Cover::Prop(p) => assert!(Pad::property(p).is_some(), "Pad field {field}: no property {p}"),
            Cover::Exempt(why) => assert!(!why.is_empty(), "Pad field {field} is exempt without a reason"),
        }
    }
    check_padstack::<Pad>(padstack);

    let Via {
        pos: _,
        size: _,
        drill: _,
        layers: _,
        net: _,
        locked: _,
        unused: _,
        padstack,
        uuid: _,
        drill_info: _,
    } = &via;
    let via_fields: &[(&str, Cover)] = &[
        ("pos", Cover::Prop("Position")),
        ("size", Cover::Prop("Diameter")),
        ("drill", Cover::Prop("Drill")),
        ("layers", Cover::Prop("Start_Layer")),
        ("net", Cover::Prop("Net")),
        ("locked", Cover::Prop("Locked")),
        ("unused", Cover::Exempt("remove-unused-layers is not in this stage's requirements")),
        ("padstack", Cover::Exempt("its fields are checked by check_padstack")),
        ("uuid", Cover::Prop("UUID")),
        ("drill_info", Cover::Exempt("drill tolerance and chart symbol are not in this stage's requirements")),
    ];
    assert_eq!(via_fields.len(), 10, "every Via field is listed");
    for (field, cover) in via_fields {
        match cover {
            Cover::Prop(p) => assert!(Via::property(p).is_some(), "Via field {field}: no property {p}"),
            Cover::Exempt(why) => assert!(!why.is_empty(), "Via field {field} is exempt without a reason"),
        }
    }
    check_padstack::<Via>(padstack);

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
        embed_orientation: _,
        overrides: _,
        sheet_path: _,
        symbol_path: _,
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
        ("net_tie_groups", Cover::Prop("Net_Tie_Groups")),
        ("jumper_groups", Cover::Prop("Jumper_Groups")),
        ("attrs", Cover::Exempt("not in this stage's requirements")),
        ("description", Cover::Exempt("text field, not in this stage's requirements")),
        ("keywords", Cover::Exempt("text field, not in this stage's requirements")),
        ("datasheet", Cover::Exempt("text field, not in this stage's requirements")),
        ("fields", Cover::Exempt("field entries have their own table")),
        ("component_class", Cover::Exempt("rule scope data, not in this stage")),
        ("heights", Cover::Prop("Height_Min")),
        ("embed_orientation", Cover::Exempt("managed by component.embed")),
        ("overrides", Cover::Prop("Mask_Margin")),
        ("sheet_path", Cover::Exempt("read from the file, not set by the user")),
        ("symbol_path", Cover::Exempt("persistent schematic symbol link, managed by netlist import")),
        ("uuid", Cover::Prop("UUID")),
    ];
    assert_eq!(fp_fields.len(), 27, "every Footprint field is listed");
    for (field, cover) in fp_fields {
        match cover {
            Cover::Prop(p) => assert!(Footprint::property(p).is_some(), "Footprint field {field}: no property {p}"),
            Cover::Exempt(why) => assert!(!why.is_empty(), "Footprint field {field} is exempt without a reason"),
        }
    }
    for p in ["Height_Max", "Region_Heights"] {
        assert!(Footprint::property(p).is_some(), "Footprint field heights: no property {p}");
    }
}
