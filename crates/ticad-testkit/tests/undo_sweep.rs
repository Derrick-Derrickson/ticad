//! Undo sweep (T1.148): every registry command that changes the board or the design settings is run
//! through its example (or the case's line, see `CASES`) on the all-kinds fixture and on a 4-layer
//! corpus board. Each change is undone once (the saved board and the rules state must be those of
//! before the command) and redone (they must be those of after it). After the undo and after the
//! redo, the engine's derived data (connectivity, ratsnest, item index) must equal the same data of
//! a fresh engine opened from the saved board text. A fixed-seed random sequence of commands is then
//! undone to the start and redone to the end, with the same derived-data check at both ends. Every
//! board is opened from a copy in a temp dir that a guard removes; corpus boards are never written.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ticad_edit::Registry;
use ticad_engine::Engine;
use ticad_testkit::{channel_twins, corpus, rules_state};

/// The corpus board the sweep runs on: a 4-layer board, so the stack commands have inner layers.
const CORPUS_BOARD: &str = "kit-dev-coldfire-xilinx_5213";

/// The materials library the stack.set_material example reads.
const MATERIALS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/materials/generic.toml");

/// Commands that must produce `Outcome::Changed` on at least one board in the sweep.
const MUST_CHANGE: &[&str] = &["route.auto_keep", "edit.lock", "edit.unlock", "mech.release", "netlist.apply", "swap.pins", "swap.gates", "swap.optimise", "padstack.apply", "reuse.replicate_placement", "reuse.replicate_routing", "reuse.copy_pattern", "stack.impedance_add", "stack.impedance_edit", "stack.impedance_remove", "reuse.append", "footprint.update", "footprint.change", "model.remap_paths"];

/// Length of the random sequence.
const SEQUENCE_LEN: usize = 200;

/// The seed of the random sequence.
const SEED: u64 = 0x7469_6361_6474_3134;

/// Draws allowed without a change before a sequence gives up on finding a command to run.
const DRAW_LIMIT: usize = 200;

/// Commands the sweep does not run, each with its reason. A dotted entry covers every ID under it.
const NOT_SWEPT: &[(&str, &str)] = &[
    ("drawing.", "acts on a drawing document, not on a board: swept on a drawing by req_ui_174_drawing_changes_undo_and_redo"),
    ("block.save", "writes a design block into a library: it is not part of the board or its history"),
    ("board.open", "opens a board: it is not an edit of one"),
    ("project.open_recent", "opens a board: it is not an edit of one"),
    ("board.new", "replaces the open board with a new file"),
    ("project.new", "replaces the open board with that of a new project folder"),
    ("project.open_file", "opens a board of the project: it is not an edit of one"),
    ("import.board", "opens an imported board as a new board: it is not an edit of one"),
    ("board.save", "writes a file outside the board"),
    ("board.save_template", "writes a template directory"),
    ("samples.open", "copies a shipped sample to a folder and opens it: it is not an edit of a board"),
    ("fab.", "writes fabrication output files"),
    ("job.", "writes an output job file or a job's outputs: the files are not part of the board or its history"),
    ("rules.export", "writes a rule file"),
    ("lib.table_add", "edits a library table file beside the board: the table is not part of the board or its history"),
    ("lib.table_edit", "edits a library table file beside the board: the table is not part of the board or its history"),
    ("lib.table_remove", "edits a library table file beside the board: the table is not part of the board or its history"),
    ("lib.pin", "edits the user's favourite libraries: they are not part of the board or its history"),
    ("lib.unpin", "edits the user's favourite libraries: they are not part of the board or its history"),
    ("lib.create", "edits library files and tables: they are not part of the board or its history"),
    ("lib.rename", "edits library files and tables: they are not part of the board or its history"),
    ("lib.copy", "edits library files and tables: they are not part of the board or its history"),
    ("lib.move", "edits library files and tables: they are not part of the board or its history"),
    ("lib.save_as", "edits library files and tables: they are not part of the board or its history"),
    ("lib.delete", "edits library files and tables: they are not part of the board or its history"),
    ("lib.footprint_create", "edits library files and tables: they are not part of the board or its history"),
    ("lib.footprint_rename", "edits library files and tables: they are not part of the board or its history"),
    ("lib.footprint_save_as", "edits library files and tables: they are not part of the board or its history"),
    ("lib.footprint_move", "edits library files and tables: they are not part of the board or its history"),
    ("lib.footprint_delete", "edits library files and tables: they are not part of the board or its history"),
    ("lib.footprint_cut", "edits library files and tables: they are not part of the board or its history"),
    ("lib.footprint_paste", "edits library files and tables: they are not part of the board or its history"),
    ("lib.from_board", "writes library files and tables from the board: they are not part of the board or its history"),
    ("lib.upgrade", "rewrites library files in the current format: they are not part of the board or its history"),
    ("lib.import_package", "files a downloaded package into a library: it is not part of the board or its history"),
    ("lib.generate", "writes a generated footprint into a library: it is not part of the board or its history"),
    ("padstack.new", "edits padstack library files: they are not part of the board or its history"),
    ("padstack.save", "edits padstack library files: they are not part of the board or its history"),
    ("padstack.delete", "edits padstack library files: they are not part of the board or its history"),
    ("git.", "acts on the Git repository of the project, not on the board or its history"),
    ("panel.", "writes a panel file beside the board: the panel is not part of the board or its history"),
    ("script.", "runs a script file"),
    ("plugin.", "loads code from plugin files"),
    ("rules.reload", "re-reads the project files from disk: it adopts an outside edit, not a ticad change"),
    ("edit.undo", "history command: it moves through the history"),
    ("edit.redo", "history command: it moves through the history"),
    ("edit.repeat", "re-invokes the last repeatable command, which is already swept directly"),
    ("checkpoint.", "history command: it names a point in the history"),
    ("history.", "history command: it lists or jumps through the history"),
    ("route.arc_radius", "adjusts the interactive route-session arc radius without changing the board or history"),
    ("route.begin", "starts an interactive route, which the history does not hold: the sweep does not leave a route open"),
    ("route.pair", "starts an interactive pair route, which the history does not hold: the sweep does not leave a route open"),
    ("tool.back", "steps back an active interactive tool or route, which the sweep does not start"),
];

/// Commands the sweep cannot run: their line is refused on both boards, because it names an object,
/// net, layer, file or active route that neither board has (the sweep does not start routes). Each
/// entry gives the reason. The sweep checks that the list is exactly the swept commands refused on
/// both boards, so a command that becomes runnable leaves it.
const NOT_EXERCISED: &[(&str, &str)] = &[
    ("check.repair", "its finding does not exist: check.integrity lists none on either board"),
    ("edit.copy", "copies to the clipboard without changing the design; example names U1, which neither board has"),
    ("edit.copy_data", "copies object data to the clipboard without changing the design; example names U1, which neither board has"),
    ("edit.delete_at", "no track or via lies at the example's point on either board"),
    ("netlist.import", "reads board.net from the working directory, which does not exist"),
    ("place.table", "reads positions.csv from the working directory, which does not exist"),
    ("region.bend_line", "names the region flex_tail, which neither board has"),
    ("route.commit", "needs a route with segments, or an active route"),
    ("route.follow", "needs an active route, which the sweep does not start (route.begin is not swept)"),
    ("route.pair_set", "needs an active pair route, which the sweep does not start (route.pair is not swept)"),
    ("route.pick", "needs a route with variants"),
    ("route.undo", "needs an active route, which the sweep does not start (route.begin is not swept)"),
    ("route.shove", "needs an active route, which the sweep does not start (route.begin is not swept)"),
    ("route.to", "needs an active route, which the sweep does not start (route.begin is not swept)"),
    ("route.variants", "names pads that neither board has, or a route neither board can make"),
    ("route.via", "needs an active route, which the sweep does not start (route.begin is not swept)"),
    ("rules.import", "reads /tmp/zse.kicad_dru, which does not exist"),
    ("rules.load_profile", "reads profiles/generic-class2.toml, which does not exist here"),
];

/// The setup of a group: the group `pair` of the first two footprints (the fixture has one).
const GROUP: &str = "group.create pair {U0} {U1}";
/// The rule `fine_pitch`, which the rule commands act on.
const RULE: &str = "rule.add fine_pitch clearance \"A.NetClass=='fine'\" - \"min=0.1\"";
/// The rule set `fine`, which ruleset.assign assigns.
const RULE_SET: &str = "ruleset.define fine \"clearance=0.15 track_width=0.15\"";
/// The variant `Production`, which the variant commands act on.
const VARIANT: &str = "variant.add Production";
/// The net group `wf_bus` of the first two named nets, which the matched-group commands act on.
const NET_GROUP_BUS: &str = "netgroup.define wf_bus {N0},{N1}";
/// The matched group of `wf_bus`, by length from its longest member, within 0.5 mm.
const MATCHED_BUS: &str = "matched.set wf_bus length longest 0.5";

