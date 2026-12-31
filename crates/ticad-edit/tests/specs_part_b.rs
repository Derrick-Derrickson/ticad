//! Command specifications, menus, and tool options for Part B (T2.578, ARCH_UI_003).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use ticad_dsl::generated::{format_line, parse_line};
use ticad_edit::commands::{menus_part_b, registry};
use ticad_edit::keymap::{Context, Keymap};
use ticad_edit::lint::{lint, missing};
use ticad_edit::tools::{DRAW_TOOL_ID, DRAG_TOOL_ID, MOVE_TOOL_ID};
use ticad_edit::{DragTool, DrawTool, MoveTool, Schema, Tool};
use ticad_engine::command::Value;
use ticad_engine::Engine;
use ticad_testkit::{corpus, parity_reply_run, parity_run};

const FIXED_MENUS: &[&str] = &[
    "File", "Edit", "View", "Place", "Route", "Inspect", "Tools", "Settings", "Help",
];

const PART_B_PREFIXES: &[&str] = &[
    "align.", "area.", "array.", "barcode.", "board.", "check.", "clearance.",
    "component.", "convert.", "diffpair.", "dimension.", "distribute.", "draw.",
    "edge.", "edit.", "export.", "fab.", "file.", "find.", "group.", "history.",
    "import.", "layer.", "leader.", "matched.", "netclass.", "netgroup.",
    "netlist.", "outline.", "pads.", "pinpair.", "place.", "plane.", "region.",
    "room.", "route.", "rule.", "rules.", "ruleset.", "setup.", "shape.",
    "silk.", "stack.", "swap.", "table.", "text.", "thieving.", "variant.",
    "vertex.", "via.", "zone.", "checkpoint.",
];

fn is_part_b_command(id: &str) -> bool {
    PART_B_PREFIXES.iter().any(|p| id.starts_with(p))
}

fn is_title_case(title: &str) -> bool {
    const SMALL: &[&str] = &[
        "a", "an", "and", "as", "at", "by", "for", "from", "in", "into", "of", "on", "or", "the",
        "to", "with",
    ];
    let words: Vec<&str> = title.split_whitespace().collect();
    if words.is_empty() {
        return false;
    }
    for (i, w) in words.iter().enumerate() {
        let mut parts = w.split('-').peekable();
        let mut part_idx = 0;
        while let Some(p) = parts.next() {
            let is_small = SMALL.iter().any(|s| s.eq_ignore_ascii_case(p));
            let is_edge =
                (i == 0 && part_idx == 0) || (i == words.len() - 1 && parts.peek().is_none());
            if let Some(first) = p.chars().next()
                && (is_edge || !is_small)
                && first.is_lowercase()
            {
                return false;
            }
            part_idx += 1;
        }
    }
    true
}

fn parse_released_ids(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap().trim())
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

#[test]
fn every_part_b_command_passes_registry_lint() {
    let reg = registry();
    let problems = lint(&reg);
    assert!(problems.is_empty(), "registry lint problems:\n{}", problems.join("\n"));

    let released = parse_released_ids(include_str!("../../../docs/commands/released_ids.txt"));
    let released_set: BTreeSet<&str> = released.iter().map(String::as_str).collect();
    let gone = missing(&reg, &released);
    assert!(gone.is_empty(), "released IDs missing from registry: {gone:?}");

    let mut unrecorded = Vec::new();
    for spec in reg.iter() {
        if !released_set.contains(spec.id.as_str()) {
            unrecorded.push(spec.id.clone());
        }
        assert!(
            !spec.title.contains("..."),
            "{}: title '{}' uses '...' instead of U+2026 '…'",
            spec.id,
            spec.title
        );
        let first = spec.title.chars().next().expect("non-empty title");
        assert!(
            first.is_uppercase() || first.is_ascii_digit(),
            "{}: title '{}' must start with uppercase (UIG-118)",
            spec.id,
            spec.title
        );
        if is_part_b_command(&spec.id) {
            assert!(
                is_title_case(&spec.title),
                "{}: Part B title '{}' must be Title Case (UIG-118)",
                spec.id,
                spec.title
            );
        }
    }
    assert!(
        unrecorded.is_empty(),
        "commands missing from docs/commands/released_ids.txt: {unrecorded:?}"
    );
}

