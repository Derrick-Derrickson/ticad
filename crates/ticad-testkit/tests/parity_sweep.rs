//! Command parity sweep (T1.147, groundwork for REQ_UI_277 and REQ_UI_278, closed in stage 5).
//!
//! Every command of the registry runs through its declared example (or the line its `CASES` entry
//! gives) on a copy of the corpus board `pic_programmer`, through the registry, through tl and
//! through the MCP server, with the parity kit of `ticad_testkit`: the saved boards, the rule
//! state, the replies (timings aside) and the undo entries must agree. A command in `EXEMPT` is not
//! run, and says why. The sweep runs once per test binary and all tests share its result.
//!
//! The sweep registry is the standard registry plus a command a test plugin registers
//! (`test.plugin_echo`), so a command that is not a core one is swept too.
//!
//! Scratch files (the board copy, the outputs the commands write, the input files) live in a temp
//! directory that a guard removes. Corpus boards are only read.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ticad_dsl::generated::{format_line, parse_line};
use ticad_edit::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_testkit::{corpus, parity_reply_run, parity_run, standard_registry};

/// The corpus board the sweep runs on: it has the parts, nets, a zone and tracks the examples name.
const BOARD: &str = "pic_programmer";

/// The stage's released command IDs, one per line (the file the lint of REQ_UI_236 reads).
const RELEASED: &str = include_str!("../../../docs/commands/released_ids.txt");

/// A command's sweep input. `pre` lines run on each front-end's engine before the command (and are
/// not measured); `line` replaces the registry example. `{DIR}` is the scratch directory, `{BOARD}`
/// the board copy and `{REPO}` the repository root.
struct Case {
    id: &'static str,
    pre: &'static [&'static str],
    line: Option<&'static str>,
}