/// A swept command whose line needs a precondition or names the board's own objects. `setup`
/// lines run first, in order, and are undone after the command; `line` is the command's line.
/// The placeholders in both are filled in per board by `words`: `{U0}` and `{U1}` are the UUIDs of
/// the first two footprints, `{R0}` the reference of the first, `{N0}` and `{N1}` the first two
/// named nets, `{NP}` a net with two pads and `{P0}` and `{P1}` those pads (REF.PAD), and
/// `{MATERIALS}` the materials library; `{TWIN_A}`, `{TWIN_B}` and `{TWIN_TRACK}` are
/// `channel_twins`. A swept command without a case runs its registry example.
struct Case {
    id: &'static str,
    setup: &'static [&'static str],
    line: &'static str,
    /// True when the setup itself requires a board feature (e.g. a closed Edge.Cuts outline for
    /// `outline.cutout`) that only one of the two test boards has.
    setup_may_refuse: bool,
}

const CASES: &[Case] = &[
    Case { id: "align.bottom", setup: &["object.add footprint Reference=AL_A", "object.add footprint Reference=AL_B", "edit.move 10,10 items=AL_A", "edit.move 30,25 items=AL_B"], line: "align.bottom items=AL_A,AL_B", setup_may_refuse: false },
    Case { id: "align.centre_x", setup: &["object.add footprint Reference=AL_A", "object.add footprint Reference=AL_B", "edit.move 10,10 items=AL_A", "edit.move 30,25 items=AL_B"], line: "align.centre_x items=AL_A,AL_B", setup_may_refuse: false },
    Case { id: "align.centre_y", setup: &["object.add footprint Reference=AL_A", "object.add footprint Reference=AL_B", "edit.move 10,10 items=AL_A", "edit.move 30,25 items=AL_B"], line: "align.centre_y items=AL_A,AL_B", setup_may_refuse: false },
    Case { id: "align.left", setup: &["object.add footprint Reference=AL_A", "object.add footprint Reference=AL_B", "edit.move 10,10 items=AL_A", "edit.move 30,25 items=AL_B"], line: "align.left items=AL_A,AL_B", setup_may_refuse: false },
    Case { id: "align.right", setup: &["object.add footprint Reference=AL_A", "object.add footprint Reference=AL_B", "edit.move 10,10 items=AL_A", "edit.move 30,25 items=AL_B"], line: "align.right items=AL_A,AL_B", setup_may_refuse: false },
    Case { id: "align.to_grid", setup: &["object.add footprint Reference=AL_A", "edit.move 10.3,12.7 items=AL_A"], line: "align.to_grid items=AL_A", setup_may_refuse: false },
    Case { id: "align.top", setup: &["object.add footprint Reference=AL_A", "object.add footprint Reference=AL_B", "edit.move 10,10 items=AL_A", "edit.move 30,25 items=AL_B"], line: "align.top items=AL_A,AL_B", setup_may_refuse: false },
    Case { id: "check.waive", setup: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={N0}\"", "object.add track \"Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu Net={N1}\""], line: "check.waive 0 accepted", setup_may_refuse: false },
    Case { id: "check.waive_rule", setup: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={N0}\"", "object.add track \"Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu Net={N1}\""], line: "check.waive_rule clearance accepted", setup_may_refuse: false },
    Case { id: "check.clear_markers", setup: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={N0}\"", "object.add track \"Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu Net={N1}\"", "check.waive 0 accepted"], line: "check.clear_markers remove_waivers", setup_may_refuse: false },
    Case { id: "check.unwaive", setup: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={N0}\"", "object.add track \"Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu Net={N1}\"", "check.waive 0 accepted"], line: "check.unwaive 0", setup_may_refuse: false },
    Case { id: "array.polar", setup: &["object.add footprint Reference=PARR_TEST1"], line: "array.polar 0,0 90 4 items=PARR_TEST1", setup_may_refuse: false },
    Case { id: "array.rect", setup: &["object.add footprint Reference=ARR_TEST1"], line: "array.rect 2 2 5 5 items=ARR_TEST1", setup_may_refuse: false },
    Case { id: "padstack.apply", setup: &["padstack.save SWEEP kind=pad size=1.3 height=0.7 mask_margin=0.05"], line: "padstack.apply SWEEP items={R0}", setup_may_refuse: false },
    Case { id: "place.alternate", setup: &[VARIANT, "object.add footprint Reference=ALT_A"], line: "place.alternate ALT_A of={R0}", setup_may_refuse: false },
    Case { id: "place.arrange", setup: &["object.add footprint Reference=PA_A", "object.add footprint Reference=PA_B", "edit.move 10,10 items=PA_A", "edit.move 11,11 items=PA_B"], line: "place.arrange target=outside items=PA_A,PA_B", setup_may_refuse: false },
    Case { id: "place.fiducial", setup: &[], line: "place.fiducial kind=global x=10 y=10", setup_may_refuse: false },
    Case { id: "place.reannotate", setup: &["object.add footprint Reference=PR_2", "object.add footprint Reference=PR_1", "edit.move 10,10 items=PR_2", "edit.move 20,10 items=PR_1"], line: "place.reannotate direction=ltr-ttb side=both start=1 scope=all", setup_may_refuse: false },
    Case { id: "place.rooms_generate", setup: &[], line: "place.rooms_generate by=sheet margin=2mm", setup_may_refuse: false },
    Case { id: "distribute.horizontal", setup: &["object.add footprint Reference=AL_A", "object.add footprint Reference=AL_B", "object.add footprint Reference=AL_C", "edit.move 10,10 items=AL_A", "edit.move 18,12 items=AL_B", "edit.move 40,14 items=AL_C"], line: "distribute.horizontal mode=centres items=AL_A,AL_B,AL_C", setup_may_refuse: false },
    Case { id: "distribute.vertical", setup: &["object.add footprint Reference=AL_A", "object.add footprint Reference=AL_B", "object.add footprint Reference=AL_C", "edit.move 10,10 items=AL_A", "edit.move 12,18 items=AL_B", "edit.move 14,40 items=AL_C"], line: "distribute.vertical mode=gaps items=AL_A,AL_B,AL_C", setup_may_refuse: false },
    Case { id: "component.absorb", setup: &[], line: "component.absorb {R0} {G0}", setup_may_refuse: false },
    Case { id: "component.embed", setup: &["stack.set_copper_count 4", "object.set stack:In1.Cu cavity_height=1.5mm"], line: "component.embed {R0} In1.Cu up", setup_may_refuse: false },
    Case { id: "component.explode", setup: &["object.add footprint Reference=EXP1", "component.absorb EXP1 {G0}"], line: "component.explode EXP1", setup_may_refuse: false },
    Case { id: "component.swap", setup: &["object.add footprint Reference=SWAP_B"], line: "component.swap {R0} SWAP_B", setup_may_refuse: false },
    Case { id: "dimension.centre_mark", setup: &[], line: "dimension.centre_mark {R0}.1", setup_may_refuse: false },
    Case { id: "diffpair.define", setup: &[], line: "diffpair.define USB {N0} {N1}", setup_may_refuse: false },
    Case { id: "edit.duplicate", setup: &["object.add footprint Reference=DUP_TEST1"], line: "edit.duplicate DUP_TEST1 dx=5 dy=5", setup_may_refuse: false },
    Case { id: "edit.flip", setup: &[], line: "edit.flip axis=x items={R0}", setup_may_refuse: false },
    Case { id: "edit.global", setup: &[], line: "edit.global tracks \"layer=F.Cu\" Width 0.3mm", setup_may_refuse: false },
    Case { id: "edit.lock", setup: &[], line: "edit.lock {R0}", setup_may_refuse: false },
    Case { id: "edit.move", setup: &[], line: "edit.move +5,+0 items={R0}", setup_may_refuse: false },
    Case { id: "edit.move_each", setup: &["object.add footprint Reference=ME_B"], line: "edit.move_each \"+5,+0 +0,+5\" relative=true items=\"{R0} ME_B\"", setup_may_refuse: false },
    Case { id: "edit.rotate", setup: &[], line: "edit.rotate cw items={R0}", setup_may_refuse: false },
    Case { id: "edit.rotate_by", setup: &[], line: "edit.rotate_by 90 about=origin items={R0}", setup_may_refuse: false },
    Case { id: "edit.test_point", setup: &[], line: "edit.test_point {P0}", setup_may_refuse: false },
    Case { id: "edit.set", setup: &[], line: "edit.set Width +0.1mm items={T0}", setup_may_refuse: false },
    Case { id: "edit.unlock", setup: &["edit.lock {R0}"], line: "edit.unlock {R0}", setup_may_refuse: false },
    Case { id: "file.history_restore", setup: &["board.save", "place.move {R0} x=12.5 y=30 rotation=90"], line: "file.history_restore id=latest", setup_may_refuse: false },
    Case { id: "file.revert", setup: &["place.move {R0} x=12.5 y=30 rotation=90"], line: "file.revert", setup_may_refuse: false },
    Case { id: "find.replace", setup: &["object.add footprint Reference=FIND_T1 Value=FIND_OLD", "find.text FIND_OLD in=values"], line: "find.replace FIND_NEW", setup_may_refuse: false },
    Case { id: "find.replace_all", setup: &["object.add footprint Reference=FIND_T1 Value=FIND_OLD", "find.text FIND_OLD in=values"], line: "find.replace_all FIND_NEW", setup_may_refuse: false },
    Case { id: "grid.edit", setup: &["grid.add fine 0.1 0.2"], line: "grid.edit fine x=0.25", setup_may_refuse: false },
    Case { id: "grid.fast1", setup: &["grid.add fine 0.1 0.2"], line: "grid.fast1 fine", setup_may_refuse: false },
    Case { id: "grid.fast2", setup: &["grid.add fine 0.1 0.2"], line: "grid.fast2 fine", setup_may_refuse: false },
    Case { id: "grid.move", setup: &["grid.add coarse 1 1", "grid.add fine 0.1 0.2"], line: "grid.move fine 0", setup_may_refuse: false },
    Case { id: "grid.next", setup: &["grid.add fine 0.1 0.2"], line: "grid.next", setup_may_refuse: false },
    Case { id: "grid.origin_reset", setup: &["grid.origin_set 10 20"], line: "grid.origin_reset", setup_may_refuse: false },
    Case { id: "grid.override", setup: &["grid.add fine 0.1 0.2"], line: "grid.override routing fine", setup_may_refuse: false },
    Case { id: "grid.prev", setup: &["grid.add fine 0.1 0.2"], line: "grid.prev", setup_may_refuse: false },
    Case { id: "grid.remove", setup: &["grid.add fine 0.1 0.2"], line: "grid.remove fine", setup_may_refuse: false },
    Case { id: "grid.set", setup: &["grid.add coarse 1 1", "grid.add fine 0.1 0.2"], line: "grid.set fine", setup_may_refuse: false },
    Case { id: "guide.rename", setup: &["guide.add g1 horizontal 0 10"], line: "guide.rename g1 g2", setup_may_refuse: false },
    Case { id: "guide.move", setup: &["guide.add g1 horizontal 0 10"], line: "guide.move g1 0 20", setup_may_refuse: false },
    Case { id: "guide.delete", setup: &["guide.add g1 horizontal 0 10"], line: "guide.delete g1", setup_may_refuse: false },
    Case { id: "snap_point.rename", setup: &["snap_point.add P1 10 20"], line: "snap_point.rename P1 P2", setup_may_refuse: false },
    Case { id: "snap_point.move", setup: &["snap_point.add P1 10 20"], line: "snap_point.move P1 15 25", setup_may_refuse: false },
    Case { id: "snap_point.delete", setup: &["snap_point.add P1 10 20"], line: "snap_point.delete P1", setup_may_refuse: false },
    Case { id: "group.create", setup: &[], line: "group.create pair {U0} {U1}", setup_may_refuse: false },
    Case { id: "sim.set_current", setup: &[], line: "sim.set_current {N0} 1.5", setup_may_refuse: false },
    Case { id: "sim.set_model", setup: &[], line: "sim.set_model {R0} models/fake.ibs", setup_may_refuse: false },
    Case { id: "sim.set_port", setup: &[], line: "sim.set_port P1 {R0}.1", setup_may_refuse: false },
    Case { id: "sim.set_power", setup: &[], line: "sim.set_power {R0} 0.5", setup_may_refuse: false },
    Case { id: "sim.set_sink", setup: &[], line: "sim.set_sink LOAD {R0}.1 0.1", setup_may_refuse: false },
    Case { id: "sim.set_source", setup: &[], line: "sim.set_source VIN {R0}.1 5", setup_may_refuse: false },
    Case { id: "silk.ref", setup: &[], line: "silk.ref {R0} x=12mm y=30mm rotation=90", setup_may_refuse: false },
    Case { id: "text.move", setup: &[], line: "text.move {R0} reference +2,-3", setup_may_refuse: false },
    Case { id: "text.rotate", setup: &[], line: "text.rotate {R0} reference 90", setup_may_refuse: false },
    Case { id: "text.resize", setup: &[], line: "text.resize {R0} reference 1.5mm", setup_may_refuse: false },
    Case { id: "text.show", setup: &["text.hide {R0} reference"], line: "text.show {R0} reference", setup_may_refuse: false },
    Case { id: "text.hide", setup: &[], line: "text.hide {R0} value", setup_may_refuse: false },
    Case { id: "text.reset", setup: &["text.move {R0} reference +2,-3"], line: "text.reset {R0} reference", setup_may_refuse: false },
    Case { id: "text.assembly", setup: &[], line: "text.assembly {R0}", setup_may_refuse: false },
    Case { id: "dimension.add", setup: &[], line: "dimension.add kind=aligned from={R0}.1 to={R0}.2", setup_may_refuse: false },
    // The export in the setup is refused for the open outline of the all-kinds fixture.
    Case { id: "import.idf", setup: &["export.idf {DIR}/idf.emn", "place.move {R0} x=12.5 y=30 rotation=90"], line: "import.idf {DIR}/idf.emn", setup_may_refuse: true },
    Case { id: "leader.add", setup: &[], line: "leader.add target={R0}.1 text=\"Pin 1\" x=10mm y=5mm", setup_may_refuse: false },
    Case { id: "place.find", setup: &[], line: "place.find {R0} x=25 y=25", setup_may_refuse: false },
    Case { id: "place.flip", setup: &[], line: "place.flip {R0} axis=left-right", setup_may_refuse: false },
    Case { id: "place.move", setup: &[], line: "place.move {R0} x=12.5 y=30 rotation=90", setup_may_refuse: false },
    Case { id: "place.pick", setup: &["object.add footprint \"Reference=UP1 Position=500mm 500mm\""], line: "place.pick UP1 x=25 y=25", setup_may_refuse: false },
    Case { id: "route.cleanup", setup: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={N0}\""], line: "route.cleanup", setup_may_refuse: false },
    Case { id: "route.drag", setup: &[], line: "route.drag {T0} 0.05,0.05 mode=ignore", setup_may_refuse: false },
    Case { id: "route.bundle_edit", setup: &["route.bundle_add bus \"0,0 10,0\" 3 {N0}"], line: "route.bundle_edit bus width=4", setup_may_refuse: true },
    Case { id: "route.bundle_remove", setup: &["route.bundle_add bus \"0,0 10,0\" 3 {N0}"], line: "route.bundle_remove bus", setup_may_refuse: true },
    Case { id: "route.bundle_route", setup: &["route.bundle_add bus \"0,0 10,0\" 3 {N0}"], line: "route.bundle_route bus", setup_may_refuse: true },
    Case { id: "route.bus", setup: &[], line: "route.bus from=P303.10,P303.9 to=U301.1,U301.2", setup_may_refuse: false },
    Case { id: "route.fillet", setup: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={N0}\"", "object.add track \"Start=15mm 10mm End=15mm 15mm Width=0.25mm Layer=F.Cu Net={N0}\"", "select.all_on_layer F.Cu"], line: "route.fillet 1mm", setup_may_refuse: false },
    Case { id: "route.optimise", setup: &[], line: "route.optimise effort=medium {NP}", setup_may_refuse: false },
    Case { id: "route.auto", setup: &["route.unroute board"], line: "route.auto scope=net:{NP}", setup_may_refuse: false },
    Case { id: "route.auto_discard", setup: &["route.unroute board", "route.auto scope=all seconds=5 rip=false hold=true"], line: "route.auto_discard", setup_may_refuse: false },
    Case { id: "route.auto_keep", setup: &["route.unroute board", "route.auto scope=all seconds=5 rip=false hold=true"], line: "route.auto_keep", setup_may_refuse: false },
    Case { id: "route.selected", setup: &["route.unroute board"], line: "route.selected {P0} {P1}", setup_may_refuse: false },
    Case { id: "route.sketch", setup: &["route.unroute board"], line: "route.sketch \"74.705,95.915 76.405,95.915\" VR201.1-VR201.2", setup_may_refuse: false },
    Case { id: "route.teardrops_add", setup: &[], line: "route.teardrops_add board", setup_may_refuse: false },
    Case { id: "route.teardrops_remove", setup: &["route.teardrops_add board"], line: "route.teardrops_remove board", setup_may_refuse: false },
    Case { id: "route.unfillet", setup: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={N0}\"", "object.add track \"Start=15mm 10mm End=15mm 15mm Width=0.25mm Layer=F.Cu Net={N0}\"", "select.all_on_layer F.Cu", "route.fillet 1mm", "select.all_on_layer F.Cu"], line: "route.unfillet", setup_may_refuse: false },
    Case { id: "route.unroute", setup: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={N0}\""], line: "route.unroute board", setup_may_refuse: false },
    Case { id: "route.use_pair", setup: &["route.layer_pair sig F.Cu B.Cu"], line: "route.use_pair sig", setup_may_refuse: false },
    Case { id: "group.add", setup: &["group.create pair {U0}"], line: "group.add pair {U1}", setup_may_refuse: false },
    Case { id: "group.dissolve", setup: &[GROUP], line: "group.dissolve pair", setup_may_refuse: false },
    Case { id: "group.enter", setup: &[GROUP], line: "group.enter pair", setup_may_refuse: false },
    Case { id: "group.leave", setup: &[GROUP, "group.enter pair"], line: "group.leave", setup_may_refuse: false },
    Case { id: "group.move", setup: &[GROUP], line: "group.move pair 1 2", setup_may_refuse: false },
    Case { id: "group.remove", setup: &[GROUP], line: "group.remove pair {U1}", setup_may_refuse: false },
    Case { id: "reuse.append", setup: &["board.save {DIR}/append_src.kicad_pcb"], line: "reuse.append {DIR}/append_src.kicad_pcb 200,200", setup_may_refuse: false },
    Case { id: "reuse.copy_pattern", setup: &["object.add footprint Reference=RP_A1", "object.add footprint Reference=RP_A2", "object.add footprint Reference=RP_B1", "object.add footprint Reference=RP_B2", "edit.move 10,10 items=RP_A1", "edit.move 15,10 items=RP_A2", "edit.move 30,30 items=RP_B1", "edit.move 50,40 items=RP_B2"], line: "reuse.copy_pattern RP_A1,RP_A2 RP_B1,RP_B2 RP_A1 map=RP_A1:RP_B1,RP_A2:RP_B2", setup_may_refuse: false },
    Case { id: "reuse.replicate_placement", setup: &["object.add footprint Reference=RP_A1", "object.add footprint Reference=RP_A2", "object.add footprint Reference=RP_B1", "object.add footprint Reference=RP_B2", "edit.move 10,10 items=RP_A1", "edit.move 15,10 items=RP_A2", "edit.move 30,30 items=RP_B1", "edit.move 50,40 items=RP_B2", "select.set RP_A1 RP_A2"], line: "reuse.replicate_placement selection RP_A1 targets=RP_B1,RP_B2 map=RP_A1:RP_B1,RP_A2:RP_B2", setup_may_refuse: false },
    Case { id: "reuse.replicate_routing", setup: &["object.add track \"{TWIN_TRACK}\"", "select.set {TWIN_A}"], line: "reuse.replicate_routing selection {TWIN_A} targets={TWIN_B}", setup_may_refuse: true },
    Case { id: "room.move", setup: &["area.add room F.Cu 2,2 8,8 name=RF class=Analog"], line: "room.move RF 5,10", setup_may_refuse: false },
    Case { id: "mech.release", setup: &["object.set {R0} Mechanical_Owner=true"], line: "mech.release {R0}", setup_may_refuse: false },
    Case { id: "netgroup.define", setup: &[], line: "netgroup.define DDR_DQ {N0},{N1}", setup_may_refuse: false },
    Case { id: "clearance.clear_pair", setup: &["clearance.set_pair via track 0.3mm"], line: "clearance.clear_pair via track", setup_may_refuse: false },
    Case { id: "matched.delete", setup: &[NET_GROUP_BUS, MATCHED_BUS], line: "matched.delete wf_bus", setup_may_refuse: false },
    Case { id: "matched.set", setup: &[NET_GROUP_BUS], line: MATCHED_BUS, setup_may_refuse: false },
    // The registry example matches no path on the test boards; this rule rewrites every one.
    Case { id: "model.remap_paths", setup: &[], line: "model.remap_paths rules=\"pattern:^=sweep/\"", setup_may_refuse: false },
    Case { id: "netlist.apply", setup: &["netlist.plan {NETLIST}"], line: "netlist.apply", setup_may_refuse: false },
    Case { id: "swap.gates", setup: &["netlist.import {DIR}/swap.net"], line: "swap.gates {SWAP_REF} A B", setup_may_refuse: false },
    Case { id: "swap.optimise", setup: &["netlist.import {DIR}/swap_opt.net"], line: "swap.optimise all", setup_may_refuse: false },
    Case { id: "swap.pins", setup: &["netlist.import {DIR}/swap.net"], line: "swap.pins {SWAP_REF}.{SWAP_P1} {SWAP_REF}.{SWAP_P2}", setup_may_refuse: false },
    Case { id: "object.remove", setup: &[], line: "object.remove {U0}", setup_may_refuse: false },
    Case { id: "object.set", setup: &[], line: "object.set {R0}.1 Number=A1 Size=0.5mm 0.6mm", setup_may_refuse: false },
    Case { id: "pinpair.define", setup: &[], line: "pinpair.define clk_pads {NP} {P0} {P1}", setup_may_refuse: false },
    Case { id: "rule.enable", setup: &[RULE], line: "rule.enable fine_pitch off", setup_may_refuse: false },
    Case { id: "rule.remove", setup: &[RULE], line: "rule.remove fine_pitch", setup_may_refuse: false },
    Case { id: "ruleset.assign", setup: &[RULE_SET, "netclass.assign * Default"], line: "ruleset.assign fine class:Default", setup_may_refuse: false },
    // `outline.cutout` requires a closed Edge.Cuts body, which the corpus board has and the
    // all-kinds fixture lacks (its Edge.Cuts is a single open gr_line); no other command in the
    // registry adds closed graphics.
    Case { id: "outline.from_selection", setup: &["draw.rect Dwgs.User 0,0 20,10", "select.all_on_layer Dwgs.User"], line: "outline.from_selection", setup_may_refuse: false },
    Case { id: "shape.intersect", setup: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: "shape.intersect", setup_may_refuse: true },
    Case { id: "shape.merge", setup: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: "shape.merge", setup_may_refuse: true },
    Case { id: "shape.subtract", setup: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: "shape.subtract", setup_may_refuse: true },
    Case { id: "convert.to_graphics", setup: &["select.set {Z0}"], line: "convert.to_graphics Dwgs.User", setup_may_refuse: true },
    Case { id: "convert.to_rule_area", setup: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: "convert.to_rule_area F.Cu tracks=no", setup_may_refuse: true },
    Case { id: "convert.to_zone", setup: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: "convert.to_zone {N0} F.Cu", setup_may_refuse: true },
    Case { id: "vertex.move", setup: &[], line: "vertex.move {Z0} 0 1,1", setup_may_refuse: true },
    Case { id: "vertex.add", setup: &[], line: "vertex.add {Z0} 0 2,2", setup_may_refuse: true },
    Case { id: "vertex.delete", setup: &[], line: "vertex.delete {Z0} 0", setup_may_refuse: true },
    Case { id: "edge.move", setup: &[], line: "edge.move {Z0} 0 1,0", setup_may_refuse: true },
    Case { id: "edge.to_arc", setup: &[], line: "edge.to_arc {Z0} 0 1mm", setup_may_refuse: true },
    Case { id: "zone.cutout", setup: &["zone.add {N0} F.Cu 10,10 25,25 name=zc1"], line: "zone.cutout zc1 F.Cu 14,14 20,14 20,20 14,20", setup_may_refuse: true },
    Case { id: "zone.duplicate", setup: &[], line: "zone.duplicate F.Cu zone={Z0}", setup_may_refuse: true },
    Case { id: "zone.fill", setup: &["zone.add {N0} F.Cu 10,10 25,25 name=zf1", "zone.unfill zf1"], line: "zone.fill zf1", setup_may_refuse: true },
    Case { id: "zone.merge", setup: &["zone.add {N0} F.Cu 10,10 20,20 name=zm1", "zone.add {N0} F.Cu 15,15 25,25 name=zm2"], line: "zone.merge zm1 zm2", setup_may_refuse: true },
    Case { id: "zone.reorder", setup: &["zone.add {N0} F.Cu 10,10 20,20 name=zr1 priority=1", "zone.add {N0} F.Cu 15,15 25,25 name=zr2 priority=0"], line: "zone.reorder zr2 up", setup_may_refuse: true },
    Case { id: "zone.set_priority", setup: &["zone.add {N0} F.Cu 10,10 20,20 name=zp1"], line: "zone.set_priority zp1 3", setup_may_refuse: true },
    Case { id: "zone.unfill", setup: &["zone.add {N0} F.Cu 10,10 25,25 name=zu1"], line: "zone.unfill zu1", setup_may_refuse: true },
    Case { id: "zone.unfill_all", setup: &["zone.add {N0} F.Cu 10,10 25,25 name=zua1"], line: "zone.unfill_all", setup_may_refuse: true },
    Case { id: "stack.impedance_edit", setup: &["stack.impedance_add SE50 50 F.Cu microstrip"], line: "stack.impedance_edit SE50 target=55", setup_may_refuse: false },
    Case { id: "stack.impedance_remove", setup: &["stack.impedance_add SE50 50 F.Cu microstrip"], line: "stack.impedance_remove SE50", setup_may_refuse: false },
    Case { id: "import.stack", setup: &[], line: "import.stack {DIR}/stack.xml", setup_may_refuse: false },
    Case { id: "stack.load_template", setup: &["stack.save_template {DIR}/stack.toml", "stack.fit_thickness 2.0mm"], line: "stack.load_template {DIR}/stack.toml", setup_may_refuse: false },
    Case { id: "stack.remove_layer", setup: &["stack.insert_layer In3.Cu copper 0.035mm 2"], line: "stack.remove_layer In3.Cu", setup_may_refuse: false },
    Case { id: "stack.set_material", setup: &[], line: "stack.set_material \"dielectric 1\" \"Generic FR-4\" {MATERIALS}", setup_may_refuse: false },
    Case { id: "variant.remove", setup: &[VARIANT], line: "variant.remove Production", setup_may_refuse: false },
    Case { id: "variant.select", setup: &[VARIANT], line: "variant.select Production", setup_may_refuse: false },
    Case { id: "variant.set", setup: &[VARIANT, "variant.select Production"], line: "variant.set {R0} fitted=no", setup_may_refuse: false },
    Case { id: "via.fence", setup: &[], line: "via.fence {T0} {N1} offset=1.5 pitch=2.5", setup_may_refuse: false },
    Case { id: "via.place", setup: &[], line: "via.place 120,100", setup_may_refuse: false },
    Case { id: "place.wire_bond", setup: &[], line: "place.wire_bond {P0} {P1}", setup_may_refuse: false },
    Case { id: "edit.wire_bond", setup: &["place.wire_bond {P0} {P1}"], line: "edit.wire_bond 0 diameter=0.03mm", setup_may_refuse: true },
    Case { id: "place.wire_bonds_auto", setup: &[], line: "place.wire_bonds_auto {R0}", setup_may_refuse: true },
    Case { id: "via.stitch", setup: &[], line: "via.stitch board {N1} 5.0mm", setup_may_refuse: false },
    Case { id: "via.stitch_edit", setup: &["via.stitch board {N1} 5.0mm"], line: "via.stitch_edit stitch_{N1}_1 pitch=6.0mm", setup_may_refuse: true },
    Case { id: "via.stitch_remove", setup: &["via.stitch board {N1} 5.0mm"], line: "via.stitch_remove stitch_{N1}_1", setup_may_refuse: true },
    Case { id: "via.structure_define", setup: &["select.set {V0}"], line: "via.structure_define HS_VIA", setup_may_refuse: true },
    Case { id: "plane.split", setup: &[], line: "plane.split B.Cu 0.5mm {G0} {N0}", setup_may_refuse: false },
    Case { id: "thieving.add", setup: &[], line: "thieving.add board F.Cu dots 0.6mm 2.0mm 0.4mm", setup_may_refuse: false },
    Case { id: "setup.import", setup: &["board.save {DIR}/import_src.kicad_pcb", "setup.sizes add track 0.77mm"], line: "setup.import {DIR}/import_src.kicad_pcb defaults", setup_may_refuse: false },
    Case { id: "macro.play", setup: &[], line: "macro.play {MACRO}", setup_may_refuse: false },
    Case { id: "footprint.update", setup: &[], line: "footprint.update reference {R0}", setup_may_refuse: false },
    Case { id: "footprint.change", setup: &[], line: "footprint.change {R0} sweep_change:Changed", setup_may_refuse: false },
];