#[test]
fn every_part_b_command_has_menu_location_and_description() {
    let reg = registry();
    let empty_engine = Engine::new();
    let mut errors = Vec::new();

    for spec in reg.iter() {
        let Some(menu) = spec.menu.as_deref() else {
            errors.push(format!("{}: missing menu", spec.id));
            continue;
        };
        let top = menu.split('/').next().unwrap_or("");
        if !FIXED_MENUS.contains(&top) && top != "Setup" {
            errors.push(format!(
                "{}: menu '{menu}' top-level '{top}' is not in fixed menus {FIXED_MENUS:?}",
                spec.id
            ));
        }
        let desc = spec.description.trim();
        if desc.is_empty() || !desc.ends_with('.') {
            errors.push(format!(
                "{}: description '{desc}' must be a non-empty sentence ending with '.'",
                spec.id
            ));
        }
    }

    // Every bare command ID bound in the ticad keymap preset must carry that default binding.
    let preset_text = include_str!("../assets/keymaps/ticad.keymap");
    let km = Keymap::from_text(preset_text).expect("valid ticad.keymap");
    for (ctx, seq, cmd) in km.effective_bindings() {
        if ctx == Context::Canvas
            && !cmd.contains(' ')
            && let Some(spec) = reg.get(cmd)
        {
            let seq = seq.to_string();
            if !spec.bindings.iter().any(|b| b == &seq) {
                errors.push(format!(
                    "{}: missing default binding '{}' from ticad.keymap (has {:?})",
                    spec.id, seq, spec.bindings
                ));
            }
        }
    }

    // Board-requiring Part B commands report a disabled reason when no board is open.
    for id in menus_part_b::PART_B_BOARD_COMMANDS {
        if reg.get(id).is_none() {
            errors.push(format!("{id}: command not found in registry"));
            continue;
        }
        let res = reg.enabled(id, &empty_engine);
        if !matches!(res, Err(ref msg) if msg.contains("No board is open")) {
            errors.push(format!(
                "{id}: expected disabled reason containing \"No board is open\" when no board is open, got {res:?}"
            ));
        }
    }

    assert!(errors.is_empty(), "spec audit failures:\n{}", errors.join("\n"));
}

struct FixtureCase {
    id: &'static str,
    pre: &'static [&'static str],
    line: Option<&'static str>,
}