const CASES: &[Case] = &[
    Case { id: "analysis.export", pre: &["analysis.run stub"], line: Some("analysis.export stub {DIR}/analysis.csv") },
    Case { id: "analysis.run", pre: &[], line: Some("analysis.run stub") },
    Case { id: "view.analysis_overlay", pre: &["analysis.run stub"], line: Some("view.analysis_overlay stub") },
    Case { id: "mech.release", pre: &["object.set U1 Mechanical_Owner=true"], line: None },
    Case { id: "block.save", pre: &[], line: Some("block.save Reuse:Block U1 description=\"one part\"") },
    Case { id: "board.open", pre: &[], line: Some("board.open {BOARD}") },
    Case { id: "import.board", pre: &[], line: Some("import.board {DIR}/board.tiny") },
    Case { id: "import.stack", pre: &[], line: Some("import.stack {DIR}/stack.xml") },
    Case { id: "board.save", pre: &[], line: Some("board.save {DIR}/copy.kicad_pcb") },
    Case { id: "project.open_recent", pre: &["board.save"], line: Some("project.open_recent 1") },
    Case { id: "board.save_template", pre: &[], line: Some("board.save_template {DIR}/templates/mine") },
    Case { id: "samples.open", pre: &["samples.open blinker {DIR}/samples"], line: Some("samples.open blinker {DIR}/samples") },
    Case { id: "checkpoint.diff", pre: &["checkpoint.save before_swap", "place.move U1 x=12.5 y=30 rotation=90"], line: None },
    Case { id: "checkpoint.restore", pre: &["checkpoint.save before_swap", "place.move U1 x=12.5 y=30 rotation=90"], line: None },
    Case { id: "file.history_restore", pre: &["board.save", "place.move U1 x=12.5 y=30 rotation=90"], line: Some("file.history_restore id=latest") },
    Case { id: "file.revert", pre: &["place.move U1 x=12.5 y=30 rotation=90"], line: Some("file.revert") },
    Case { id: "component.absorb", pre: &[], line: Some("component.absorb U1 {G0UUID}") },
    Case { id: "component.embed", pre: &["stack.set_copper_count 4", "object.set stack:In1.Cu cavity_height=1.5mm"], line: Some("component.embed U1 In1.Cu up") },
    Case { id: "diffpair.define", pre: &[], line: Some("diffpair.define USB /DATA-RB7 /CLOCK-RB6") },
    Case { id: "edit.delete_at", pre: &[], line: Some("edit.delete_at 110.49 121.77 layer=F.Cu") },
    Case { id: "edit.redo", pre: &["place.move U1 x=12.5 y=30 rotation=90", "edit.undo"], line: None },
    Case { id: "edit.repeat", pre: &["place.move U1 x=12.5 y=30 rotation=90"], line: None },
    Case { id: "edit.undo", pre: &["place.move U1 x=12.5 y=30 rotation=90"], line: None },
    Case { id: "export.altium", pre: &[], line: Some("export.altium {DIR}/board.PcbDoc") },
    Case { id: "export.pcad", pre: &[], line: Some("export.pcad {DIR}/board.pcb") },
    Case { id: "export.dsn", pre: &[], line: Some("export.dsn {DIR}/board.dsn") },
    Case { id: "export.idf", pre: &[], line: Some("export.idf {DIR}/board.emn") },
    Case { id: "export.ipc2581", pre: &[], line: Some("export.ipc2581 {DIR}/board.xml") },
    Case { id: "export.odb", pre: &[], line: Some("export.odb {DIR}/board.tgz") },
    Case { id: "export.ipcd356", pre: &[], line: Some("export.ipcd356 {DIR}/board.d356") },
    Case { id: "import.idf", pre: &["export.idf {DIR}/board.emn", "place.move U1 x=12.5 y=30 rotation=90"], line: Some("import.idf {DIR}/board.emn") },
    Case { id: "fab.export", pre: &[], line: Some("fab.export {DIR}/out") },
    Case { id: "padstack.delete", pre: &["padstack.new V04 kind=via size=0.45 drill=0.2"], line: Some("padstack.delete V04 permanent=true") },
    Case { id: "padstack.apply", pre: &["padstack.new V04 kind=via size=0.45 drill=0.2"], line: Some("padstack.apply V04 items={V0}") },
    Case { id: "padstack.update", pre: &["padstack.new V04 kind=via size=0.45 drill=0.2", "padstack.apply V04 items={V0}", "padstack.save V04 size=0.5"], line: Some("padstack.update") },
    Case { id: "job.add_step", pre: &["job.new release"], line: None },
    Case { id: "job.remove_step", pre: &["job.new release", "job.add_step release gerber"], line: None },
    Case { id: "job.move_step", pre: &["job.new release", "job.add_step release gerber", "job.add_step release excellon"], line: None },
    Case { id: "job.set", pre: &["job.new release", "job.add_step release excellon"], line: None },
    Case { id: "job.run", pre: &["job.new release", "job.add_step release excellon"], line: None },
    Case { id: "job.explain", pre: &["job.new release", "job.add_step release excellon"], line: None },
    Case { id: "job.import", pre: &[], line: Some("job.import {DIR}/other/release.ticad_job") },
    Case { id: "project.archive", pre: &[], line: Some("project.archive {DIR}/project.zip") },
    // Every leg unpacks the same bytes into the same directory: identical files are left alone.
    Case { id: "project.unarchive", pre: &["project.archive {DIR}/project.zip"], line: Some("project.unarchive {DIR}/project.zip {DIR}/unpacked") },
    Case { id: "panel.array", pre: &["panel.new sweep.ticad_panel"], line: Some("panel.array sweep.ticad_panel pic_programmer.kicad_pcb 1 2 spacing_x=2") },
    Case { id: "panel.add_instance", pre: &["panel.new sweep.ticad_panel"], line: Some("panel.add_instance sweep.ticad_panel pic_programmer.kicad_pcb x=300 rotation=90 mirror=true") },
    Case { id: "lib.table_edit", pre: &["lib.table_add Mine ${KIPRJMOD}/mine.pretty"], line: Some("lib.table_edit Mine enabled=false description=\"my parts\"") },
    Case { id: "lib.table_remove", pre: &["lib.table_add Mine ${KIPRJMOD}/mine.pretty"], line: Some("lib.table_remove Mine") },
    Case { id: "footprint.update", pre: &["lib.table_add footprints {DIR}/footprints.pretty"], line: Some("footprint.update library_id footprints:TO-92") },
    Case { id: "footprint.change", pre: &["lib.table_add footprints {DIR}/footprints.pretty"], line: Some("footprint.change U1 footprints:TO-92") },
    Case { id: "footprint.update_matching", pre: &["lib.table_add footprints {DIR}/footprints.pretty"], line: Some("footprint.update_matching Library_Id == 'footprints:TO-92'") },
    Case { id: "lib.pin", pre: &["lib.table_add Mine ${KIPRJMOD}/mine.pretty"], line: Some("lib.pin Mine") },
    Case { id: "lib.unpin", pre: &["lib.table_add Mine ${KIPRJMOD}/mine.pretty", "lib.pin Mine"], line: Some("lib.unpin Mine") },
    Case { id: "lib.rename", pre: &["lib.create ${KIPRJMOD}/Mine.pretty"], line: None },
    Case { id: "lib.copy", pre: &["lib.create ${KIPRJMOD}/Mine.pretty"], line: None },
    Case { id: "lib.move", pre: &["lib.create ${KIPRJMOD}/Mine.pretty"], line: None },
    Case { id: "lib.save_as", pre: &["lib.create ${KIPRJMOD}/Mine.pretty"], line: None },
    Case { id: "lib.delete", pre: &["lib.create ${KIPRJMOD}/Mine.pretty"], line: Some("lib.delete Mine permanent=true") },
    Case { id: "lib.footprint_create", pre: &["lib.create ${KIPRJMOD}/Mine.pretty"], line: None },
    Case { id: "lib.footprint_rename", pre: &["lib.create ${KIPRJMOD}/Mine.pretty", "lib.footprint_create Mine:NewPart"], line: None },
    Case { id: "lib.footprint_save_as", pre: &["lib.create ${KIPRJMOD}/Mine.pretty", "lib.footprint_create Mine:NewPart"], line: None },
    Case { id: "lib.footprint_move", pre: &["lib.create ${KIPRJMOD}/Mine.pretty", "lib.create ${KIPRJMOD}/Other.pretty", "lib.footprint_create Mine:NewPart"], line: None },
    Case { id: "lib.footprint_delete", pre: &["lib.create ${KIPRJMOD}/Mine.pretty", "lib.footprint_create Mine:NewPart"], line: Some("lib.footprint_delete Mine:NewPart permanent=true") },
    Case { id: "lib.footprint_copy", pre: &["lib.create ${KIPRJMOD}/Mine.pretty", "lib.footprint_create Mine:NewPart"], line: None },
    Case { id: "lib.footprint_cut", pre: &["lib.create ${KIPRJMOD}/Mine.pretty", "lib.footprint_create Mine:NewPart"], line: Some("lib.footprint_cut Mine:NewPart permanent=true") },
    Case { id: "lib.footprint_paste", pre: &["lib.create ${KIPRJMOD}/Mine.pretty"], line: None },
    Case { id: "lib.generate", pre: &["lib.create ${KIPRJMOD}/Mine.pretty"], line: Some("lib.generate stub pins=2 to=Mine") },
    // A named library: `all` would take in the user's global table.
    Case { id: "lib.upgrade", pre: &["lib.create ${KIPRJMOD}/Mine.pretty", "lib.footprint_create Mine:NewPart"], line: Some("lib.upgrade Mine") },
    Case { id: "lib.check", pre: &["lib.create ${KIPRJMOD}/Mine.pretty", "lib.footprint_create Mine:NewPart"], line: Some("lib.check Mine") },
    Case { id: "lib.report", pre: &["lib.create ${KIPRJMOD}/Mine.pretty", "lib.footprint_create Mine:NewPart"], line: Some("lib.report Mine") },
    Case { id: "lib.import_package", pre: &["lib.create ${KIPRJMOD}/Mine.pretty"], line: Some("lib.import_package {REPO}/crates/ticad-lib/tests/data/package.zip to=Mine") },
    Case { id: "git.log", pre: &["git.init"], line: Some("git.log") },
    Case { id: "git.stage", pre: &["git.init"], line: Some("git.stage .") },
    Case { id: "git.status", pre: &["git.init"], line: Some("git.status") },
    Case { id: "git.unstage", pre: &["git.init", "git.stage ."], line: Some("git.unstage .") },
    Case { id: "lib.import", pre: &[], line: Some("lib.import {DIR}/vendor.lbr to=${KIPRJMOD}/Vendor.pretty") },
    Case { id: "fab.preset_load", pre: &["fab.preset_save my_preset"], line: Some("fab.preset_load my_preset") },
    Case { id: "find.next", pre: &["object.add footprint Reference=FIND_T1 Value=FIND_OLD", "find.text FIND_OLD in=values"], line: None },
    Case { id: "find.previous", pre: &["object.add footprint Reference=FIND_T1 Value=FIND_OLD", "find.text FIND_OLD in=values"], line: None },
    Case { id: "find.replace", pre: &["object.add footprint Reference=FIND_T1 Value=FIND_OLD", "find.text FIND_OLD in=values"], line: Some("find.replace FIND_NEW") },
    Case { id: "find.replace_all", pre: &["object.add footprint Reference=FIND_T1 Value=FIND_OLD", "find.text FIND_OLD in=values"], line: Some("find.replace_all FIND_NEW") },
    Case { id: "grid.edit", pre: &["grid.add fine 0.1 0.2"], line: None },
    Case { id: "grid.fast1", pre: &["grid.add fine 0.1 0.2"], line: Some("grid.fast1 fine") },
    Case { id: "grid.fast2", pre: &["grid.add fine 0.1 0.2"], line: Some("grid.fast2 fine") },
    Case { id: "grid.move", pre: &["grid.add fine 0.1 0.2"], line: None },
    Case { id: "grid.next", pre: &["grid.add fine 0.1 0.2"], line: Some("grid.next") },
    Case { id: "grid.origin_reset", pre: &["grid.origin_set 10 20"], line: None },
    Case { id: "grid.override", pre: &["grid.add fine 0.1 0.2"], line: None },
    Case { id: "grid.prev", pre: &["grid.add fine 0.1 0.2"], line: Some("grid.prev") },
    Case { id: "grid.remove", pre: &["grid.add fine 0.1 0.2"], line: None },
    Case { id: "grid.set", pre: &["grid.add fine 0.1 0.2"], line: None },
    Case { id: "guide.delete", pre: &["guide.add g1 horizontal 0 10"], line: None },
    Case { id: "guide.move", pre: &["guide.add g1 horizontal 0 10"], line: None },
    Case { id: "guide.rename", pre: &["guide.add g1 horizontal 0 10"], line: None },
    Case { id: "snap_point.delete", pre: &["snap_point.add P1 10 20"], line: None },
    Case { id: "snap_point.move", pre: &["snap_point.add P1 10 20"], line: None },
    Case { id: "snap_point.rename", pre: &["snap_point.add P1 10 20"], line: None },
    Case { id: "group.add", pre: &["group.create pair {U1UUID} {R3UUID}"], line: Some("group.add pair {C9UUID}") },
    Case { id: "group.create", pre: &[], line: Some("group.create pair {U1UUID} {R3UUID}") },
    Case { id: "group.dissolve", pre: &["group.create pair {U1UUID} {R3UUID}"], line: None },
    Case { id: "group.enter", pre: &["group.create pair {U1UUID} {R3UUID}"], line: None },
    Case { id: "group.leave", pre: &["group.create pair {U1UUID} {R3UUID}", "group.enter pair"], line: None },
    Case { id: "group.move", pre: &["group.create pair {U1UUID} {R3UUID}"], line: None },
    Case { id: "group.remove", pre: &["group.create pair {U1UUID} {R3UUID}"], line: Some("group.remove pair {R3UUID}") },
    Case { id: "history.jump", pre: &["place.move U1 x=12.5 y=30 rotation=90"], line: Some("history.jump 1") },
    Case { id: "keys.export", pre: &["keys.bind command=view.toggle_units key=Q"], line: Some("keys.export {DIR}/keys.keymap") },
    Case { id: "keys.import", pre: &["keys.bind command=view.toggle_units key=Q", "keys.export {DIR}/keys.keymap"], line: Some("keys.import {DIR}/keys.keymap") },
    Case { id: "keys.list", pre: &["keys.bind command=view.toggle_units key=Q"], line: Some("keys.list {DIR}/keys.html") },
    Case { id: "keys.unbind", pre: &["keys.bind command=view.toggle_units key=Q"], line: None },
    Case { id: "netgroup.define", pre: &[], line: Some("netgroup.define DDR_DQ /DATA-RB7,/CLOCK-RB6") },
    Case { id: "net.report", pre: &[], line: Some("net.report {DIR}/net_report.csv") },
    Case { id: "netlist.apply", pre: &["netlist.plan {DIR}/board.net"], line: None },
    Case { id: "netlist.export", pre: &[], line: Some("netlist.export {DIR}/exported.net") },
    Case { id: "netlist.import", pre: &[], line: Some("netlist.import {DIR}/board.net") },
    Case { id: "netlist.plan", pre: &[], line: Some("netlist.plan {DIR}/board.net") },
    Case { id: "netlist.rule_diff", pre: &[], line: Some("netlist.rule_diff {DIR}/board.net") },
    Case { id: "object.remove", pre: &[], line: Some("object.remove {C9UUID}") },
    Case { id: "object.set", pre: &[], line: Some("object.set U1.7 Number=A1 Size=0.5mm 0.6mm") },
    Case { id: "pinpair.define", pre: &[], line: Some("pinpair.define clk_pads {NP} {P0} {P1}") },
    Case { id: "query.delete", pre: &["query.save my_tracks \"Type == 'Track'\""], line: None },
    Case { id: "query.run", pre: &["query.save my_tracks \"Type == 'Track'\""], line: None },
    Case { id: "place.find", pre: &[], line: Some("place.find U1 x=25 y=25") },
    Case { id: "place.fiducial", pre: &[], line: Some("place.fiducial kind=global x=10 y=10") },
    Case { id: "place.flip", pre: &[], line: Some("place.flip U1 axis=left-right") },
    Case { id: "place.pick", pre: &["object.add footprint \"Reference=UP1 Position=500mm 500mm\""], line: Some("place.pick UP1 x=25 y=25") },
    Case { id: "place.table", pre: &[], line: Some("place.table {DIR}/positions.csv") },
    Case { id: "place.wire_bond", pre: &["object.set J1.1 Net=GND"], line: Some("place.wire_bond U1:1 J1:1 0.025mm gold standard:0.15mm") },
    Case { id: "edit.wire_bond", pre: &["object.set J1.1 Net=GND", "place.wire_bond U1:1 J1:1"], line: Some("edit.wire_bond 0 diameter=0.03mm material=copper") },
    Case { id: "region.bend_line", pre: &["region.add flex_tail flex 10,10,40,30"], line: None },
    Case { id: "reuse.append", pre: &[], line: Some("reuse.append {DIR}/module.kicad_pcb 200,200") },
    Case { id: "reuse.copy_pattern", pre: &["object.add footprint Reference=RP_A1", "object.add footprint Reference=RP_A2", "object.add footprint Reference=RP_B1", "object.add footprint Reference=RP_B2", "edit.move 10,10 items=RP_A1", "edit.move 15,10 items=RP_A2", "edit.move 30,30 items=RP_B1", "edit.move 50,40 items=RP_B2"], line: Some("reuse.copy_pattern RP_A1,RP_A2 RP_B1,RP_B2 RP_A1 map=RP_A1:RP_B1,RP_A2:RP_B2") },
    Case { id: "reuse.replicate_placement", pre: &["object.add footprint Reference=RP_A1", "object.add footprint Reference=RP_A2", "object.add footprint Reference=RP_B1", "object.add footprint Reference=RP_B2", "edit.move 10,10 items=RP_A1", "edit.move 15,10 items=RP_A2", "edit.move 30,30 items=RP_B1", "edit.move 50,40 items=RP_B2", "select.set RP_A1 RP_A2"], line: Some("reuse.replicate_placement selection RP_A1 targets=RP_B1,RP_B2 map=RP_A1:RP_B1,RP_A2:RP_B2") },
    Case { id: "reuse.replicate_routing", pre: &["object.add track \"{TWIN_TRACK}\"", "select.set {TWIN_A}"], line: Some("reuse.replicate_routing selection {TWIN_A} targets={TWIN_B}") },
    Case { id: "room.move", pre: &["area.add room F.Cu 2,2 8,8 name=RF class=Analog"], line: Some("room.move RF 5,10") },
    Case { id: "text.move", pre: &[], line: Some("text.move U1 reference +2,-3") },
    Case { id: "text.rotate", pre: &[], line: Some("text.rotate U1 reference 90") },
    Case { id: "text.resize", pre: &[], line: Some("text.resize U1 reference 1.5mm") },
    Case { id: "text.show", pre: &["text.hide U1 reference"], line: Some("text.show U1 reference") },
    Case { id: "text.hide", pre: &[], line: Some("text.hide U1 value") },
    Case { id: "text.reset", pre: &["text.move U1 reference +2,-3"], line: Some("text.reset U1 reference") },
    Case { id: "via.stitch_edit", pre: &["via.stitch board GND 2.5mm"], line: Some("via.stitch_edit stitch_GND_1 pitch=3.0mm") },
    Case { id: "via.stitch_remove", pre: &["via.stitch board GND 2.5mm"], line: Some("via.stitch_remove stitch_GND_1") },
    Case { id: "via.structure_define", pre: &["select.set {V0}"], line: Some("via.structure_define HS_VIA") },
    Case { id: "text.assembly", pre: &[], line: Some("text.assembly U1") },
    Case { id: "route.auto", pre: &["route.begin {P0} layer=F.Cu width=0.25"], line: Some("route.auto {P1}") },
    Case { id: "route.auto_discard", pre: &["route.unroute board", "route.auto scope=connection:{P0}-{P1} hold=true"], line: None },
    Case { id: "route.auto_keep", pre: &["route.unroute board", "route.auto scope=connection:{P0}-{P1} hold=true"], line: None },
    Case { id: "route.cleanup", pre: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net=GND\""], line: Some("route.cleanup") },
    Case { id: "route.bus", pre: &[], line: Some("route.bus from=R15.1,R16.1 to=RV1.1,RV1.3") },
    Case { id: "route.pair", pre: &["diffpair.define P Net-(R15-Pad1) Net-(R16-Pad1)"], line: Some("route.pair R15.1") },
    Case { id: "route.pair_set", pre: &["diffpair.define P Net-(R15-Pad1) Net-(R16-Pad1)", "route.pair R15.1"], line: Some("route.pair_set gap=0.3") },
    Case { id: "route.commit", pre: &["route.begin {P0} layer=F.Cu width=0.25", "route.auto {P1}"], line: None },
    Case { id: "route.drag", pre: &[], line: Some("route.drag {T0} 0.05,0.05 mode=ignore") },
    Case { id: "route.bundle_edit", pre: &["route.bundle_add bus \"0,0 10,0\" 3 {NP}"], line: None },
    Case { id: "route.bundle_remove", pre: &["route.bundle_add bus \"0,0 10,0\" 3 {NP}"], line: None },
    Case { id: "route.bundle_route", pre: &["route.bundle_add bus \"0,0 10,0\" 3 {NP}"], line: None },
    Case { id: "route.fillet", pre: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net=GND\"", "object.add track \"Start=15mm 10mm End=15mm 15mm Width=0.25mm Layer=F.Cu Net=GND\"", "select.all_on_layer F.Cu"], line: None },
    Case { id: "route.follow", pre: &["region.add flex_tail flex 181,115,188,118", "route.begin U1.5 layer=F.Cu width=0.25"], line: Some("route.follow flex_tail 0.5 x=182.69 y=116.84") },
    Case { id: "route.pick", pre: &["route.variants {P0} {P1} count=4"], line: None },
    Case { id: "route.selected", pre: &["route.unroute board"], line: Some("route.selected {P0} {P1}") },
    Case { id: "route.sketch", pre: &["route.unroute board"], line: Some("route.sketch \"186.69,114.3 186.69,125.73\" U1.6-U6.6 tolerance=3") },
    Case { id: "route.shove", pre: &["route.begin U1.5 layer=F.Cu width=0.25"], line: Some("route.shove x=182.69 y=116.84") },
    Case { id: "route.teardrops_add", pre: &[], line: Some("route.teardrops_add board") },
    Case { id: "route.teardrops_remove", pre: &["route.teardrops_add board"], line: Some("route.teardrops_remove board") },
    Case { id: "route.to", pre: &["route.begin U1.5 layer=F.Cu width=0.25"], line: Some("route.to x=182.69 y=116.84") },
    Case { id: "route.undo", pre: &["route.begin {P0} layer=F.Cu width=0.25", "route.auto {P1}"], line: Some("route.undo steps=2") },
    Case { id: "route.unfillet", pre: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net=GND\"", "object.add track \"Start=15mm 10mm End=15mm 15mm Width=0.25mm Layer=F.Cu Net=GND\"", "select.all_on_layer F.Cu", "route.fillet 1mm", "select.all_on_layer F.Cu"], line: None },
    Case { id: "route.unroute", pre: &[], line: Some("route.unroute board") },
    Case { id: "route.via", pre: &["route.begin U1.5 layer=F.Cu width=0.25", "route.to x=182.69 y=116.84"], line: Some("route.via B.Cu") },
    Case { id: "route.use_pair", pre: &["route.layer_pair sig F.Cu B.Cu"], line: Some("route.use_pair sig") },
    Case { id: "route.variants", pre: &[], line: Some("route.variants {P0} {P1} count=4") },
    Case { id: "rule.enable", pre: &["rule.add fine_pitch clearance \"A.NetClass=='fine'\" - \"min=0.1\""], line: None },
    Case { id: "rule.remove", pre: &["rule.add fine_pitch clearance \"A.NetClass=='fine'\" - \"min=0.1\""], line: None },
    Case { id: "rules.export", pre: &[], line: Some("rules.export {DIR}/rules.kicad_dru") },
    Case { id: "rules.import", pre: &["rules.export {DIR}/zse.kicad_dru"], line: Some("rules.import {DIR}/zse.kicad_dru replace") },
    Case { id: "ruleset.assign", pre: &["ruleset.define fine \"clearance=0.15 track_width=0.15\"", "netclass.assign * Default"], line: None },
    Case { id: "setup.import", pre: &[], line: Some("setup.import {BOARD} netclasses,defaults") },
    Case { id: "swap.gates", pre: &["netlist.import {DIR}/swap.net"], line: Some("swap.gates U1 A B") },
    Case { id: "swap.optimise", pre: &["netlist.import {DIR}/swap.net"], line: Some("swap.optimise all") },
    Case { id: "swap.pins", pre: &["netlist.import {DIR}/swap.net"], line: Some("swap.pins U1.1 U1.2") },
    Case { id: "outline.from_selection", pre: &["draw.rect Dwgs.User 0,0 20,10", "select.all_on_layer Dwgs.User"], line: Some("outline.from_selection") },
    Case { id: "shape.intersect", pre: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: Some("shape.intersect") },
    Case { id: "shape.merge", pre: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: Some("shape.merge") },
    Case { id: "shape.subtract", pre: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: Some("shape.subtract") },
    Case { id: "convert.to_graphics", pre: &["select.set {Z0UUID}"], line: Some("convert.to_graphics Dwgs.User") },
    Case { id: "convert.to_rule_area", pre: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: Some("convert.to_rule_area F.Cu tracks=no") },
    Case { id: "convert.to_zone", pre: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: Some("convert.to_zone {NP} F.Cu") },
    Case { id: "vertex.move", pre: &[], line: Some("vertex.move {Z0UUID} 0 1,1") },
    Case { id: "vertex.add", pre: &[], line: Some("vertex.add {Z0UUID} 0 2,2") },
    Case { id: "vertex.delete", pre: &[], line: Some("vertex.delete {Z0UUID} 0") },
    Case { id: "edge.move", pre: &[], line: Some("edge.move {Z0UUID} 0 1,0") },
    Case { id: "edge.to_arc", pre: &[], line: Some("edge.to_arc {Z0UUID} 0 1mm") },
    Case { id: "zone.cutout", pre: &["zone.add {NP} F.Cu 120,100 135,115 name=zc1"], line: Some("zone.cutout zc1 F.Cu 124,104 130,104 130,110 124,110") },
    Case { id: "zone.duplicate", pre: &["select.set {Z0UUID}"], line: Some("zone.duplicate F.Cu") },
    Case { id: "zone.fill", pre: &["select.set {Z0UUID}"], line: Some("zone.fill") },
    Case { id: "zone.merge", pre: &["zone.add {NP} F.Cu 120,100 130,110 name=zm1", "zone.add {NP} F.Cu 125,105 135,115 name=zm2"], line: Some("zone.merge zm1 zm2") },
    Case { id: "zone.reorder", pre: &["zone.add {NP} F.Cu 120,100 130,110 name=zr1 priority=1", "zone.add {NP} F.Cu 125,105 135,115 name=zr2 priority=0"], line: Some("zone.reorder zr2 up") },
    Case { id: "zone.set_priority", pre: &["zone.add {NP} F.Cu 120,100 130,110 name=zp1"], line: Some("zone.set_priority zp1 3") },
    Case { id: "zone.unfill", pre: &["select.set {Z0UUID}"], line: Some("zone.unfill") },
    Case { id: "plane.split", pre: &[], line: Some("plane.split B.Cu 0.5mm {G0UUID} {NP}") },
    Case { id: "thieving.add", pre: &[], line: Some("thieving.add board F.Cu dots 0.6mm 2.0mm 0.4mm") },
    Case { id: "stack.add_span", pre: &["stack.insert_layer In1.Cu copper 0.035mm 1"], line: None },
    Case { id: "stack.impedance_edit", pre: &["stack.impedance_add SE50 50 F.Cu microstrip"], line: None },
    Case { id: "stack.impedance_remove", pre: &["stack.impedance_add SE50 50 F.Cu microstrip"], line: None },
    Case { id: "stack.impedance_solve", pre: &["stack.impedance_add SE50 50 F.Cu microstrip"], line: None },
    Case { id: "stack.load_template", pre: &["stack.save_template {DIR}/stack.toml"], line: Some("stack.load_template {DIR}/stack.toml") },
    Case { id: "stack.move_layer", pre: &["stack.insert_layer In1.Cu copper 0.035mm 1"], line: None },
    Case { id: "stack.remove_layer", pre: &["stack.insert_layer In1.Cu copper 0.035mm 1", "stack.insert_layer In2.Cu copper 0.035mm 2"], line: Some("stack.remove_layer In2.Cu") },
    Case { id: "stack.save_template", pre: &[], line: Some("stack.save_template {DIR}/stack.toml") },
    Case { id: "tool.back", pre: &["route.begin {P0} layer=F.Cu width=0.25", "route.auto {P1}"], line: None },
    Case { id: "variant.remove", pre: &["variant.add Production"], line: None },
    Case { id: "variant.select", pre: &["variant.add Production"], line: None },
    Case { id: "variant.set", pre: &["variant.add Production", "variant.select Production"], line: None },
    Case { id: "view.back", pre: &["view.zoom_in"], line: None },
    Case { id: "view.config_save", pre: &[], line: Some("view.config_save {DIR}/view_config.toml") },
    Case { id: "view.config_load", pre: &["view.config_save {DIR}/view_config.toml"], line: Some("view.config_load {DIR}/view_config.toml") },
    Case { id: "view.delete", pre: &["view.save parity_view"], line: Some("view.delete parity_view") },
    Case { id: "view.forward", pre: &["view.zoom_in", "view.back"], line: None },
    Case { id: "view.restore", pre: &["view.save parity_view"], line: Some("view.restore parity_view") },
    Case { id: "view.save", pre: &[], line: Some("view.save parity_view") },
    Case { id: "rules.load_profile", pre: &[], line: Some("rules.load_profile {REPO}/examples/profiles/generic-class2.toml") },
    Case { id: "stack.set_material", pre: &[], line: Some("stack.set_material \"dielectric 1\" \"Generic FR-4\" {REPO}/examples/materials/generic.toml") },
    Case { id: "clearance.clear_pair", pre: &["clearance.set_pair via track 0.3mm"], line: None },
    Case { id: "matched.check", pre: &["netgroup.define bus {NP}", "matched.set bus length longest 0.5"], line: Some("matched.check bus 10.0,10.4,9.0") },
    Case { id: "matched.delete", pre: &["netgroup.define bus {NP}", "matched.set bus length longest 0.5"], line: Some("matched.delete bus") },
    Case { id: "matched.set", pre: &["netgroup.define bus {NP}"], line: Some("matched.set bus length longest 0.5") },
    Case { id: "view.preset_cycle", pre: &["view.preset_save p1", "view.preset_save p2"], line: None },
    Case { id: "view.preset_export", pre: &[], line: Some("view.preset_export copper {DIR}/preset.layerset") },
    Case { id: "view.preset_import", pre: &["view.preset_export copper {DIR}/preset.layerset"], line: Some("view.preset_import {DIR}/preset.layerset name=imported_copper") },
    Case { id: "theme.new", pre: &[], line: Some("theme.new my-dark standard-dark") },
    Case { id: "theme.set", pre: &["theme.new my-dark standard-dark"], line: Some(r##"theme.set my-dark background "#101820""##) },
    Case { id: "theme.delete", pre: &["theme.new my-dark standard-dark"], line: Some("theme.delete my-dark") },
    Case { id: "theme.export", pre: &[], line: Some("theme.export standard-dark {DIR}/theme_export.toml") },
    Case { id: "theme.import", pre: &["theme.export standard-dark {DIR}/theme_import.toml"], line: Some("theme.import {DIR}/theme_import.toml imported-dark") },
    Case { id: "prefs.export", pre: &[], line: Some("prefs.export {DIR}/prefs_export.toml") },
    Case { id: "prefs.import", pre: &["prefs.export {DIR}/prefs_import.toml"], line: Some("prefs.import {DIR}/prefs_import.toml") },
    Case { id: "macro.stop", pre: &["macro.record"], line: None },
    Case { id: "macro.save", pre: &["macro.record", "select.all", "macro.stop"], line: Some("macro.save {DIR}/macro.tl") },
    Case { id: "macro.play", pre: &["macro.record", "place.move U1 x=12.5 y=30", "macro.stop", "macro.save {DIR}/macro_play.tl", "edit.undo"], line: Some("macro.play {DIR}/macro_play.tl") },
    Case { id: "inspect.distance", pre: &[], line: Some("inspect.distance {U1UUID} {R3UUID}") },
    Case { id: "inspect.report", pre: &[], line: Some("inspect.report {U1UUID}") },
    Case { id: "inspect.report_copy", pre: &[], line: Some("inspect.report_copy {U1UUID}") },
    Case { id: "inspect.under_cursor", pre: &[], line: Some("inspect.under_cursor 10mm 10mm") },
    Case { id: "drc.under_cursor", pre: &[], line: Some("drc.under_cursor 10mm 10mm") },
    Case { id: "drc.next", pre: &[], line: Some("drc.next") },
    Case { id: "drc.prev", pre: &[], line: Some("drc.prev") },
    Case { id: "select.connected", pre: &["select.set {T0}"], line: None },
    Case { id: "select.net", pre: &[], line: Some("select.net {NP}") },
    Case { id: "select.net_copper", pre: &[], line: Some("select.net_copper {NP}") },
    Case { id: "select.net_remove", pre: &["select.net {NP}"], line: Some("select.net_remove {NP}") },
    Case { id: "select.similar", pre: &[], line: Some("select.similar {U1UUID} attributes=\"Layer=same\"") },
    Case { id: "select.narrow", pre: &["select.all"], line: Some("select.narrow types=tracks") },
    Case { id: "select.exclude", pre: &["select.all"], line: Some("select.exclude types=tracks") },
    Case { id: "select.footprint_items", pre: &["select.set {U1UUID}"], line: None },
    Case { id: "select.group", pre: &["group.create pair {U1UUID} {R3UUID}", "select.set {U1UUID}"], line: None },
    Case { id: "select.block", pre: &[], line: Some("select.block /") },
    Case { id: "select.sheet", pre: &[], line: Some("select.sheet /") },
    Case { id: "select.component_class", pre: &[], line: Some("select.component_class Power") },
    Case { id: "select.set", pre: &[], line: Some("select.set {U1UUID}") },
    Case {
        id: "check.waive",
        pre: &[
            "object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={NP}\"",
            "object.add track \"Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu\"",
        ],
        line: Some("check.waive 0 accepted"),
    },
    Case {
        id: "check.waive_rule",
        pre: &[
            "object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={NP}\"",
            "object.add track \"Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu\"",
        ],
        line: Some("check.waive_rule clearance accepted"),
    },
    Case {
        id: "check.clear_markers",
        pre: &[
            "object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={NP}\"",
            "object.add track \"Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu\"",
            "check.waive 0 accepted",
        ],
        line: Some("check.clear_markers remove_waivers"),
    },
    Case {
        id: "check.waivers",
        pre: &[
            "object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={NP}\"",
            "object.add track \"Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu\"",
            "check.waive 0 accepted",
        ],
        line: Some("check.waivers"),
    },
    Case {
        id: "check.unwaive",
        pre: &[
            "object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={NP}\"",
            "object.add track \"Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu\"",
            "check.waive 0 accepted",
        ],
        line: Some("check.unwaive 0"),
    },
    Case {
        id: "check.export_findings",
        pre: &[],
        line: Some("check.export_findings {DIR}/findings.json"),
    },
    Case {
        id: "check.import_findings",
        pre: &["check.export_findings {DIR}/findings.json"],
        line: Some("check.import_findings {DIR}/findings.json"),
    },
    Case {
        id: "check.report",
        pre: &[],
        line: Some("check.report {DIR}/drc_report.json json"),
    },
    Case {
        id: "report.run",
        pre: &[],
        line: Some("report.run statistics csv {DIR}/statistics.csv"),
    },
];

/// Commands the sweep does not run, each with the reason. A command is either swept or listed here.
const EXEMPT: &[(&str, &str)] = &[
    ("board.new", "refuses to overwrite the file it creates, and the three legs run in turn with the same parameters: a second leg would find the first leg's file. One command line names one path, and `pre` cannot remove the file the first leg wrote, so each leg needs a path of its own, which the sweep does not yet vary"),
    ("project.new", "refuses to overwrite the project it creates, so, as for board.new, the second leg would find the first leg's files"),
    ("check.repair", "repairs a finding: the corpus board has no integrity finding to repair"),
    ("git.commit", "needs an author identity from the Git configuration, and the commit ID in its reply depends on the clock; `vcs_commands_run_from_tl_and_mcp` in ticad-edit runs it through tl and MCP"),
    ("script.run", "runs a Python script, which the default build leaves out (`python` feature): every front-end refuses it"),
    ("project.recent", "lists the saved and opened files: the registry leg of a read-only run saves a scratch copy of the board before the command and the other legs do not, so their lists differ by the kit's own save. `ticad-edit/tests/recent.rs` covers the list it replies"),
];

/// A stub analysis: `analysis.run` and `analysis.export` need one, and none ships yet.
struct StubAnalysis;

impl ticad_signal::analysis::Analysis for StubAnalysis {
    fn id(&self) -> &'static str {
        "stub"
    }
    fn params(&self) -> ticad_signal::analysis::Schema {
        Vec::new()
    }
    fn run(
        &self,
        s: &ticad_core::Snapshot,
        _: &ticad_signal::analysis::Params,
        _: &ticad_core::jobs::JobCtx,
    ) -> ticad_signal::analysis::AnalysisResult {
        use ticad_signal::analysis::{AnalysisResult, Cell, Column, Row};
        let rows = s.board.nets.iter().skip(1).map(|n| Row { cells: vec![Cell::Text(n.clone())], items: Vec::new() });
        AnalysisResult { columns: vec![Column::new("net")], rows: rows.collect(), ..AnalysisResult::default() }
    }
}