/// A directory under the system temp dir, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("ticad_t148_{tag}_{}", std::process::id()));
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

/// Opens `board` with the registry as its dispatch.
fn open(board: &Path, reg: &Arc<Registry>) -> Engine {
    let mut e = Engine::new();
    e.open(board).unwrap_or_else(|err| panic!("open {}: {}", board.display(), err.0));
    e.set_dispatch(reg.clone());
    e
}

/// The all-kinds fixture, copied into `dir`. The file lives with the ticad-core tests, which hold
/// the fixture's generator.
fn open_fixture(dir: &Scratch, reg: &Arc<Registry>) -> Engine {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ticad-core/tests/fixtures/all_kinds.kicad_pcb");
    let board = dir.0.join("all_kinds.kicad_pcb");
    std::fs::copy(&src, &board).expect("copy the all-kinds fixture");
    open(&board, reg)
}

/// The corpus board, copied with the files beside it into `dir`.
fn open_corpus(dir: &Scratch, reg: &Arc<Registry>) -> Engine {
    let src = corpus(CORPUS_BOARD);
    for entry in std::fs::read_dir(src.parent().expect("board directory")).expect("read corpus board") {
        let p = entry.expect("corpus entry").path();
        if p.is_file() {
            std::fs::copy(&p, dir.0.join(p.file_name().expect("file name"))).expect("copy corpus file");
        }
    }
    open(&dir.0.join(src.file_name().expect("board file name")), reg)
}