const FIXTURE_CASES: &[FixtureCase] = &[
    FixtureCase { id: "board.open", pre: &[], line: Some("board.open {BOARD}") },
    FixtureCase { id: "route.auto_discard", pre: &["route.unroute board", "route.auto scope=connection:{P0}-{P1} hold=true"], line: None },
    FixtureCase { id: "route.auto_keep", pre: &["route.unroute board", "route.auto scope=connection:{P0}-{P1} hold=true"], line: None },
    FixtureCase { id: "import.board", pre: &[], line: Some("import.board {DIR}/board.tiny") },
    FixtureCase { id: "import.stack", pre: &[], line: Some("import.stack {DIR}/stack.xml") },
    FixtureCase { id: "board.save", pre: &[], line: Some("board.save {DIR}/copy.kicad_pcb") },
    FixtureCase { id: "project.open_recent", pre: &["board.save"], line: Some("project.open_recent 1") },
    FixtureCase { id: "board.save_template", pre: &[], line: Some("board.save_template {DIR}/templates/mine") },
    FixtureCase { id: "checkpoint.diff", pre: &["checkpoint.save before_swap", "place.move U1 x=12.5 y=30 rotation=90"], line: None },
    FixtureCase { id: "checkpoint.restore", pre: &["checkpoint.save before_swap", "place.move U1 x=12.5 y=30 rotation=90"], line: None },
    FixtureCase { id: "file.history_restore", pre: &["board.save", "place.move U1 x=12.5 y=30 rotation=90"], line: Some("file.history_restore id=latest") },
    FixtureCase { id: "file.revert", pre: &["place.move U1 x=12.5 y=30 rotation=90"], line: Some("file.revert") },
    FixtureCase { id: "component.absorb", pre: &[], line: Some("component.absorb U1 {G0UUID}") },
    FixtureCase { id: "component.embed", pre: &["stack.set_copper_count 4", "object.set stack:In1.Cu cavity_height=1.5mm"], line: Some("component.embed U1 In1.Cu up") },
    FixtureCase { id: "diffpair.define", pre: &[], line: Some("diffpair.define USB /DATA-RB7 /CLOCK-RB6") },
    FixtureCase { id: "edit.delete_at", pre: &[], line: Some("edit.delete_at 110.49 121.77 layer=F.Cu") },
    FixtureCase { id: "edit.redo", pre: &["place.move U1 x=12.5 y=30 rotation=90", "edit.undo"], line: None },
    FixtureCase { id: "edit.repeat", pre: &["place.move U1 x=12.5 y=30 rotation=90"], line: None },
    FixtureCase { id: "edit.undo", pre: &["place.move U1 x=12.5 y=30 rotation=90"], line: None },
    FixtureCase { id: "edit.wire_bond", pre: &["object.set J1.1 Net=GND", "place.wire_bond U1:1 J1:1"], line: Some("edit.wire_bond 0 diameter=0.03mm material=copper") },
    FixtureCase { id: "export.altium", pre: &[], line: Some("export.altium {DIR}/board.PcbDoc") },
    FixtureCase { id: "export.pcad", pre: &[], line: Some("export.pcad {DIR}/board.pcb") },
    FixtureCase { id: "export.dsn", pre: &[], line: Some("export.dsn {DIR}/board.dsn") },
    FixtureCase { id: "export.idf", pre: &[], line: Some("export.idf {DIR}/board.emn") },
    FixtureCase { id: "export.ipc2581", pre: &[], line: Some("export.ipc2581 {DIR}/board.xml") },
    FixtureCase { id: "export.odb", pre: &[], line: Some("export.odb {DIR}/board.tgz") },
    FixtureCase { id: "export.ipcd356", pre: &[], line: Some("export.ipcd356 {DIR}/board.d356") },
    FixtureCase { id: "import.idf", pre: &["export.idf {DIR}/board.emn", "place.move U1 x=12.5 y=30 rotation=90"], line: Some("import.idf {DIR}/board.emn") },
    FixtureCase { id: "fab.export", pre: &[], line: Some("fab.export {DIR}/out") },
    FixtureCase { id: "fab.preset_load", pre: &["fab.preset_save my_preset"], line: Some("fab.preset_load my_preset") },
    FixtureCase { id: "find.next", pre: &["object.add footprint Reference=FIND_T1 Value=FIND_OLD", "find.text FIND_OLD in=values"], line: None },
    FixtureCase { id: "find.previous", pre: &["object.add footprint Reference=FIND_T1 Value=FIND_OLD", "find.text FIND_OLD in=values"], line: None },
    FixtureCase { id: "find.replace", pre: &["object.add footprint Reference=FIND_T1 Value=FIND_OLD", "find.text FIND_OLD in=values"], line: Some("find.replace FIND_NEW") },
    FixtureCase { id: "find.replace_all", pre: &["object.add footprint Reference=FIND_T1 Value=FIND_OLD", "find.text FIND_OLD in=values"], line: Some("find.replace_all FIND_NEW") },
    FixtureCase { id: "group.add", pre: &["group.create pair {U1UUID} {R3UUID}"], line: Some("group.add pair {C9UUID}") },
    FixtureCase { id: "group.create", pre: &[], line: Some("group.create pair {U1UUID} {R3UUID}") },
    FixtureCase { id: "group.dissolve", pre: &["group.create pair {U1UUID} {R3UUID}"], line: None },
    FixtureCase { id: "group.enter", pre: &["group.create pair {U1UUID} {R3UUID}"], line: None },
    FixtureCase { id: "group.leave", pre: &["group.create pair {U1UUID} {R3UUID}", "group.enter pair"], line: None },
    FixtureCase { id: "group.move", pre: &["group.create pair {U1UUID} {R3UUID}"], line: None },
    FixtureCase { id: "group.remove", pre: &["group.create pair {U1UUID} {R3UUID}"], line: Some("group.remove pair {R3UUID}") },
    FixtureCase { id: "history.jump", pre: &["place.move U1 x=12.5 y=30 rotation=90"], line: Some("history.jump 1") },
    FixtureCase { id: "netgroup.define", pre: &[], line: Some("netgroup.define DDR_DQ /DATA-RB7,/CLOCK-RB6") },
    FixtureCase { id: "net.report", pre: &[], line: Some("net.report {DIR}/net_report.csv") },
    FixtureCase { id: "netlist.apply", pre: &["netlist.plan {DIR}/board.net"], line: None },
    FixtureCase { id: "netlist.export", pre: &[], line: Some("netlist.export {DIR}/exported.net") },
    FixtureCase { id: "netlist.import", pre: &[], line: Some("netlist.import {DIR}/board.net") },
    FixtureCase { id: "netlist.plan", pre: &[], line: Some("netlist.plan {DIR}/board.net") },
    FixtureCase { id: "netlist.rule_diff", pre: &[], line: Some("netlist.rule_diff {DIR}/board.net") },
    FixtureCase { id: "pinpair.define", pre: &[], line: Some("pinpair.define clk_pads {NP} {P0} {P1}") },
    FixtureCase { id: "place.find", pre: &[], line: Some("place.find U1 x=25 y=25") },
    FixtureCase { id: "place.flip", pre: &[], line: Some("place.flip U1 axis=left-right") },
    FixtureCase { id: "place.pick", pre: &["object.add footprint \"Reference=UP1 Position=500mm 500mm\""], line: Some("place.pick UP1 x=25 y=25") },
    FixtureCase { id: "place.table", pre: &[], line: Some("place.table {DIR}/positions.csv") },
    FixtureCase { id: "place.wire_bond", pre: &["object.set J1.1 Net=GND"], line: Some("place.wire_bond U1:1 J1:1 0.025mm gold standard:0.15mm") },
    FixtureCase { id: "region.bend_line", pre: &["region.add flex_tail flex 10,10,40,30"], line: None },
    FixtureCase { id: "room.move", pre: &["area.add room F.Cu 2,2 8,8 name=RF class=Analog"], line: Some("room.move RF 5,10") },
    FixtureCase { id: "text.move", pre: &[], line: Some("text.move U1 reference +2,-3") },
    FixtureCase { id: "text.rotate", pre: &[], line: Some("text.rotate U1 reference 90") },
    FixtureCase { id: "text.resize", pre: &[], line: Some("text.resize U1 reference 1.5mm") },
    FixtureCase { id: "text.show", pre: &["text.hide U1 reference"], line: Some("text.show U1 reference") },
    FixtureCase { id: "text.hide", pre: &[], line: Some("text.hide U1 value") },
    FixtureCase { id: "text.reset", pre: &["text.move U1 reference +2,-3"], line: Some("text.reset U1 reference") },
    FixtureCase { id: "via.stitch_edit", pre: &["via.stitch board GND 2.5mm"], line: Some("via.stitch_edit stitch_GND_1 pitch=3.0mm") },
    FixtureCase { id: "via.stitch_remove", pre: &["via.stitch board GND 2.5mm"], line: Some("via.stitch_remove stitch_GND_1") },
    FixtureCase { id: "via.structure_define", pre: &["select.set {V0}"], line: Some("via.structure_define HS_VIA") },
    FixtureCase { id: "text.assembly", pre: &[], line: Some("text.assembly U1") },
    FixtureCase { id: "route.auto", pre: &["route.begin {P0} layer=F.Cu width=0.25"], line: Some("route.auto {P1}") },
    FixtureCase { id: "route.bus", pre: &[], line: Some("route.bus from=R15.1,R16.1 to=RV1.1,RV1.3") },
    FixtureCase { id: "route.pair", pre: &["diffpair.define P Net-(R15-Pad1) Net-(R16-Pad1)"], line: Some("route.pair R15.1") },
    FixtureCase { id: "route.pair_set", pre: &["diffpair.define P Net-(R15-Pad1) Net-(R16-Pad1)", "route.pair R15.1"], line: Some("route.pair_set gap=0.3") },
    FixtureCase { id: "route.commit", pre: &["route.begin {P0} layer=F.Cu width=0.25", "route.auto {P1}"], line: None },
    FixtureCase { id: "route.drag", pre: &[], line: Some("route.drag {T0} 0.05,0.05 mode=ignore") },
    FixtureCase { id: "route.bundle_edit", pre: &["route.bundle_add bus \"0,0 10,0\" 3 {NP}"], line: None },
    FixtureCase { id: "route.bundle_remove", pre: &["route.bundle_add bus \"0,0 10,0\" 3 {NP}"], line: None },
    FixtureCase { id: "route.bundle_route", pre: &["route.bundle_add bus \"0,0 10,0\" 3 {NP}"], line: None },
    FixtureCase { id: "route.fillet", pre: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={NP}\"", "object.add track \"Start=15mm 10mm End=15mm 15mm Width=0.25mm Layer=F.Cu Net={NP}\"", "select.all_on_layer F.Cu"], line: None },
    FixtureCase { id: "route.follow", pre: &["region.add flex_tail flex 181,115,188,118", "route.begin U1.5 layer=F.Cu width=0.25"], line: Some("route.follow flex_tail 0.5 x=182.69 y=116.84") },
    FixtureCase { id: "route.pick", pre: &["route.variants {P0} {P1} count=4"], line: None },
    FixtureCase { id: "route.sketch", pre: &["route.unroute board"], line: Some("route.sketch \"186.69,114.3 186.69,125.73\" U1.6-U6.6 tolerance=3") },
    FixtureCase { id: "route.shove", pre: &["route.begin U1.5 layer=F.Cu width=0.25"], line: Some("route.shove x=182.69 y=116.84") },
    FixtureCase { id: "route.teardrops_add", pre: &[], line: Some("route.teardrops_add board") },
    FixtureCase { id: "route.teardrops_remove", pre: &["route.teardrops_add board"], line: Some("route.teardrops_remove board") },
    FixtureCase { id: "route.to", pre: &["route.begin U1.5 layer=F.Cu width=0.25"], line: Some("route.to x=182.69 y=116.84") },
    FixtureCase { id: "route.undo", pre: &["route.begin {P0} layer=F.Cu width=0.25", "route.auto {P1}"], line: Some("route.undo steps=2") },
    FixtureCase { id: "route.unfillet", pre: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={NP}\"", "object.add track \"Start=15mm 10mm End=15mm 15mm Width=0.25mm Layer=F.Cu Net={NP}\"", "select.all_on_layer F.Cu", "route.fillet 1mm", "select.all_on_layer F.Cu"], line: None },
    FixtureCase { id: "route.unroute", pre: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={NP}\""], line: Some("route.unroute board") },
    FixtureCase { id: "route.via", pre: &["route.begin U1.5 layer=F.Cu width=0.25", "route.to x=182.69 y=116.84"], line: Some("route.via B.Cu") },
    FixtureCase { id: "route.use_pair", pre: &["route.layer_pair sig F.Cu B.Cu"], line: Some("route.use_pair sig") },
    FixtureCase { id: "route.variants", pre: &[], line: Some("route.variants {P0} {P1} count=4") },
    FixtureCase { id: "rule.enable", pre: &["rule.add fine_pitch clearance \"A.NetClass=='fine'\" - \"min=0.1\""], line: None },
    FixtureCase { id: "rule.remove", pre: &["rule.add fine_pitch clearance \"A.NetClass=='fine'\" - \"min=0.1\""], line: None },
    FixtureCase { id: "rules.export", pre: &[], line: Some("rules.export {DIR}/rules.kicad_dru") },
    FixtureCase { id: "rules.import", pre: &["rules.export {DIR}/zse.kicad_dru"], line: Some("rules.import {DIR}/zse.kicad_dru replace") },
    FixtureCase { id: "ruleset.assign", pre: &["ruleset.define fine \"clearance=0.15 track_width=0.15\"", "netclass.assign * Default"], line: None },
    FixtureCase { id: "setup.import", pre: &[], line: Some("setup.import {BOARD} netclasses,defaults") },
    FixtureCase { id: "swap.gates", pre: &["netlist.import {DIR}/swap.net"], line: Some("swap.gates U1 A B") },
    FixtureCase { id: "swap.optimise", pre: &["netlist.import {DIR}/swap.net"], line: Some("swap.optimise all") },
    FixtureCase { id: "swap.pins", pre: &["netlist.import {DIR}/swap.net"], line: Some("swap.pins U1.1 U1.2") },
    FixtureCase { id: "outline.from_selection", pre: &["draw.rect Dwgs.User 0,0 20,10", "select.all_on_layer Dwgs.User"], line: Some("outline.from_selection") },
    FixtureCase { id: "shape.intersect", pre: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: Some("shape.intersect") },
    FixtureCase { id: "shape.merge", pre: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: Some("shape.merge") },
    FixtureCase { id: "shape.subtract", pre: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: Some("shape.subtract") },
    FixtureCase { id: "convert.to_graphics", pre: &["select.set {Z0UUID}"], line: Some("convert.to_graphics Dwgs.User") },
    FixtureCase { id: "convert.to_rule_area", pre: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: Some("convert.to_rule_area F.Cu tracks=no") },
    FixtureCase { id: "convert.to_zone", pre: &["outline.cutout rect=120,110,125,115", "select.all_on_layer Edge.Cuts"], line: Some("convert.to_zone {NP} F.Cu") },
    FixtureCase { id: "vertex.move", pre: &[], line: Some("vertex.move {Z0UUID} 0 1,1") },
    FixtureCase { id: "vertex.add", pre: &[], line: Some("vertex.add {Z0UUID} 0 2,2") },
    FixtureCase { id: "vertex.delete", pre: &[], line: Some("vertex.delete {Z0UUID} 0") },
    FixtureCase { id: "edge.move", pre: &[], line: Some("edge.move {Z0UUID} 0 1,0") },
    FixtureCase { id: "edge.to_arc", pre: &[], line: Some("edge.to_arc {Z0UUID} 0 1mm") },
    FixtureCase { id: "zone.cutout", pre: &["zone.add {NP} F.Cu 120,100 135,115 name=zc1"], line: Some("zone.cutout zc1 F.Cu 124,104 130,104 130,110 124,110") },
    FixtureCase { id: "zone.duplicate", pre: &["select.set {Z0UUID}"], line: Some("zone.duplicate F.Cu") },
    FixtureCase { id: "zone.fill", pre: &["select.set {Z0UUID}"], line: Some("zone.fill") },
    FixtureCase { id: "zone.merge", pre: &["zone.add {NP} F.Cu 120,100 130,110 name=zm1", "zone.add {NP} F.Cu 125,105 135,115 name=zm2"], line: Some("zone.merge zm1 zm2") },
    FixtureCase { id: "zone.reorder", pre: &["zone.add {NP} F.Cu 120,100 130,110 name=zr1 priority=1", "zone.add {NP} F.Cu 125,105 135,115 name=zr2 priority=0"], line: Some("zone.reorder zr2 up") },
    FixtureCase { id: "zone.set_priority", pre: &["zone.add {NP} F.Cu 120,100 130,110 name=zp1"], line: Some("zone.set_priority zp1 3") },
    FixtureCase { id: "zone.unfill", pre: &["select.set {Z0UUID}"], line: Some("zone.unfill") },
    FixtureCase { id: "plane.split", pre: &[], line: Some("plane.split B.Cu 0.5mm {G0UUID} {NP}") },
    FixtureCase { id: "thieving.add", pre: &[], line: Some("thieving.add board F.Cu dots 0.6mm 2.0mm 0.4mm") },
    FixtureCase { id: "stack.add_span", pre: &["stack.insert_layer In1.Cu copper 0.035mm 1"], line: None },
    FixtureCase { id: "stack.impedance_edit", pre: &["stack.impedance_add SE50 50 F.Cu microstrip"], line: None },
    FixtureCase { id: "stack.impedance_remove", pre: &["stack.impedance_add SE50 50 F.Cu microstrip"], line: None },
    FixtureCase { id: "stack.impedance_solve", pre: &["stack.impedance_add SE50 50 F.Cu microstrip"], line: None },
    FixtureCase { id: "stack.load_template", pre: &["stack.save_template {DIR}/stack.toml"], line: Some("stack.load_template {DIR}/stack.toml") },
    FixtureCase { id: "stack.move_layer", pre: &["stack.insert_layer In1.Cu copper 0.035mm 1"], line: None },
    FixtureCase { id: "stack.remove_layer", pre: &["stack.insert_layer In1.Cu copper 0.035mm 1", "stack.insert_layer In2.Cu copper 0.035mm 2"], line: Some("stack.remove_layer In2.Cu") },
    FixtureCase { id: "stack.save_template", pre: &[], line: Some("stack.save_template {DIR}/stack.toml") },
    FixtureCase { id: "variant.remove", pre: &["variant.add Production"], line: None },
    FixtureCase { id: "variant.select", pre: &["variant.add Production"], line: None },
    FixtureCase { id: "variant.set", pre: &["variant.add Production", "variant.select Production"], line: None },
    FixtureCase { id: "rules.load_profile", pre: &[], line: Some("rules.load_profile {REPO}/examples/profiles/generic-class2.toml") },
    FixtureCase { id: "stack.set_material", pre: &[], line: Some("stack.set_material \"dielectric 1\" \"Generic FR-4\" {REPO}/examples/materials/generic.toml") },
    FixtureCase { id: "clearance.clear_pair", pre: &["clearance.set_pair via track 0.3mm"], line: None },
    FixtureCase { id: "matched.check", pre: &["netgroup.define bus {NP}", "matched.set bus length longest 0.5"], line: Some("matched.check bus 10.0,10.4,9.0") },
    FixtureCase { id: "matched.delete", pre: &["netgroup.define bus {NP}", "matched.set bus length longest 0.5"], line: Some("matched.delete bus") },
    FixtureCase { id: "matched.set", pre: &["netgroup.define bus {NP}"], line: Some("matched.set bus length longest 0.5") },
    FixtureCase { id: "check.waive", pre: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={NP}\"", "object.add track \"Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu\""], line: Some("check.waive 0 accepted") },
    FixtureCase { id: "check.unwaive", pre: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={NP}\"", "object.add track \"Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu\"", "check.waive 0 accepted"], line: Some("check.unwaive 0") },
    FixtureCase { id: "check.waive_rule", pre: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={NP}\"", "object.add track \"Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu\""], line: Some("check.waive_rule clearance accepted") },
    FixtureCase { id: "check.clear_markers", pre: &["object.add track \"Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={NP}\"", "object.add track \"Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu\"", "check.waive 0 accepted"], line: Some("check.clear_markers remove_waivers") },
    FixtureCase { id: "check.export_findings", pre: &[], line: Some("check.export_findings {DIR}/findings.json") },
    FixtureCase { id: "check.report", pre: &[], line: Some("check.report {DIR}/drc_report.json json") },
    FixtureCase { id: "check.import_findings", pre: &["check.export_findings {DIR}/findings.json"], line: Some("check.import_findings {DIR}/findings.json") },
];