/// A stub generator: `lib.generate` needs one, and none ships yet.
struct StubGenerator;

impl ticad_lib::r#gen::Generator for StubGenerator {
    fn id(&self) -> &str {
        "stub"
    }
    fn params(&self) -> ticad_lib::r#gen::Schema {
        use ticad_lib::r#gen::{Param, ParamKind, Schema};
        Schema::new().with(Param::required("pins", ParamKind::Int))
    }
    fn generate(&self, p: &ticad_lib::r#gen::Params) -> Result<ticad_model::Footprint, String> {
        ticad_lib::r#gen::new_footprint(&format!("STUB{}", p.int("pins").unwrap_or(0)))
    }
}

/// The command a test plugin registers: swept like the core commands.
fn plugin_registry() -> Registry {
    let mut r = standard_registry();
    r.cursor_click().set_handler(|_| true);
    r.analysis().register(std::sync::Arc::new(StubAnalysis)).expect("register the stub analysis");
    // help.report_bug must not start a browser from a test.
    r.bug_report().set_opener(|_| Ok(()));
    r.generators().register(std::sync::Arc::new(StubGenerator)).expect("register the stub generator");
    r.prefs()
        .register_schema(|schema| {
            schema
                .register(ticad_edit::prefs::SettingDef::new(
                    "display.anti_alias",
                    "Display",
                    "Anti-aliasing",
                    "Smooth edges on the 2D board canvas.",
                    ticad_edit::prefs::PrefValue::Bool(true),
                ))
                .expect("register test preference");
        })
        .expect("register preference schema");
    let mut s = CommandSpec::new("test.plugin_echo", "Echo a text");
    s.description = "Returns the text it is given, as a plugin command does.".into();
    s.keywords = vec!["echo".into(), "test".into()];
    s.example = Some("test.plugin_echo hello".into());
    s.read_only = true;
    s.params = vec![ParamSpec::required("text", ParamType::Text)];
    r.register(s, Box::new(|_: &mut Engine, p: &Params| Reply::text(p.str("text").unwrap_or("").to_string()))).expect("register the test command");
    r
}