/// The board as the text a save writes. A save refuses a board it cannot yet write, so the sweep
/// compares the text itself: equal text means equal saved bytes.
fn saved_board(e: &Engine) -> String {
    e.s().expect("a board is open").to_kicad_string()
}

fn history_len(e: &Engine) -> i64 {
    e.s().map(|s| s.history().len() as i64).unwrap_or(0)
}

/// Whether the sweep runs `id`.
fn is_swept(id: &str) -> bool {
    !NOT_SWEPT.iter().any(|(p, _)| if p.ends_with('.') { id.starts_with(p) } else { id == *p })
}

/// The (ID, example) pairs of the commands the sweep runs: those that can change the board or the
/// design settings (not read-only) and are not excluded.
fn swept_examples(reg: &Registry) -> Vec<(String, String)> {
    reg.iter()
        .filter(|s| !s.read_only && is_swept(&s.id))
        .map(|s| (s.id.clone(), s.example.clone().expect("lint requires an example")))
        .collect()
}

/// The names a board offers for the placeholders of `Case`.
struct Words {
    uuids: [String; 2],
    r0: String,
    r0_pad: String,
    g0: String,
    t0: String,
    v0: String,
    z0: String,
    nets: [String; 2],
    np: String,
    pads: [String; 2],
    swap_ref: String,
    swap_val: String,
    swap_p1: String,
    swap_p2: String,
    twins: [String; 3],
}