const EXEMPT: &[&str] = &["board.new", "check.repair"];

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("ticad_part_b_{tag}_{}", std::process::id()));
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

fn copy_board(dir: &Path) -> PathBuf {
    let src = corpus("pic_programmer");
    for entry in std::fs::read_dir(src.parent().expect("board directory")).expect("read corpus board") {
        let p = entry.expect("corpus entry").path();
        let name = p.file_name().expect("file name").to_string_lossy().into_owned();
        if p.is_file() && !name.starts_with('~') {
            std::fs::copy(&p, dir.join(&name)).expect("copy corpus file");
        }
    }
    dir.join(src.file_name().expect("board file name"))
}

fn write_inputs(dir: &Path, board: &Path) -> Vec<(&'static str, String)> {
    const NETLIST: &str = "(export (version \"E\")\n  (design (source \"sweep\") (date \"\") (tool \"sweep\"))\n  (components)\n  (nets (net (code \"1\") (name \"GND\"))))\n";
    const SWAP_NETLIST: &str = "(export (version \"E\")\n  (design (source \"sweep\") (date \"\") (tool \"sweep\"))\n  (components\n    (comp (ref \"U1\")\n      (swap_groups (pins \"1\" \"2\") (gate \"A\" \"1\") (gate \"B\" \"2\"))))\n  (nets))\n";
    const TINY_BOARD: &str = "#!ticad-test-board v1\nlayer TopLayer TopCopper\nnet GND\ntrack TopLayer 0 0 10 0 0.25 GND\n";
    std::fs::write(dir.join("board.net"), NETLIST).expect("write netlist");
    std::fs::write(dir.join("swap.net"), SWAP_NETLIST).expect("write swap netlist");
    std::fs::write(dir.join("board.tiny"), TINY_BOARD).expect("write tiny board");
    let stack_xml = r#"<IPC-2581 revision="C"><Ecad><CadHeader units="MILLIMETER"/><CadData><Stackup><StackupLayer layerOrGroupRef="F.Cu" thickness="0.07"/><StackupLayer layerOrGroupRef="DIELECTRIC_1" thickness="1.2"/><StackupLayer layerOrGroupRef="B.Cu" thickness="0.07"/></Stackup></CadData></Ecad></IPC-2581>"#;
    std::fs::write(dir.join("stack.xml"), stack_xml).expect("write IPC-2581 stack");
    std::fs::write(dir.join("positions.csv"), "ref,x,y,rotation\nU1,12.5,30,90\n").expect("write positions");

    let mut e = Engine::new();
    e.open(board).unwrap_or_else(|err| panic!("open {}: {}", board.display(), err.0));
    let b = e.board().expect("a board is open");
    let uuid = |r: &str| {
        b.footprint(r)
            .map(|f| f.uuid.clone())
            .unwrap_or_else(|| panic!("no footprint {r}"))
    };
    let mut by_net: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for f in b.footprints.iter() {
        for p in f.pads.iter() {
            let net = b.net_name(p.net);
            if !net.is_empty() && !net.starts_with("unconnected-") {
                by_net
                    .entry(net.to_owned())
                    .or_default()
                    .push(format!("{}.{}", f.reference, p.number));
            }
        }
    }
    let (np, pads) = by_net
        .into_iter()
        .find(|(_, v)| v.len() >= 2)
        .expect("a net with two pads");
    let g0 = b.graphics.iter().next().map(|g| g.uuid.clone()).expect("a graphic");
    let t0 = b
        .tracks
        .iter()
        .find(|t| !t.locked && matches!(t.geom, ticad_model::TrackGeom::Segment { .. }))
        .map(|t| t.uuid.clone())
        .expect("an unlocked track");
    let z0 = b.zones.iter().next().map(|z| z.uuid.clone()).expect("a zone");
    let v0 = b.vias.iter().next().map(|v| v.uuid.clone()).expect("a via");
    vec![
        ("{U1UUID}", uuid("U1")),
        ("{R3UUID}", uuid("R3")),
        ("{C9UUID}", uuid("C9")),
        ("{G0UUID}", g0),
        ("{T0}", t0),
        ("{V0}", v0),
        ("{Z0UUID}", z0),
        ("{NP}", np),
        ("{P0}", pads[0].clone()),
        ("{P1}", pads[1].clone()),
    ]
}