/// A directory under the temp dir, removed on drop, holding the scratch copy of the board.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("ticad_t147_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Copies the corpus board and the files beside it (not the lock file) into `dir`; returns the
/// board copy's path.
fn copy_board(dir: &Path) -> PathBuf {
    let src = corpus(BOARD);
    for entry in std::fs::read_dir(src.parent().expect("board directory")).expect("read corpus board") {
        let p = entry.expect("corpus entry").path();
        let name = p.file_name().expect("file name").to_string_lossy().into_owned();
        if p.is_file() && !name.starts_with('~') {
            std::fs::copy(&p, dir.join(&name)).expect("copy corpus file");
        }
    }
    dir.join(src.file_name().expect("board file name"))
}

/// A KiCad netlist with no parts, for `netlist.import` to read.
const NETLIST: &str = "(export (version \"E\")\n  (design (source \"sweep\") (date \"\") (tool \"sweep\"))\n  (components)\n  (nets (net (code \"1\") (name \"GND\"))))\n";

/// A netlist defining pin and gate swap groups on U1 for `swap.pins` and `swap.gates`.
const SWAP_NETLIST: &str = "(export (version \"E\")\n  (design (source \"sweep\") (date \"\") (tool \"sweep\"))\n  (components\n    (comp (ref \"U1\")\n      (swap_groups (pins \"1\" \"2\") (gate \"A\" \"1\") (gate \"B\" \"2\"))))\n  (nets))\n";