/// The names of `e`'s board: the first two footprint UUIDs (the second is empty on a one-footprint
/// board), the first footprint's reference, the first two named nets, and the first two pads of
/// the first net that has two.
fn words(e: &Engine) -> Words {
    let b = e.board().expect("a board is open");
    let uuid = |i: usize| b.footprints.iter().nth(i).map_or(String::new(), |f| f.uuid.clone());
    let named: Vec<String> = b.nets.iter().filter(|n| !n.is_empty()).cloned().collect();
    let mut pads: Vec<(String, String)> = b
        .footprints
        .iter()
        .flat_map(|f| f.pads.iter().map(move |p| (p.net, format!("{}.{}", f.reference, p.number))))
        .filter(|(n, _)| !b.net_name(*n).is_empty())
        .map(|(n, p)| (b.net_name(n).to_owned(), p))
        .collect();
    pads.sort();
    pads.dedup();
    let np = pads.iter().map(|(n, _)| n.clone()).find(|n| pads.iter().filter(|(m, _)| m == n).count() >= 2).unwrap_or_default();
    let on: Vec<String> = pads.iter().filter(|(n, _)| *n == np).map(|(_, p)| p.clone()).collect();
    let pad = |i: usize| on.get(i).cloned().unwrap_or_default();
    let first_fp = b.footprints.iter().next();
    let swap_fp = b.footprints.iter().find(|f| {
        let mut seen = std::collections::BTreeSet::new();
        f.pads.iter().filter(|p| !p.number.is_empty() && seen.insert(p.number.clone())).count() >= 2
    });
    let (swap_ref, swap_val, swap_p1, swap_p2) = match swap_fp {
        Some(f) => {
            let mut nums = Vec::new();
            for p in &f.pads {
                if !p.number.is_empty() && !nums.contains(&p.number) {
                    nums.push(p.number.clone());
                    if nums.len() == 2 {
                        break;
                    }
                }
            }
            (f.reference.clone(), f.value.clone(), nums[0].clone(), nums[1].clone())
        }
        None => (String::new(), String::new(), "1".to_owned(), "2".to_owned()),
    };
    Words {
        uuids: [uuid(0), uuid(1)],
        r0: first_fp.map_or(String::new(), |f| f.reference.clone()),
        r0_pad: first_fp.and_then(|f| f.pads.first()).map_or_else(|| "1".to_owned(), |p| p.number.clone()),
        g0: b.graphics.iter().next().map_or(String::new(), |g| g.uuid.clone()),
        t0: b.tracks.iter().find(|t| !t.locked && matches!(t.geom, ticad_model::TrackGeom::Segment { .. })).map_or(String::new(), |t| t.uuid.clone()),
        v0: b.vias.iter().next().map_or(String::new(), |v| v.uuid.clone()),
        z0: b.zones.iter().next().map_or(String::new(), |z| z.uuid.clone()),
        nets: [named.first().cloned().unwrap_or_default(), named.get(1).cloned().unwrap_or_default()],
        np,
        pads: [pad(0), pad(1)],
        swap_ref,
        swap_val,
        swap_p1,
        swap_p2,
        twins: channel_twins(b).map_or_else(Default::default, |t| [t.source, t.target, t.track]),
    }
}