#[test]
fn every_part_b_command_runs_through_tl_and_mcp() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root");
    let scratch = Scratch::new("parity");
    let dir = scratch.0.clone();
    let board = copy_board(&dir);
    let mut subs = write_inputs(&dir, &board);
    subs.push(("{DIR}", dir.display().to_string()));
    subs.push(("{BOARD}", board.display().to_string()));
    subs.push(("{REPO}", repo.display().to_string()));
    let subst = |s: &str| subs.iter().fold(s.to_string(), |acc, (k, v)| acc.replace(k, v));

    let reg = registry();
    let specs: Vec<(String, String, bool)> = reg
        .iter()
        .filter(|s| is_part_b_command(&s.id))
        .map(|s| (s.id.clone(), s.example.clone().unwrap_or_default(), s.read_only))
        .collect();
    assert!(!specs.is_empty(), "expected Part B commands in registry");

    let mut failures = Vec::new();
    for (id, example, read_only) in specs {
        if EXEMPT.contains(&id.as_str()) {
            continue;
        }
        let case = FIXTURE_CASES.iter().find(|c| c.id == id);
        let line = subst(case.and_then(|c| c.line).unwrap_or(&example));
        let pre: Vec<String> = case
            .map(|c| c.pre.iter().map(|l| subst(l)).collect())
            .unwrap_or_default();
        let pre_refs: Vec<&str> = pre.iter().map(String::as_str).collect();
        let (parsed_id, params) = match parse_line(&reg, &line) {
            Ok(Some(p)) => p,
            other => {
                failures.push(format!("{id}: line '{line}' does not parse: {other:?}"));
                continue;
            }
        };
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if read_only {
                parity_reply_run(&registry, &board, &pre_refs, &parsed_id, params.clone());
            } else {
                parity_run(&registry, &board, &pre_refs, &parsed_id, params.clone(), |r, p| {
                    format_line(r, &parsed_id, p).unwrap_or_else(|m| panic!("format_line: {m}"))
                });
            }
        }));
        if let Err(e) = run {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            failures.push(format!("{id}: '{line}': {}", msg.replace('\n', " | ")));
        }
    }
    assert!(
        failures.is_empty(),
        "{} Part B command(s) failed parity:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn option_names(schema: &Schema) -> Vec<&str> {
    schema.options.iter().map(|p| p.name.as_str()).collect()
}