/// A tiny test board for `import.board` to read.
const TINY_BOARD: &str = "#!ticad-test-board v1\nlayer TopLayer TopCopper\nnet GND\ntrack TopLayer 0 0 10 0 0.25 GND\n";

/// An Eagle library of one package, for `lib.import` to read.
const EAGLE_LBR: &str = "<?xml version=\"1.0\"?>\n<eagle version=\"9.6.2\"><drawing><library><packages><package name=\"CHIP\"><smd name=\"1\" x=\"-0.8\" y=\"0\" dx=\"0.8\" dy=\"0.9\" layer=\"1\"/></package></packages></library></drawing></eagle>\n";
/// A two-copper IPC-2581 stack-up for `import.stack`.
const IPC_STACK: &str = r#"<IPC-2581 revision="C"><Ecad><CadHeader units="MILLIMETER"/><CadData><Stackup><StackupLayer layerOrGroupRef="F.Cu" thickness="0.07"/><StackupLayer layerOrGroupRef="DIELECTRIC_1" thickness="1.2"/><StackupLayer layerOrGroupRef="B.Cu" thickness="0.07"/></Stackup></CadData></Ecad></IPC-2581>"#;
/// A board with one track for `reuse.append` to read.
const MODULE_BOARD: &str = "(kicad_pcb (version 20260206) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)) (segment (start 0 0) (end 10 0) (width 0.25) (layer \"F.Cu\") (net \"MODULE\") (uuid \"00000000-0000-4000-8000-000000000001\")))\n";