/// `text` with the placeholders of `Case` filled in from `w`.
fn fill(text: &str, w: &Words, netlist: &str, macro_file: &str, dir: &Path) -> String {
    let dir_str = dir.display().to_string();
    text.replace("{U0}", &w.uuids[0])
        .replace("{U1}", &w.uuids[1])
        .replace("{R0}", &w.r0)
        .replace("{G0}", &w.g0)
        .replace("{T0}", &w.t0)
        .replace("{V0}", &w.v0)
        .replace("{Z0}", &w.z0)
        .replace("{N0}", &w.nets[0])
        .replace("{N1}", &w.nets[1])
        .replace("{NP}", &w.np)
        .replace("{P0}", &w.pads[0])
        .replace("{P1}", &w.pads[1])
        .replace("{MATERIALS}", MATERIALS)
        .replace("{NETLIST}", netlist)
        .replace("{MACRO}", macro_file)
        .replace("{SWAP_REF}", &w.swap_ref)
        .replace("{SWAP_P1}", &w.swap_p1)
        .replace("{SWAP_P2}", &w.swap_p2)
        .replace("{TWIN_A}", &w.twins[0])
        .replace("{TWIN_B}", &w.twins[1])
        .replace("{TWIN_TRACK}", &w.twins[2])
        .replace("{DIR}", &dir_str)
}

/// A swept command ready to run on one board: its setup lines and its line.
struct Step {
    id: String,
    setup: Vec<String>,
    line: String,
    setup_may_refuse: bool,
}

/// Writes, beside the board in `dir`, the library item of the board's first footprint as
/// `footprint.update` finds it: that footprint's pad numbers in another arrangement.
fn write_library_footprint(e: &Engine, dir: &Scratch) {
    let Some(f) = e.board().expect("a board is open").footprints.iter().next() else { return };
    let (lib, name) = f.lib_id.split_once(':').unwrap_or(("", &f.lib_id));
    let folder = if lib.is_empty() { dir.0.clone() } else { dir.0.join(format!("{lib}.pretty")) };
    std::fs::create_dir_all(&folder).expect("library directory");
    let pads: String = f
        .pads
        .iter()
        .enumerate()
        .map(|(i, p)| format!("  (pad \"{}\" smd rect (at {} 0) (size 1.3 1.1) (layers \"F.Cu\" \"F.Mask\"))\n", p.number, 2 * i))
        .collect();
    let source = format!("(footprint \"{name}\" (version 20241229) (generator \"pcbnew\")\n  (layer \"F.Cu\")\n  (attr smd)\n{pads})\n");
    std::fs::write(folder.join(format!("{name}.kicad_mod")), &source).expect("write library footprint");
    // The other item `footprint.change` gives that footprint.
    let other = dir.0.join("sweep_change.pretty");
    std::fs::create_dir_all(&other).expect("library directory");
    std::fs::write(other.join("Changed.kicad_mod"), source).expect("write library footprint");
}

/// The steps of the swept commands on `e`'s board: each case's lines, or the registry example.
fn steps(reg: &Registry, e: &Engine, dir: &Scratch) -> Vec<Step> {
    let w = words(e);
    let netlist_src = format!(
        "(export (version \"E\")\n  (design (source \"sweep\") (date \"\") (tool \"sweep\"))\n  (components)\n  (nets (net (code \"1\") (name \"SWEEP_NET\") (node (ref \"{}\") (pin \"{}\")))))\n",
        w.r0, w.r0_pad
    );
    let netlist_path = dir.0.join("sweep.net");
    std::fs::write(&netlist_path, netlist_src).expect("write netlist");
    write_library_footprint(e, dir);
    let stack_xml = r#"<IPC-2581 revision="C"><Ecad><CadHeader units="MILLIMETER"/><CadData><Stackup><StackupLayer layerOrGroupRef="F.Cu" thickness="0.07"/><StackupLayer layerOrGroupRef="DIELECTRIC_1" thickness="1.2"/><StackupLayer layerOrGroupRef="B.Cu" thickness="0.07"/></Stackup></CadData></Ecad></IPC-2581>"#;
    std::fs::write(dir.0.join("stack.xml"), stack_xml).expect("write IPC-2581 stack");
    let swap_netlist_src = format!(
        "(export (version \"E\")\n  (design (source \"sweep\") (date \"\") (tool \"sweep\"))\n  (components\n    (comp (ref \"{}\") (value \"{}\")\n      (swap_groups (pins \"{}\" \"{}\") (gate \"A\" \"{}\") (gate \"B\" \"{}\"))))\n  (nets\n    (net (code \"1\") (name \"SWEEP_SWAP_A\") (node (ref \"{}\") (pin \"{}\")))\n    (net (code \"2\") (name \"SWEEP_SWAP_B\") (node (ref \"{}\") (pin \"{}\")))))\n",
        w.swap_ref, w.swap_val, w.swap_p1, w.swap_p2, w.swap_p1, w.swap_p2, w.swap_ref, w.swap_p1, w.swap_ref, w.swap_p2
    );
    std::fs::write(dir.0.join("swap.net"), &swap_netlist_src).expect("write swap netlist");
    let swap_opt_netlist_src = {
        let b = e.board().expect("a board is open");
        let swap_fp = b.footprints.iter().find(|f| f.reference == w.swap_ref).unwrap();
        let p1 = swap_fp.pads.iter().find(|p| p.number == w.swap_p1).unwrap().pos;
        let p2 = swap_fp.pads.iter().find(|p| p.number == w.swap_p2).unwrap().pos;
        if let Some(other) = b.footprints.iter().find(|f| f.reference != w.swap_ref && !f.pads.is_empty()) {
            let opad = &other.pads[0];
            let (far_p, near_p) = if p1.dist(opad.pos) >= p2.dist(opad.pos) {
                (&w.swap_p1, &w.swap_p2)
            } else {
                (&w.swap_p2, &w.swap_p1)
            };
            format!(
                "(export (version \"E\")\n  (design (source \"sweep\") (date \"\") (tool \"sweep\"))\n  (components\n    (comp (ref \"{}\") (value \"{}\")\n      (swap_groups (pins \"{}\" \"{}\"))))\n  (nets\n    (net (code \"1\") (name \"SWEEP_OPT_A\") (node (ref \"{}\") (pin \"{}\")) (node (ref \"{}\") (pin \"{}\")))\n    (net (code \"2\") (name \"SWEEP_OPT_B\") (node (ref \"{}\") (pin \"{}\")))))\n",
                w.swap_ref, w.swap_val, w.swap_p1, w.swap_p2, w.swap_ref, far_p, other.reference, opad.number, w.swap_ref, near_p
            )
        } else {
            swap_netlist_src.clone()
        }
    };
    std::fs::write(dir.0.join("swap_opt.net"), swap_opt_netlist_src).expect("write swap_opt netlist");
    let netlist = netlist_path.display().to_string();
    let macro_path = dir.0.join("sweep_macro.tl");
    std::fs::write(&macro_path, format!("place.move {} x=12.5 y=30 rotation=90\n", w.r0)).expect("write macro");
    let macro_file = macro_path.display().to_string();
    swept_examples(reg)
        .into_iter()
        .map(|(id, example)| match CASES.iter().find(|c| c.id == id.as_str()) {
            Some(c) => Step { setup: c.setup.iter().map(|l| fill(l, &w, &netlist, &macro_file, &dir.0)).collect(), line: fill(c.line, &w, &netlist, &macro_file, &dir.0), id, setup_may_refuse: c.setup_may_refuse },
            None => Step { setup: Vec::new(), line: fill(&example, &w, &netlist, &macro_file, &dir.0), id, setup_may_refuse: false },
        })
        .collect()
}

/// What one command did on a board.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Outcome {
    /// It made one history entry, which was undone and redone.
    Changed,
    /// It ran and left the board and the rules as they were.
    Unchanged,
    /// It was refused, and left the board and the rules as they were.
    Refused,
}

/// Runs `line` as command `id` on `e`. Returns whether the reply is an error, and its text.
fn exec(e: &mut Engine, id: &str, line: &str) -> (bool, String) {
    let reply = ticad_dsl::exec_line(e, line).unwrap_or_else(|| panic!("{id}: no command in '{line}'")).reply;
    (reply.is_error, reply.text)
}