fn option_default<'a>(schema: &'a Schema, name: &str) -> Option<&'a str> {
    schema
        .options
        .iter()
        .find(|p| p.name == name)
        .and_then(|p| match p.default.as_ref() {
            Some(Value::Text(s)) => Some(s.as_str()),
            _ => None,
        })
}

#[test]
fn route_tool_options_listed_for_options_bar() {
    let engine = Engine::new();
    let route_opts = menus_part_b::route_tool_options();
    let names: BTreeSet<&str> = route_opts.options.iter().map(|p| p.name.as_str()).collect();
    for required in ["width", "via_size", "layer_pair", "mode", "corner", "posture"] {
        assert!(
            names.contains(required),
            "route tool options missing '{required}' (UIG-012); got {names:?}"
        );
    }
    assert_eq!(option_default(&route_opts, "mode"), Some(engine.route_settings.conflict_mode.as_str()));
    assert_eq!(option_default(&route_opts, "corner"), Some(engine.route_settings.corner_style.as_str()));
    assert_eq!(option_default(&route_opts, "posture"), Some(engine.route_settings.posture.as_str()));
    assert_eq!(option_default(&route_opts, "width"), Some("rule"));
    assert_eq!(option_default(&route_opts, "via_size"), Some("rule"));
    assert_eq!(option_default(&route_opts, "layer_pair"), Some(""));
    assert_eq!(
        option_names(&menus_part_b::tool_options("route").unwrap()),
        option_names(&route_opts)
    );

    let drag_opts = menus_part_b::drag_tool_options();
    assert!(!drag_opts.is_empty());
    assert_eq!(option_names(&drag_opts), option_names(&DragTool::default().options()));
    assert_eq!(
        option_names(&menus_part_b::tool_options(DRAG_TOOL_ID).unwrap()),
        option_names(&drag_opts)
    );

    let move_opts = menus_part_b::move_tool_options();
    assert!(!move_opts.is_empty());
    assert_eq!(option_names(&move_opts), option_names(&MoveTool::default().options()));
    assert_eq!(
        option_names(&menus_part_b::tool_options(MOVE_TOOL_ID).unwrap()),
        option_names(&move_opts)
    );

    let draw_opts = menus_part_b::draw_tool_options();
    assert!(!draw_opts.is_empty());
    assert_eq!(option_names(&draw_opts), option_names(&DrawTool::default().options()));
    assert_eq!(
        option_names(&menus_part_b::tool_options(DRAW_TOOL_ID).unwrap()),
        option_names(&draw_opts)
    );
}