/// The library item `footprint.update` updates the board's `footprints:TO-92` from.
const LIBRARY_TO92: &str = r#"(footprint "TO-92" (version 20241229) (generator "pcbnew")
  (layer "F.Cu")
  (attr through_hole)
  (pad "1" thru_hole rect (at 0 0) (size 1.3 1.3) (drill 0.8) (layers "*.Cu" "*.Mask"))
  (pad "2" thru_hole circle (at 2.54 0) (size 1.3 1.3) (drill 0.8) (layers "*.Cu" "*.Mask"))
  (pad "3" thru_hole circle (at 5.08 0) (size 1.3 1.3) (drill 0.8) (layers "*.Cu" "*.Mask"))
)
"#;

/// The input files the examples read, written into `dir`, and the placeholders that name the
/// board's own objects: the UUIDs of three footprints, and two pads on one net with that net.
fn write_inputs(dir: &Path, board: &Path) -> Vec<(&'static str, String)> {
    std::fs::write(dir.join("board.net"), NETLIST).expect("write netlist");
    std::fs::create_dir_all(dir.join("other")).expect("other project directory");
    std::fs::write(dir.join("other/release.ticad_job"), "version = 1\n\n[[step]]\ngenerator = \"excellon\"\n").expect("write another project's job");
    std::fs::write(dir.join("swap.net"), SWAP_NETLIST).expect("write swap netlist");
    std::fs::write(dir.join("board.tiny"), TINY_BOARD).expect("write tiny board");
    std::fs::write(dir.join("stack.xml"), IPC_STACK).expect("write IPC-2581 stack");
    std::fs::write(dir.join("module.kicad_pcb"), MODULE_BOARD).expect("write module board");
    std::fs::write(dir.join("positions.csv"), "ref,x,y,rotation\nU1,12.5,30,90\n").expect("write positions");
    std::fs::write(dir.join("edits.py"), "# the sweep's script file\n").expect("write script");
    std::fs::write(dir.join("vendor.lbr"), EAGLE_LBR).expect("write library");
    std::fs::create_dir_all(dir.join("footprints.pretty")).expect("library directory");
    std::fs::write(dir.join("footprints.pretty/TO-92.kicad_mod"), LIBRARY_TO92).expect("write library footprint");
    let mut e = Engine::new();
    e.open(board).unwrap_or_else(|err| panic!("open {}: {}", board.display(), err.0));
    let b = e.board().expect("a board is open");
    let uuid = |r: &str| b.footprint(r).map(|f| f.uuid.clone()).unwrap_or_else(|| panic!("no footprint {r} on the sweep board"));
    let mut by_net: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for f in b.footprints.iter() {
        for p in f.pads.iter() {
            let net = b.net_name(p.net);
            if !net.is_empty() && !net.starts_with("unconnected-") {
                by_net.entry(net.to_owned()).or_default().push(format!("{}.{}", f.reference, p.number));
            }
        }
    }
    let (np, pads) = by_net.into_iter().find(|(_, v)| v.len() >= 2).expect("a net with two pads");
    let g0 = b.graphics.iter().next().map(|g| g.uuid.clone()).expect("a graphic on the sweep board");
    let t0 = b.tracks.iter().find(|t| !t.locked && matches!(t.geom, ticad_model::TrackGeom::Segment { .. })).map(|t| t.uuid.clone()).expect("an unlocked track on the sweep board");
    let z0 = b.zones.iter().next().map(|z| z.uuid.clone()).expect("a zone on the sweep board");
    let v0 = b.vias.iter().next().map(|v| v.uuid.clone()).expect("a via on the sweep board");
    let twins = ticad_testkit::channel_twins(b).expect("two alike footprints on the sweep board");
    vec![("{TWIN_A}", twins.source), ("{TWIN_B}", twins.target), ("{TWIN_TRACK}", twins.track), ("{U1UUID}", uuid("U1")), ("{R3UUID}", uuid("R3")), ("{C9UUID}", uuid("C9")), ("{G0UUID}", g0), ("{T0}", t0), ("{V0}", v0), ("{Z0UUID}", z0), ("{NP}", np), ("{P0}", pads[0].clone()), ("{P1}", pads[1].clone())]
}