/// The derived data of an engine, field by field. Item ids are positions in the board's lists,
/// which an undo or a redo may order differently from a fresh read of the saved text, so the items
/// are described by what they are (kind without its index, box and layers), never by their id:
/// clusters, dangling items and index tiles are compared as sorted lists of those descriptions.
/// The ratsnest is compared as the sorted lines of `unrouted`, which name the pads and nets.
fn derived(e: &Engine) -> Vec<(&'static str, String)> {
    let conn = e.connectivity().unwrap_or_else(|err| panic!("connectivity: {}", err.0));
    let idx = e.item_index().unwrap_or_else(|err| panic!("item index: {}", err.0));
    let describe = |i: u32| {
        // Indices are digits in the kind's debug text, and only the kind carries them.
        let kind: String = format!("{:?}", idx.kind(i)).chars().filter(|c| !c.is_ascii_digit()).collect();
        format!("{kind} {:?} {:?}", idx.bbox(i), idx.layers(i))
    };
    let mut clusters: HashMap<u32, Vec<String>> = HashMap::new();
    for (i, c) in conn.cluster.iter().enumerate() {
        clusters.entry(*c).or_default().push(describe(i as u32));
    }
    let mut clusters: Vec<Vec<String>> = clusters.into_values().map(|mut v| {
        v.sort();
        v
    }).collect();
    clusters.sort();
    let mut dangling: Vec<String> = conn.dangling.iter().map(|i| describe(*i)).collect();
    dangling.sort();
    let mut ratsnest: Vec<String> = e.unrouted(usize::MAX).unwrap_or_else(|err| panic!("unrouted: {}", err.0)).lines().map(str::to_owned).collect();
    ratsnest.sort();
    let mut items: Vec<String> = (0..idx.len() as u32).map(describe).collect();
    items.sort();
    let mut tiles: Vec<(u8, i64, i64, Vec<String>)> = idx
        .tile_contents()
        .into_iter()
        .map(|(layer, x, y, ids)| {
            let mut d: Vec<String> = ids.into_iter().map(describe).collect();
            d.sort();
            (layer, x, y, d)
        })
        .collect();
    tiles.sort();
    vec![
        ("clusters", format!("{clusters:?}")),
        ("dangling", format!("{dangling:?}")),
        ("ratsnest", format!("{ratsnest:?}")),
        ("items", format!("{items:?}")),
        ("tiles", format!("{tiles:?}")),
    ]
}

/// A fresh engine opened on the board text that `e` saves: a copy of the directory of `e`'s board,
/// with the board file replaced by that text. The copy is removed with `dir`.
fn fresh(e: &Engine, dir: &Scratch) -> Engine {
    let live = e.board_path().expect("the open board has a file");
    let copy = dir.0.join("fresh");
    let _ = std::fs::remove_dir_all(&copy);
    std::fs::create_dir_all(&copy).expect("fresh directory");
    for entry in std::fs::read_dir(live.parent().expect("board directory")).expect("read the board directory") {
        let p = entry.expect("directory entry").path();
        if p.is_file() {
            std::fs::copy(&p, copy.join(p.file_name().expect("file name"))).expect("copy a board file");
        }
    }
    let board = copy.join(live.file_name().expect("board file name"));
    std::fs::write(&board, saved_board(e)).expect("write the board text");
    let mut f = Engine::new();
    f.open(&board).unwrap_or_else(|err| panic!("open a fresh copy: {}", err.0));
    f
}

/// Checks that the derived data of `e` equals that of a fresh engine on the same board text.
fn check_derived(e: &Engine, dir: &Scratch, label: &str) {
    let f = fresh(e, dir);
    for ((name, live), (_, new)) in derived(e).into_iter().zip(derived(&f)) {
        assert!(live == new, "{label}: the {name} differ from those of a fresh engine on the same board");
    }
}

/// Runs one step's line on `e` and checks its undo and redo. The engine is left as it was before
/// the line (every change is undone).
fn run_step(e: &mut Engine, dir: &Scratch, label: &str, step: &Step) -> Outcome {
    let id = step.id.as_str();
    let before = saved_board(e);
    let before_rules = rules_state(e);
    let steps = history_len(e);
    let (is_error, _) = exec(e, id, &step.line);
    let grew = history_len(e) - steps;
    if is_error {
        assert_eq!(history_len(e), steps, "{id} on {label}: refused but the history changed");
        assert!(saved_board(e) == before && rules_state(e) == before_rules, "{id} on {label}: refused but the board or rules changed");
        return Outcome::Refused;
    }
    if grew == 0 {
        assert!(saved_board(e) == before && rules_state(e) == before_rules, "{id} on {label}: changed the board or rules without a history entry");
        return Outcome::Unchanged;
    }
    assert_eq!(grew, 1, "{id} on {label}: one command made {grew} history entries");
    let edited = saved_board(e);
    let edited_rules = rules_state(e);
    assert_eq!(e.undo().unwrap_or_else(|err| panic!("{id} on {label}: undo: {}", err.0)), "undone", "{id} on {label}: undo");
    assert!(saved_board(e) == before, "{id} on {label}: undo did not restore the saved board");
    assert!(rules_state(e) == before_rules, "{id} on {label}: undo did not restore the rules state");
    check_derived(e, dir, &format!("{id} on {label} after undo"));
    assert_eq!(e.redo().unwrap_or_else(|err| panic!("{id} on {label}: redo: {}", err.0)), "redone", "{id} on {label}: redo");
    assert!(saved_board(e) == edited, "{id} on {label}: redo did not restore the edited board");
    assert!(rules_state(e) == edited_rules, "{id} on {label}: redo did not restore the edited rules state");
    check_derived(e, dir, &format!("{id} on {label} after redo"));
    assert_eq!(e.undo().unwrap_or_else(|err| panic!("{id} on {label}: undo: {}", err.0)), "undone", "{id} on {label}: second undo");
    assert!(saved_board(e) == before, "{id} on {label}: second undo did not restore the saved board");
    assert_eq!(history_len(e), steps, "{id} on {label}: history not back to its length");
    Outcome::Changed
}

/// Runs each step on `e`: its setup lines, then the line with its undo and redo, then the setup
/// is undone so that the next step starts from the same board. Returns what each step did.
fn sweep(e: &mut Engine, dir: &Scratch, label: &str, steps: &[Step]) -> Vec<(String, Outcome)> {
    let mut outcomes = Vec::new();
    for step in steps {
        let origin_steps = history_len(e);
        let origin_board = saved_board(e);
        let origin_rules = rules_state(e);
        let mut setup_refused = false;
        for line in &step.setup {
            let (is_error, text) = exec(e, &step.id, line);
            if is_error {
                assert!(step.setup_may_refuse, "{} on {label}: setup '{line}' refused: {text}", step.id);
                setup_refused = true;
                break;
            }
        }
        let outcome = if setup_refused {
            Outcome::Refused
        } else {
            run_step(e, dir, label, step)
        };
        while history_len(e) > origin_steps {
            e.undo().unwrap_or_else(|err| panic!("{} on {label}: undo of its setup: {}", step.id, err.0));
        }
        assert!(saved_board(e) == origin_board && rules_state(e) == origin_rules, "{} on {label}: its setup is not undone", step.id);
        outcomes.push((step.id.clone(), outcome));
    }
    outcomes
}

/// Swept commands the random sequence cannot run: their step needs a file that only their case's
/// setup writes, and the sequence runs no setups. Every draw of one would be refused.
const NOT_IN_SEQUENCE: &[&str] = &["padstack.apply"];

/// The commands the random sequence draws from: the steps' lines, without the ones the sweep
/// cannot run (see also `NOT_IN_SEQUENCE`). A draw that is refused or changes nothing is skipped, so a command whose
/// precondition the sequence has not made yet is drawn again later.
fn sequence_pool(steps: &[Step]) -> Vec<(String, String)> {
    steps
        .iter()
        .filter(|s| !NOT_EXERCISED.iter().any(|(x, _)| *x == s.id))
        .filter(|s| !NOT_IN_SEQUENCE.contains(&s.id.as_str()))
        .map(|s| (s.id.clone(), s.line.clone()))
        .collect()
}

/// A 64-bit xorshift generator: the sequence depends only on its seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// The fingerprint of the state an engine is in: the saved board and the rules state.
fn fingerprint(e: &Engine) -> u64 {
    let mut h = DefaultHasher::new();
    saved_board(e).hash(&mut h);
    rules_state(e).hash(&mut h);
    h.finish()
}

/// Runs `SEQUENCE_LEN` commands drawn from `examples` with `seed`. Each step is a command that
/// makes exactly one history entry; draws that are refused or change nothing are skipped. The
/// sequence is then undone to the start and redone to the end, and every state along the way must
/// match the one it had. The derived data is checked at the start and at the end. Returns the
/// number of steps and the number of draws skipped.
fn run_sequence(e: &mut Engine, dir: &Scratch, examples: &[(String, String)], seed: u64) -> (usize, usize) {
    let mut rng = Rng(seed);
    let start_board = saved_board(e);
    let start = fingerprint(e);
    assert_eq!(history_len(e), 0, "a fresh engine has an empty history");
    let mut states = vec![start];
    let mut ids = Vec::new();
    let mut skipped = 0;
    while ids.len() < SEQUENCE_LEN {
        let mut draws = 0;
        let id = loop {
            let (id, line) = &examples[rng.below(examples.len())];
            let before = fingerprint(e);
            let steps = history_len(e);
            let (is_error, text) = exec(e, id, line);
            if !is_error && history_len(e) == steps + 1 {
                break id.clone();
            }
            assert!(is_error || history_len(e) == steps, "{id}: no history entry but the history changed ({text})");
            assert!(fingerprint(e) == before, "{id}: changed the board without a history entry");
            skipped += 1;
            draws += 1;
            assert!(draws < DRAW_LIMIT, "no command in the pool made a step after {DRAW_LIMIT} draws");
        };
        assert_eq!(history_len(e), ids.len() as i64 + 1, "{id}: a command rises the history by one entry");
        ids.push(id);
        states.push(fingerprint(e));
    }
    let n = ids.len();
    for i in (1..=n).rev() {
        assert_eq!(e.undo().unwrap_or_else(|err| panic!("undo of step {i} ({}): {}", ids[i - 1], err.0)), "undone", "undo of step {i} ({})", ids[i - 1]);
        assert_eq!(history_len(e), i as i64 - 1, "undo of step {i} leaves the history one shorter");
        assert!(fingerprint(e) == states[i - 1], "undo of step {i} ({}) does not restore the state before it", ids[i - 1]);
    }
    assert!(saved_board(e) == start_board, "undo to the start does not restore the saved board");
    check_derived(e, dir, "the start of the sequence");
    for i in 1..=n {
        assert_eq!(e.redo().unwrap_or_else(|err| panic!("redo of step {i} ({}): {}", ids[i - 1], err.0)), "redone", "redo of step {i} ({})", ids[i - 1]);
        assert_eq!(history_len(e), i as i64, "redo of step {i} leaves the history one longer");
        assert!(fingerprint(e) == states[i], "redo of step {i} ({}) does not restore the state after it", ids[i - 1]);
    }
    check_derived(e, dir, "the end of the sequence");
    (n, skipped)
}