/// The result of the sweep.
struct Report {
    /// Commands of the sweep registry, swept or exempt.
    total: usize,
    swept: usize,
    exempt: usize,
    /// One line per command that is not at parity.
    failures: Vec<String>,
}

fn sweep_report() -> &'static Report {
    static REPORT: OnceLock<Report> = OnceLock::new();
    REPORT.get_or_init(run_sweep)
}

fn run_sweep() -> Report {
    let make = plugin_registry;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("repository root");
    let scratch = Scratch::new("sweep");
    let dir = scratch.0.clone();
    let board = copy_board(&dir);
    let mut subs = write_inputs(&dir, &board);
    subs.push(("{DIR}", dir.display().to_string()));
    subs.push(("{BOARD}", board.display().to_string()));
    subs.push(("{REPO}", repo.display().to_string()));
    let subst = |s: &str| subs.iter().fold(s.to_string(), |acc, (k, v)| acc.replace(k, v));

    let reg = make();
    let mut report = Report { total: reg.iter().count(), swept: 0, exempt: 0, failures: Vec::new() };
    let specs: Vec<(String, String, bool)> = reg.iter().map(|s| (s.id.clone(), s.example.clone().unwrap_or_default(), s.read_only)).collect();
    for (id, example, read_only) in specs {
        if EXEMPT.iter().any(|(e, _)| *e == id) {
            report.exempt += 1;
            continue;
        }
        let case = CASES.iter().find(|c| c.id == id);
        let line = subst(case.and_then(|c| c.line).unwrap_or(&example));
        let pre: Vec<String> = case.map(|c| c.pre.iter().map(|l| subst(l)).collect()).unwrap_or_default();
        let pre_refs: Vec<&str> = pre.iter().map(String::as_str).collect();
        let (parsed_id, params) = match parse_line(&reg, &line) {
            Ok(Some(p)) => p,
            other => {
                report.failures.push(format!("{id}: line '{line}' does not parse: {other:?}"));
                continue;
            }
        };
        report.swept += 1;
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if read_only {
                parity_reply_run(&make, &board, &pre_refs, &parsed_id, params.clone());
            } else {
                parity_run(&make, &board, &pre_refs, &parsed_id, params.clone(), |r, p| format_line(r, &parsed_id, p).unwrap_or_else(|m| panic!("format_line: {m}")));
            }
        }));
        if let Err(e) = run {
            let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            report.failures.push(format!("{id}: '{line}': {}", msg.replace('\n', " | ")));
        }
    }
    report
}