/// Every swept command must have run on at least one board. A command refused on both boards
/// must be listed in NOT_EXERCISED, and a listed command must be refused on both.
fn check_coverage(fixture: &[(String, Outcome)], corpus: &[(String, Outcome)]) {
    let outcome = |list: &[(String, Outcome)], id: &str| list.iter().find(|(x, _)| x == id).map(|(_, o)| *o);
    let mut problems = Vec::new();
    for (id, _) in fixture {
        let both_refused = [fixture, corpus].iter().all(|l| outcome(l, id) == Some(Outcome::Refused));
        let listed = NOT_EXERCISED.iter().any(|(x, _)| x == id);
        if both_refused != listed {
            problems.push(format!("{id}: refused on both boards = {both_refused}, but NOT_EXERCISED lists it = {listed}"));
        }
    }
    for (id, _) in NOT_EXERCISED {
        if !fixture.iter().any(|(x, _)| x == id) {
            problems.push(format!("{id} in NOT_EXERCISED is not a swept command"));
        }
    }
    assert!(problems.is_empty(), "coverage:\n{}", problems.join("\n"));
}

/// The sweeps take turns: each keeps several engines on a large board busy, and run side by side
/// on a slow 4-core CI runner they starved each other's pipelines past the engine's stage wait.
static SWEEP: Mutex<()> = Mutex::new(());

// req: REQ_UI_174
#[test]
fn req_ui_174_every_design_change_undoes_and_redoes() {
    let _turn = SWEEP.lock().unwrap_or_else(|e| e.into_inner());
    let reg = Arc::new(ticad_edit::commands::registry());

    let fixture_dir = Scratch::new("sweep_fixture");
    let mut fixture = open_fixture(&fixture_dir, &reg);
    let fixture_steps = steps(&reg, &fixture, &fixture_dir);
    let on_fixture = sweep(&mut fixture, &fixture_dir, "the fixture", &fixture_steps);

    let corpus_dir = Scratch::new("sweep_corpus");
    let mut board = open_corpus(&corpus_dir, &reg);
    let corpus_steps = steps(&reg, &board, &corpus_dir);
    let on_corpus = sweep(&mut board, &corpus_dir, CORPUS_BOARD, &corpus_steps);

    check_coverage(&on_fixture, &on_corpus);
    for id in MUST_CHANGE {
        let any_changed = [&on_fixture, &on_corpus]
            .iter()
            .any(|l| l.iter().find(|(x, _)| x == id).map(|(_, o)| *o) == Some(Outcome::Changed));
        assert!(any_changed, "{id} must change the design on at least one board");
    }
    let changed = |l: &[(String, Outcome)]| l.iter().filter(|(_, o)| *o == Outcome::Changed).count();
    assert!(changed(&on_fixture) > 0 && changed(&on_corpus) > 0, "the sweep changed nothing");
}

// req: REQ_UI_174
#[test]
fn req_ui_174_random_sequence_undoes_and_redoes() {
    let _turn = SWEEP.lock().unwrap_or_else(|e| e.into_inner());
    let reg = Arc::new(ticad_edit::commands::registry());
    let dir = Scratch::new("sequence_174");
    let mut e = open_corpus(&dir, &reg);
    let pool = sequence_pool(&steps(&reg, &e, &dir));
    let (steps_run, _) = run_sequence(&mut e, &dir, &pool, SEED);
    assert_eq!(steps_run, SEQUENCE_LEN);
}

// req: REQ_UI_176
#[test]
fn req_ui_176_every_command_is_exactly_one_step() {
    let _turn = SWEEP.lock().unwrap_or_else(|e| e.into_inner());
    let reg = Arc::new(ticad_edit::commands::registry());
    let dir = Scratch::new("sequence_176");
    let mut e = open_corpus(&dir, &reg);
    let pool = sequence_pool(&steps(&reg, &e, &dir));
    let (steps_run, _) = run_sequence(&mut e, &dir, &pool, SEED ^ 0x176);
    assert_eq!(steps_run, SEQUENCE_LEN);
}

/// The drawing commands act on a drawing document (T4.049), so they are swept on one, beside a
/// copy of the all-kinds fixture: each change is undone and redone, and the saved drawing must be
/// that of before and after the command.
// req: REQ_UI_174
#[test]
fn req_ui_174_drawing_changes_undo_and_redo() {
    let _turn = SWEEP.lock().unwrap_or_else(|e| e.into_inner());
    let reg = Arc::new(ticad_edit::commands::registry());
    let dir = Scratch::new("sweep_drawing");
    let mut e = open_fixture(&dir, &reg);
    for line in ["drawing.new fab.ticad_dwg", "drawing.add_sheet name=Base"] {
        let (refused, text) = exec(&mut e, line.split(' ').next().expect("command ID"), line);
        assert!(!refused, "{line}: {text}");
    }

    let cases = [
        ("drawing.add_sheet", "drawing.add_sheet name=Assembly paper=A3"),
        ("drawing.rename_sheet", "drawing.rename_sheet 1 Fabrication"),
        ("drawing.place_view", "drawing.place_view 1 20 20 scale=2:1"),
        ("drawing.remove_sheet", "drawing.remove_sheet 1"),
    ];
    // `drawing.new` makes the document: it is not an edit of one.
    let changing: BTreeSet<&str> = reg.iter().filter(|s| !s.read_only && s.id.starts_with("drawing.") && s.id != "drawing.new").map(|s| s.id.as_str()).collect();
    assert_eq!(cases.iter().map(|c| c.0).collect::<BTreeSet<_>>(), changing, "every drawing command that changes a drawing is swept");

    // Saved over its own file: a save elsewhere would take the drawing away from its board.
    let file = dir.0.join("fab.ticad_dwg");
    let saved = |e: &mut Engine| {
        e.save(None).unwrap_or_else(|err| panic!("save: {}", err.0));
        std::fs::read(&file).expect("saved drawing")
    };
    for (id, line) in cases {
        let before = saved(&mut e);
        let history = history_len(&e);
        let (refused, text) = exec(&mut e, id, line);
        assert!(!refused, "{line}: {text}");
        assert_eq!(history_len(&e), history + 1, "{line}: one undo step");
        let after = saved(&mut e);
        assert_ne!(after, before, "{line} changes the drawing");
        e.undo().unwrap_or_else(|err| panic!("undo {line}: {}", err.0));
        assert_eq!(saved(&mut e), before, "{line}: undo");
        e.redo().unwrap_or_else(|err| panic!("redo {line}: {}", err.0));
        assert_eq!(saved(&mut e), after, "{line}: redo");
    }
}

/// Stitching vias sit on a grid, so many ratsnest edges are equally long. The live board holds the
/// new vias in another order than the reopened one; both must still join the same anchors.
// req: REQ_UI_174
#[test]
fn req_ui_174_stitched_ratsnest_matches_a_reopened_board() {
    let _turn = SWEEP.lock().unwrap_or_else(|e| e.into_inner());
    let reg = Arc::new(ticad_edit::commands::registry());
    let dir = Scratch::new("stitched_ties");
    let mut e = open_corpus(&dir, &reg);
    for (id, line) in [("board.outline", "board.outline rect=0,0,60,45 radius=2"), ("via.stitch", "via.stitch board +3.3V 5.0mm")] {
        let (is_error, text) = exec(&mut e, id, line);
        assert!(!is_error, "{line}: {text}");
    }
    let lines = |e: &Engine| {
        let text = e.unrouted(usize::MAX).unwrap_or_else(|err| panic!("unrouted: {}", err.0));
        let mut v: Vec<String> = text.lines().map(str::to_owned).collect();
        v.sort();
        v
    };
    assert_eq!(lines(&e), lines(&fresh(&e, &dir)));
}