/// The swept command count is the registry's, and nothing else is missing from the sweep.
fn assert_sweep_clean(r: &Report) {
    assert_eq!(r.swept + r.exempt, r.total, "the sweep covers every registry command");
    assert!(r.failures.is_empty(), "{} command(s) not at parity:\n{}", r.failures.len(), r.failures.join("\n"));
}

// groundwork: REQ_UI_277 (closed in stage 5)
#[test]
fn every_command_has_an_mcp_tool_with_same_parameters_and_effect() {
    let reg = plugin_registry();
    let tools = ticad_mcp::generated::tools(&reg);
    for spec in reg.iter() {
        let name = ticad_mcp::generated::tool_name(spec);
        let tool = tools.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no MCP tool {name} for {}", spec.id));
        let schema = serde_json::to_value(tool).expect("tool serialises");
        let mut props: Vec<String> = schema["inputSchema"]["properties"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
        let mut params: Vec<String> = spec.params.iter().map(|p| p.name.clone()).collect();
        props.sort();
        params.sort();
        assert_eq!(props, params, "MCP tool {name} takes other parameters than {}", spec.id);
    }
    assert_sweep_clean(sweep_report());
}

// groundwork: REQ_UI_278 (closed in stage 5)
#[test]
fn every_command_has_a_tl_form_with_same_parameters_and_effect() {
    let reg = plugin_registry();
    for spec in reg.iter() {
        // The example is the line the sweep runs, unless its case gives one: `rules.export` shows
        // its usage in the example, which is not a line.
        let example = CASES.iter().find(|c| c.id == spec.id).and_then(|c| c.line).map(str::to_string).or_else(|| spec.example.clone()).unwrap_or_default();
        let (id, params) = parse_line(&reg, &example).expect("example parses").expect("example names a command");
        assert_eq!(id, spec.id, "the example of {} names {id}", spec.id);
        let line = format_line(&reg, &id, &params).expect("tl line");
        let (again, params2) = parse_line(&reg, &line).expect("tl line parses").expect("tl line names a command");
        assert_eq!(again, id, "tl line '{line}' names another command");
        assert_eq!(format_line(&reg, &again, &params2).expect("tl line"), line, "tl line of {id} does not round-trip");
    }
    assert_sweep_clean(sweep_report());
}

// req: REQ_UI_236
#[test]
fn req_ui_236_every_command_has_a_stable_released_id() {
    let released: Vec<String> = RELEASED.lines().map(|l| l.split('#').next().unwrap().trim().to_string()).filter(|l| !l.is_empty()).collect();
    let reg = standard_registry();
    let missing = ticad_edit::lint::missing(&reg, &released);
    assert!(missing.is_empty(), "released command IDs missing: {missing:?}");
    for spec in reg.iter() {
        assert!(released.contains(&spec.id), "{} has no entry in docs/commands/released_ids.txt", spec.id);
    }
}

/// The front-end crates and the board-changing methods of `Engine` they may not call. A method in
/// `EXEMPT_CALLS` is a call that predates the rule, with the reason it stays.
const FRONT_ENDS: &[&str] = &["crates/ticad-dsl/src", "crates/ticad-mcp/src", "crates/ticad-agent/src", "crates/ticad-script/src", "apps/ticad/src"];

const BOARD_CHANGING: &[&str] = &[
    "apply",
    "place",
    "delete_track_at",
    "delete_all_at",
    "rip_net",
    "fill_zones",
    "fill_stale_zones",
    "fill_all_reply",
    "route_begin",
    "route_to",
    "route_to_pad",
    "route_to_pt",
    "route_to_shove",
    "route_via",
    "route_auto",
    "route_variants",
    "route_pick",
    "route_undo",
    "route_commit",
    "route_abort",
    "undo",
    "redo",
    "checkpoint",
    "restore",
    "import_netlist",
    "import_netlist_with",
    "place_table",
    "new_board",
    "new_board_from",
    "set_outline",
    "set_auto_layers",
    "reload_rules",
    "load_profile",
    "finish",
    "finish_reply",
    "variant_add",
    "variant_remove",
    "variant_set",
    "variant_select",
    "set_netclass",
    "add_zone",
    "add_area",
    "set_zone",
    "set_ref",
    "refs_auto",
    "s_mut",
    "open",
];

/// Calls to board-changing methods that the front-ends make today, each with the file, the method
/// and the reason. Each is a call the registry does not yet route through `invoke`.
const EXEMPT_CALLS: &[(&str, &str, &str)] = &[
    ("crates/ticad-agent/src/exittest.rs", "rip_net", "the exit test rips nets of its own copy of a board to measure the router: a benchmark set-up, not an edit a user makes"),
    ("crates/ticad-agent/src/exittest.rs", "fill_zones", "the exit test refills the zones of its own copy: a benchmark set-up"),
    ("crates/ticad-agent/src/bench.rs", "rip_net", "the scale benchmark rips nets of its own copy of a board: a benchmark set-up"),
    ("crates/ticad-agent/src/lib.rs", "finish", "`finish` of the script executor (StreamExec), not an Engine method"),
    ("crates/ticad-agent/src/quiet.rs", "finish", "`finish` of the quiet-machine guard, not an Engine method"),
    ("crates/ticad-agent/src/lib.rs", "s_mut", "`on_branch` takes a branch of the session and lands an agent run's operations on the user's board as one commit (`accept`): the run is a sequence of registry commands on a fork, and this is its landing, not a command the user types; to move behind a registry command that carries the run's log"),
    ("apps/ticad/src/main.rs", "open", "the `ticad` command line opens the board named on its command line, before any session exists (the `open` helper of its verbs, and the board a server starts with): a start-up, not an edit a command makes; `board.open` is the registry route for an open inside a session"),
    ("crates/ticad-agent/src/bench.rs", "open", "the bench opens its own copy of a board to measure: a benchmark set-up"),
    ("crates/ticad-agent/src/exittest.rs", "open", "the exit test opens its own board and copy to measure the router: a benchmark set-up"),
    ("crates/ticad-agent/src/scale.rs", "open", "the scale benchmark opens its own copy of a board to measure: a benchmark set-up"),
];

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read source directory") {
        let p = entry.expect("source entry").path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

// groundwork: REQ_UI_278 (closed in stage 5), ARCH_UI_003
#[test]
fn front_ends_only_invoke() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut offending = Vec::new();
    for fe in FRONT_ENDS {
        let mut files = Vec::new();
        rs_files(&root.join(fe), &mut files);
        for file in files {
            let rel = file.strip_prefix(&root).expect("under the repository").display().to_string();
            let text = std::fs::read_to_string(&file).expect("source readable");
            for (n, line) in text.lines().enumerate() {
                let code = line.trim_start();
                if code.starts_with("//") {
                    continue;
                }
                for m in BOARD_CHANGING {
                    let call = format!(".{m}(");
                    if code.contains(&call) && !EXEMPT_CALLS.iter().any(|(f, mm, _)| rel.ends_with(f) && mm == m) {
                        offending.push(format!("{rel}:{}: {m}", n + 1));
                    }
                }
            }
        }
    }
    assert!(offending.is_empty(), "front ends call board-changing Engine methods other than invoke:\n{}", offending.join("\n"));
}
